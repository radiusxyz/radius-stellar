#![no_std]

// 한 소유자의 한 자산을 보관하고 자유 담보와 시장별 배정분을 관리한다.
// SAC 또는 등록된 LendingVault 지분을 받으며, 실제 전송은 토큰 컨트랙트의 제한을 따른다.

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
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    fn asset_config(env: Env, asset: Address) -> Option<AssetConfig>;
    // 등록된 시장이 받는 담보 자산 주소를 조회한다.
    fn market_asset(env: Env, market: Address) -> Option<Address>;
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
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

// 스토리지의 TTL(원장 보존 기간)을 연장해 사용 중인 상태의 만료를 늦춘다.
fn bump(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    env.storage()
        .persistent()
        .extend_ttl(&Key::Accounting, TTL_THRESHOLD, TTL_EXTEND);
}
// 담보 회계 상태를 읽고 TTL을 연장한다. 상태가 사라졌다면 0으로 재초기화하지 않고 실패한다.
fn read(env: &Env) -> Accounting {
    let state = env
        .storage()
        .persistent()
        .get(&Key::Accounting)
        .unwrap_or_else(|| panic_with_error!(env, Error::MissingAccounting));
    bump(env);
    state
}
// 자유 잔액·총액·시장 배정분을 하나의 회계 항목으로 저장한다.
fn write(env: &Env, state: &Accounting) {
    env.storage().persistent().set(&Key::Accounting, state);
    bump(env);
}
// 저장 키에 대응하는 소유자·자산·연결 컨트랙트 주소를 읽는다.
fn address(env: &Env, key: Key) -> Address {
    env.storage().instance().get(&key).unwrap()
}
// 수량이 양수인지 검사한다. 0과 음수는 허용하지 않는다.
fn positive(env: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(env, Error::InvalidAmount);
    }
}
// 덧셈 오버플로를 검사하고 범위를 넘으면 거래를 실패시킨다.
fn add(env: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
}
// 대상이 WASM 컨트랙트인지 확인한다. 일반 계정이나 SAC 주소는 이 검사에서 거부한다.
fn contract_address(env: &Env, who: &Address) {
    if !matches!(who.executable(), Some(Executable::Wasm(_))) {
        panic_with_error!(env, Error::InvalidContract);
    }
}
// 등록 시장의 담보 자산이 이 볼트 자산과 같은지 확인한 후 해당 시장의 승인을 요구한다.
fn market_auth(env: &Env, market: &Address) {
    contract_address(env, market);
    let registry = MarketRegistryClient::new(env, &address(env, Key::MarketFactory));
    if registry.market_asset(market) != Some(address(env, Key::Asset)) {
        panic_with_error!(env, Error::UnknownMarket);
    }
    market.require_auth();
}
// 시장별 배정 목록에서 해당 시장의 위치를 찾는다.
fn market_index(state: &Accounting, market: &Address) -> Option<u32> {
    state
        .allocations
        .iter()
        .position(|a| a.market == *market)
        .map(|i| i as u32)
}
// 예치·인출·잠금·해제·압류의 수량과 대상을 공통 이벤트로 기록한다.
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

