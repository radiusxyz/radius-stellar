#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, token, Address, Env, Executable, Symbol, Vec, U256,
};

pub const MAX_ALLOCATIONS: u32 = 10;
const TTL_THRESHOLD: u32 = 100_000;
const TTL_EXTEND: u32 = 500_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidAmount = 1,
    InsufficientFree = 2,
    UnknownMarket = 3,
    InsufficientAllocation = 4,
    AllocationLimit = 5,
    UnsupportedAsset = 6,
    InvalidContract = 7,
    TransferMismatch = 8,
    Overflow = 9,
    MissingAccounting = 10,
    InvalidRecipient = 11,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AssetKind {
    BaseSac,
    LendingShare,
}

/// Immutable provenance supplied by the trusted market factory, not by a holder.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetConfig {
    pub kind: AssetKind,
    pub base_asset: Address,
    pub depth: u32,
}

#[contractclient(name = "MarketRegistryClient")]
pub trait MarketRegistry {
    fn asset_config(env: Env, asset: Address) -> Option<AssetConfig>;
    fn market_asset(env: Env, market: Address) -> Option<Address>;
    fn can_receive(env: Env, asset: Address, recipient: Address) -> bool;
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Allocation {
    pub market: Address,
    pub amount: i128,
}

/// One bounded persistent entry makes proportional loss allocation atomic and
/// keeps all accounting on the same TTL. At most ten allocations are stored.
#[contracttype]
#[derive(Clone)]
struct Accounting {
    free: i128,
    total: i128,
    allocations: Vec<Allocation>,
}

#[contracttype]
#[derive(Clone)]
enum Key {
    Owner,
    Asset,
    Router,
    MarketFactory,
    AssetConfig,
    Accounting,
}

#[contractevent]
pub struct Movement {
    pub kind: Symbol,
    pub market: Option<Address>,
    pub recipient: Option<Address>,
    pub amount: i128,
}

#[contractevent]
pub struct Synced {
    pub surplus: i128,
    pub shortfall: i128,
}

fn bump(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    env.storage()
        .persistent()
        .extend_ttl(&Key::Accounting, TTL_THRESHOLD, TTL_EXTEND);
}
fn read(env: &Env) -> Accounting {
    let state = env
        .storage()
        .persistent()
        .get(&Key::Accounting)
        .unwrap_or_else(|| panic_with_error!(env, Error::MissingAccounting));
    bump(env);
    state
}
fn write(env: &Env, state: &Accounting) {
    env.storage().persistent().set(&Key::Accounting, state);
    bump(env);
}
fn address(env: &Env, key: Key) -> Address {
    env.storage().instance().get(&key).unwrap()
}
fn positive(env: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(env, Error::InvalidAmount);
    }
}
fn add(env: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
}
fn contract_address(env: &Env, who: &Address) {
    if !matches!(who.executable(), Some(Executable::Wasm(_))) {
        panic_with_error!(env, Error::InvalidContract);
    }
}
fn market_auth(env: &Env, market: &Address) {
    contract_address(env, market);
    let registry = MarketRegistryClient::new(env, &address(env, Key::MarketFactory));
    if registry.market_asset(market) != Some(address(env, Key::Asset)) {
        panic_with_error!(env, Error::UnknownMarket);
    }
    market.require_auth();
}
fn market_index(state: &Accounting, market: &Address) -> Option<u32> {
    state
        .allocations
        .iter()
        .position(|a| a.market == *market)
        .map(|i| i as u32)
}
fn movement(
    env: &Env,
    kind: &str,
    market: Option<Address>,
    recipient: Option<Address>,
    amount: i128,
) {
    Movement {
        kind: Symbol::new(env, kind),
        market,
        recipient,
        amount,
    }
    .publish(env);
}

fn sync(env: &Env) -> (Accounting, i128, i128) {
    let mut state = read(env);
    let actual =
        token::Client::new(env, &address(env, Key::Asset)).balance(&env.current_contract_address());
    if actual < 0 {
        panic_with_error!(env, Error::TransferMismatch);
    }
    let surplus = (actual - state.total).max(0);
    let shortfall = (state.total - actual).max(0);
    if surplus > 0 {
        state.free = add(env, state.free, surplus);
    } else if shortfall > 0 {
        let from_free = state.free.min(shortfall);
        state.free -= from_free;
        let remainder = shortfall - from_free;
        if remainder > 0 {
            let allocated = state.total - from_free - state.free;
            let denominator = U256::from_u128(env, allocated as u128);
            let mut losses = [0i128; MAX_ALLOCATIONS as usize];
            let mut fractions = [0u128; MAX_ALLOCATIONS as usize];
            let mut selected = [false; MAX_ALLOCATIONS as usize];
            let mut assigned = 0;
            for (i, a) in state.allocations.iter().enumerate() {
                let product = U256::from_u128(env, remainder as u128)
                    .mul(&U256::from_u128(env, a.amount as u128));
                let q = product.div(&denominator);
                losses[i] = q.to_u128().unwrap() as i128;
                fractions[i] = product.sub(&q.mul(&denominator)).to_u128().unwrap();
                assigned += losses[i];
            }
            // Largest remainder, ties resolved by market address (sorted at lock).
            for _ in 0..(remainder - assigned) {
                let mut best = None;
                for i in 0..state.allocations.len() as usize {
                    if !selected[i] && best.map(|b| fractions[i] > fractions[b]).unwrap_or(true) {
                        best = Some(i);
                    }
                }
                let i = best.unwrap();
                selected[i] = true;
                losses[i] += 1;
            }
            let mut next = Vec::new(env);
            for (i, mut a) in state.allocations.iter().enumerate() {
                a.amount -= losses[i];
                if a.amount > 0 {
                    next.push_back(a);
                }
            }
            state.allocations = next;
        }
    }
    state.total = actual;
    write(env, &state);
    if surplus != 0 || shortfall != 0 {
        Synced { surplus, shortfall }.publish(env);
    }
    (state, surplus, shortfall)
}

#[contract]
pub struct CollateralVault;