// 실제 토큰 잔고와 장부를 맞춘다. 기부는 자유 잔액으로, 회수 손실은 자유 잔액 우선·배정분 비례로 반영한다.
fn sync(env: &Env) -> (Accounting, i128, i128) {
    let mut state = read(env);
    let actual =
        token::Client::new(env, &address(env, Key::Asset)).balance(&env.current_contract_address());
    if actual < 0 {
        panic_with_error!(env, Error::TransferMismatch);
    }
    let surplus = (actual - state.total).max(0);
    let shortfall = (state.total - actual).max(0);
    // 장부 밖에서 직접 받은 토큰은 자유 담보로 더한다.
    if surplus > 0 {
        state.free = add(env, state.free, surplus);
    } else if shortfall > 0 {
        // 회수 손실은 자유 담보부터 흡수하여 잠긴 시장 배정분의 훼손을 줄인다.
        let from_free = state.free.min(shortfall);
        state.free -= from_free;
        let remainder = shortfall - from_free;
        if remainder > 0 {
            let allocated = state.total - from_free - state.free;
            // 자유 잔액으로 메우지 못한 손실을 각 시장 배정 수량에 비례하여 나눈다.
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
            // 정수 나눗셈의 남은 최소 단위는 나머지가 큰 순서로 배분한다. 동률은 정렬된 시장 주소 순서다.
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
    // 소유자 승인을 받고 연결 컨트랙트와 자산 출처·깊이를 검사한 뒤 빈 담보 장부를 만든다.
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
    // 이 담보 볼트에 고정된 소유자 주소를 반환한다.
    pub fn owner(env: Env) -> Address {
        address(&env, Key::Owner)
    }
    // 이 담보 볼트가 보관하는 토큰 컨트랙트 주소를 반환한다.
    pub fn asset(env: Env) -> Address {
        address(&env, Key::Asset)
    }
    // 배포 시 연결한 Router 주소를 반환한다.
    pub fn router(env: Env) -> Address {
        address(&env, Key::Router)
    }
    // 자산·시장 출처를 확인하는 MarketFactory 주소를 반환한다.
    pub fn market_factory(env: Env) -> Address {
        address(&env, Key::MarketFactory)
    }
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    pub fn asset_config(env: Env) -> AssetConfig {
        env.storage().instance().get(&Key::AssetConfig).unwrap()
    }
    // 토큰 컨트랙트가 보고하는 실제 잔고를 반환한다. 기록 총액과 다를 수 있다.
    pub fn total_assets(env: Env) -> i128 {
        token::Client::new(&env, &Self::asset(env.clone())).balance(&env.current_contract_address())
    }
    // 마지막으로 동기화한 장부 총액을 조회한다.
    pub fn recorded_total(env: Env) -> i128 {
        read(&env).total
    }
    // 아직 시장에 잠기지 않은 장부상 자유 담보를 조회한다.
    pub fn unencumbered(env: Env) -> i128 {
        read(&env).free
    }
    // 시장 주소별 담보 배정 목록을 반환한다.
    pub fn allocations(env: Env) -> Vec<Allocation> {
        read(&env).allocations
    }
    // 특정 시장에 배정된 수량을 반환한다. 배정이 없으면 0이다.
    pub fn allocation(env: Env, market: Address) -> i128 {
        let state = read(&env);
        market_index(&state, &market)
            .map(|i| state.allocations.get(i).unwrap().amount)
            .unwrap_or(0)
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(env: Env) {
        let _ = read(&env);
    }
    // 누구나 실제 잔고와 장부를 동기화하고 (잉여, 부족액)을 조회할 수 있다.
    pub fn sync_balance(env: Env) -> (i128, i128) {
        let (_, surplus, shortfall) = sync(&env);
        (surplus, shortfall)
    }
    // 소유자 승인으로 토큰을 받아 자유 담보에 더한다. 전송 전후 실제 잔고가 예상값과 같은지도 검사한다.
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
    // 소유자 승인으로 자유 담보만 인출한다. 잠긴 배정분은 인출할 수 없고 SAC 동결 시 전송도 실패한다.
    pub fn withdraw(env: Env, amount: i128) {
        // CV 호출 종료 후 Router가 최종 건전성을 검사한다. 직접 출금은 허용하지 않는다.
        Self::router(env.clone()).require_auth();
        positive(&env, amount);
        let owner = Self::owner(env.clone());
        owner.require_auth();
        let (mut state, _, _) = sync(&env);
        if amount > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        state.free -= amount;
        state.total -= amount;
        // 이 실제 토큰 전송에서 SAC 승인·동결 또는 지분 수령 정책이 적용된다.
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
    // 고정 Router와 소유자 승인으로 자유 담보를 등록 시장에 배정한다. 활성 배정은 최대 10개다.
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
    // lock의 반대 동작: 해당 시장 승인으로 배정분을 자유 담보로 되돌린다. 토큰 인출은 별도다.
    pub fn unlock(env: Env, market: Address) {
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
    // 해당 시장의 승인으로 그 배정분 한도에서 수령자에게 실제 토큰을 전송한다. 다른 시장 담보는 건드리지 않는다.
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
        // 이 실제 토큰 전송에서 SAC 승인·동결 또는 지분 수령 정책이 적용된다.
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