#[contractimpl]
impl CollateralVault {
    pub fn __constructor(
        env: Env,
        owner: Address,
        asset: Address,
        router: Address,
        market_factory: Address,
    ) {
        owner.require_auth();
        contract_address(&env, &router);
        contract_address(&env, &market_factory);
        let cfg = MarketRegistryClient::new(&env, &market_factory)
            .asset_config(&asset)
            .unwrap_or_else(|| panic_with_error!(&env, Error::UnsupportedAsset));
        match cfg.kind {
            AssetKind::BaseSac => {
                if asset != cfg.base_asset
                    || cfg.depth != 0
                    || asset.executable() != Some(Executable::StellarAsset)
                {
                    panic_with_error!(&env, Error::UnsupportedAsset);
                }
            }
            AssetKind::LendingShare => {
                contract_address(&env, &asset);
                if cfg.depth == 0
                    || cfg.depth >= 3
                    || cfg.base_asset.executable() != Some(Executable::StellarAsset)
                {
                    panic_with_error!(&env, Error::UnsupportedAsset);
                }
            }
        }
        env.storage().instance().set(&Key::Owner, &owner);
        env.storage().instance().set(&Key::Asset, &asset);
        env.storage().instance().set(&Key::Router, &router);
        env.storage()
            .instance()
            .set(&Key::MarketFactory, &market_factory);
        env.storage().instance().set(&Key::AssetConfig, &cfg);
        write(
            &env,
            &Accounting {
                free: 0,
                total: 0,
                allocations: Vec::new(&env),
            },
        );
    }
    pub fn owner(env: Env) -> Address {
        address(&env, Key::Owner)
    }
    pub fn asset(env: Env) -> Address {
        address(&env, Key::Asset)
    }
    pub fn router(env: Env) -> Address {
        address(&env, Key::Router)
    }
    pub fn market_factory(env: Env) -> Address {
        address(&env, Key::MarketFactory)
    }
    pub fn asset_config(env: Env) -> AssetConfig {
        env.storage().instance().get(&Key::AssetConfig).unwrap()
    }
    pub fn total_assets(env: Env) -> i128 {
        token::Client::new(&env, &Self::asset(env.clone())).balance(&env.current_contract_address())
    }
    pub fn recorded_total(env: Env) -> i128 {
        read(&env).total
    }
    pub fn unencumbered(env: Env) -> i128 {
        read(&env).free
    }
    pub fn allocations(env: Env) -> Vec<Allocation> {
        read(&env).allocations
    }
    pub fn allocation(env: Env, market: Address) -> i128 {
        let state = read(&env);
        market_index(&state, &market)
            .map(|i| state.allocations.get(i).unwrap().amount)
            .unwrap_or(0)
    }
    pub fn keep_alive(env: Env) {
        let _ = read(&env);
    }
    pub fn sync_balance(env: Env) -> (i128, i128) {
        let (_, surplus, shortfall) = sync(&env);
        (surplus, shortfall)
    }
    pub fn deposit(env: Env, amount: i128) {
        positive(&env, amount);
        let owner = Self::owner(env.clone());
        owner.require_auth();
        let (mut state, _, _) = sync(&env);
        let total = add(&env, state.total, amount);
        let client = token::Client::new(&env, &Self::asset(env.clone()));
        client.transfer(&owner, &env.current_contract_address(), &amount);
        if client.balance(&env.current_contract_address()) != total {
            panic_with_error!(&env, Error::TransferMismatch);
        }
        state.total = total;
        state.free = add(&env, state.free, amount);
        write(&env, &state);
        movement(&env, "deposited", None, None, amount);
    }
    pub fn withdraw(env: Env, amount: i128) {
        positive(&env, amount);
        let owner = Self::owner(env.clone());
        owner.require_auth();
        let (mut state, _, _) = sync(&env);
        if amount > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        state.free -= amount;
        state.total -= amount;
        token::Client::new(&env, &Self::asset(env.clone())).transfer(
            &env.current_contract_address(),
            &owner,
            &amount,
        );
        if Self::total_assets(env.clone()) != state.total {
            panic_with_error!(&env, Error::TransferMismatch);
        }
        write(&env, &state);
        movement(&env, "withdrawn", None, Some(owner), amount);
    }
    pub fn lock(env: Env, market: Address, amount: i128) {
        positive(&env, amount);
        Self::router(env.clone()).require_auth();
        Self::owner(env.clone()).require_auth();
        contract_address(&env, &market);
        if MarketRegistryClient::new(&env, &Self::market_factory(env.clone())).market_asset(&market)
            != Some(Self::asset(env.clone()))
        {
            panic_with_error!(&env, Error::UnknownMarket);
        }
        let (mut state, _, _) = sync(&env);
        if amount > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        if let Some(i) = market_index(&state, &market) {
            let mut a = state.allocations.get(i).unwrap();
            a.amount = add(&env, a.amount, amount);
            state.allocations.set(i, a);
        } else {
            if state.allocations.len() >= MAX_ALLOCATIONS {
                panic_with_error!(&env, Error::AllocationLimit);
            }
            let i = state
                .allocations
                .iter()
                .position(|a| a.market > market)
                .map(|i| i as u32)
                .unwrap_or(state.allocations.len());
            state.allocations.insert(
                i,
                Allocation {
                    market: market.clone(),
                    amount,
                },
            );
        }
        state.free -= amount;
        write(&env, &state);
        movement(&env, "locked", Some(market), None, amount);
    }
    pub fn release(env: Env, market: Address) {
        market_auth(&env, &market);
        let (mut state, _, _) = sync(&env);
        // Full clawback may already have removed the zero allocation.
        if let Some(i) = market_index(&state, &market) {
            let a = state.allocations.get(i).unwrap();
            state.allocations.remove(i);
            state.free = add(&env, state.free, a.amount);
            write(&env, &state);
            movement(&env, "released", Some(market), None, a.amount);
        }
    }
    pub fn seize(env: Env, market: Address, recipient: Address, amount: i128) {
        positive(&env, amount);
        market_auth(&env, &market);
        if recipient == env.current_contract_address() {
            panic_with_error!(&env, Error::InvalidRecipient);
        }
        let cfg = Self::asset_config(env.clone());
        if cfg.kind == AssetKind::LendingShare
            && !MarketRegistryClient::new(&env, &Self::market_factory(env.clone()))
                .can_receive(&Self::asset(env.clone()), &recipient)
        {
            panic_with_error!(&env, Error::InvalidRecipient);
        }
        let (mut state, _, _) = sync(&env);
        let i = market_index(&state, &market)
            .unwrap_or_else(|| panic_with_error!(&env, Error::InsufficientAllocation));
        let mut a = state.allocations.get(i).unwrap();
        if amount > a.amount {
            panic_with_error!(&env, Error::InsufficientAllocation);
        }
        a.amount -= amount;
        if a.amount == 0 {
            state.allocations.remove(i);
        } else {
            state.allocations.set(i, a);
        }
        state.total -= amount;
        token::Client::new(&env, &Self::asset(env.clone())).transfer(
            &env.current_contract_address(),
            &recipient,
            &amount,
        );
        if Self::total_assets(env.clone()) != state.total {
            panic_with_error!(&env, Error::TransferMismatch);
        }
        write(&env, &state);
        movement(&env, "seized", Some(market), Some(recipient), amount);
    }
}

#[cfg(test)]
mod test;
