#![no_std]

// 한 소유자의 한 자산을 보관하고 자유 담보와 시장별 배정분을 관리한다.
// SAC 또는 등록된 LendingVault 지분을 받으며, 실제 전송은 토큰 컨트랙트의 제한을 따른다.

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, token, Address, Env, Executable, String, Symbol, Vec, U256,
};

pub const MAX_ALLOCATIONS: u32 = 10;
const SHARE_OFFSET: i128 = 1_000_000;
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
    ZeroShares = 12,
    SharesNotTransferable = 13,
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

/// 지분 공급·자유 지분·마켓별 잠금 지분은 같은 persistent 항목과 TTL로 관리함
#[contracttype]
#[derive(Clone)]
struct Accounting {
    // 자유·배정 수량은 CV 지분 단위, total은 마지막 실제 기초 자산 잔고
    supply: i128,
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
// 볼트의 SAC를 수령자에게 보낸다. 이 실제 전송에서 SAC 승인·동결 또는 지분 수령 정책이 적용된다.
fn transfer_out(env: &Env, to: &Address, amount: i128) {
    token::Client::new(env, &CollateralVault::asset(env.clone())).transfer(
        &env.current_contract_address(),
        to,
        &amount,
    );
}
// 전송 후 실제 보유 잔액이 장부상 총자산과 같은지 확인한다.
fn check_total(env: &Env, expected: i128) {
    if CollateralVault::total_assets(env.clone()) != expected {
        panic_with_error!(env, Error::TransferMismatch);
    }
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

// 조회와 동기화에 같은 손실 배분을 적용함. 장부 저장과 이벤트 발행은 sync에서만 수행함
fn reconciled(env: &Env) -> (Accounting, Synced, Option<ShareBurned>) {
    let mut state = read(env);
    let actual = CollateralVault::total_assets(env.clone());
    if actual < 0 {
        panic_with_error!(env, Error::TransferMismatch);
    }
    let surplus = (actual - state.total).max(0);
    let shortfall = (state.total - actual).max(0);
    let mut burn = None;
    if shortfall > 0 && state.free > 0 {
        // 회수 전 환율로 자유 담보를 먼저 차감함. 출금과 같은 올림으로 잠금 지분을 보호함
        let available = assets(env, &state, state.free);
        let burned = if shortfall > available {
            // 최소 자산 단위 미만의 자유 지분까지 소진한 뒤에만 잠금 지분이 손실을 부담함
            state.free
        } else {
            shares(env, &state, shortfall, true)
        };
        state.free -= burned;
        state.supply -= burned;
        burn = Some(ShareBurned {
            owner: CollateralVault::owner(env.clone()),
            assets: shortfall.min(available),
            shares: burned,
        });
    }
    // 초과 손실은 모든 잠금 지분에 동일한 환율로 반영함. 배정 비율과 검사 대상은 유지함
    state.total = actual;
    (state, Synced { surplus, shortfall }, burn)
}

fn sync(env: &Env) -> (Accounting, i128, i128) {
    let (state, change, burn) = reconciled(env);
    write(env, &state);
    if let Some(event) = burn {
        event.publish(env);
    }
    if change.surplus != 0 || change.shortfall != 0 {
        change.publish(env);
    }
    (state, change.surplus, change.shortfall)
}

// ERC-4626의 가상 자산 1·가상 지분 10^6을 적용하고 U256으로 중간 곱셈을 보호함
fn ratio(env: &Env, amount: i128, numerator: U256, denominator: U256, up: bool) -> i128 {
    if amount < 0 {
        panic_with_error!(env, Error::InvalidAmount);
    }
    let product = U256::from_u128(env, amount as u128).mul(&numerator);
    let divisor = denominator;
    let q = product.div(&divisor);
    let q = if up && product != q.mul(&divisor) {
        q.add(&U256::from_u128(env, 1))
    } else {
        q
    };
    q.to_u128()
        .and_then(|n| i128::try_from(n).ok())
        .unwrap_or_else(|| panic_with_error!(env, Error::Overflow))
}
fn shares(env: &Env, state: &Accounting, amount: i128, up: bool) -> i128 {
    ratio(
        env,
        amount,
        U256::from_u128(env, state.supply as u128).add(&U256::from_u128(env, SHARE_OFFSET as u128)),
        U256::from_u128(env, state.total as u128).add(&U256::from_u128(env, 1)),
        up,
    )
}
fn assets(env: &Env, state: &Accounting, amount: i128) -> i128 {
    ratio(
        env,
        amount,
        U256::from_u128(env, state.total as u128).add(&U256::from_u128(env, 1)),
        U256::from_u128(env, state.supply as u128).add(&U256::from_u128(env, SHARE_OFFSET as u128)),
        false,
    )
}
fn live(env: &Env) -> Accounting {
    reconciled(env).0
}
#[contractevent]
pub struct ShareMinted {
    pub owner: Address,
    pub assets: i128,
    pub shares: i128,
}
#[contractevent]
pub struct ShareBurned {
    pub owner: Address,
    pub assets: i128,
    pub shares: i128,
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
                supply: 0,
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
    // CV 자체가 비양도성 지분 토큰이며 소유자만 지분을 보유함
    pub fn name(env: Env) -> String {
        String::from_str(&env, "Radius Collateral Vault")
    }
    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "rcVAULT")
    }
    pub fn decimals(env: Env) -> u32 {
        token::Client::new(&env, &Self::asset(env.clone()))
            .decimals()
            .checked_add(6)
            .unwrap_or_else(|| panic_with_error!(&env, Error::Overflow))
    }
    pub fn total_supply(env: Env) -> i128 {
        live(&env).supply
    }
    pub fn balance(env: Env, id: Address) -> i128 {
        if id == Self::owner(env.clone()) {
            Self::total_supply(env)
        } else {
            0
        }
    }
    pub fn free_shares(env: Env) -> i128 {
        live(&env).free
    }
    pub fn allocated_shares(env: Env, market: Address) -> i128 {
        let state = read(&env);
        market_index(&state, &market)
            .map(|i| state.allocations.get(i).unwrap().amount)
            .unwrap_or(0)
    }
    pub fn convert_to_assets(env: Env, amount: i128) -> i128 {
        assets(&env, &live(&env), amount)
    }
    pub fn convert_to_shares(env: Env, amount: i128) -> i128 {
        shares(&env, &live(&env), amount, false)
    }
    pub fn preview_deposit(env: Env, amount: i128) -> i128 {
        Self::convert_to_shares(env, amount)
    }
    pub fn preview_withdraw(env: Env, amount: i128) -> i128 {
        shares(&env, &live(&env), amount, true)
    }
    // EVM CV와 같이 일반 전송을 금지하며 외부 burn으로 담보 검사를 우회할 수 없음
    pub fn transfer(env: Env, _from: Address, _to: Address, _amount: i128) {
        panic_with_error!(&env, Error::SharesNotTransferable);
    }
    pub fn transfer_from(env: Env, _spender: Address, _from: Address, _to: Address, _amount: i128) {
        panic_with_error!(&env, Error::SharesNotTransferable);
    }
    // 마지막으로 동기화한 장부 총액을 조회한다.
    pub fn recorded_total(env: Env) -> i128 {
        read(&env).total
    }
    // 동기화 직전 장부의 자유 담보. Router가 이번 순손실 중 마켓 부담액을 구할 때 사용함
    pub fn recorded_free(env: Env) -> i128 {
        let state = read(&env);
        assets(&env, &state, state.free)
    }
    // 자유 지분의 현재 기초 자산 환산액을 내림 조회함
    pub fn unencumbered(env: Env) -> i128 {
        let state = live(&env);
        assets(&env, &state, state.free)
    }
    // 외부 호환 API: 지분 배정을 현재 기초 자산 단위로 환산함 — 0가치 배정도 최종 검사 대상으로 유지
    pub fn allocations(env: Env) -> Vec<Allocation> {
        let state = live(&env);
        let mut result = state.allocations.clone();
        for i in 0..result.len() {
            let mut a = result.get(i).unwrap();
            a.amount = assets(&env, &state, a.amount);
            result.set(i, a);
        }
        result
    }
    // 특정 시장에 배정된 수량을 반환한다. 배정이 없으면 0이다.
    pub fn allocation(env: Env, market: Address) -> i128 {
        let state = live(&env);
        market_index(&state, &market)
            .map(|i| assets(&env, &state, state.allocations.get(i).unwrap().amount))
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
        let minted = shares(&env, &state, amount, false);
        if minted == 0 {
            panic_with_error!(&env, Error::ZeroShares);
        }
        let total = add(&env, state.total, amount);
        let client = token::Client::new(&env, &Self::asset(env.clone()));
        client.transfer(&owner, &env.current_contract_address(), &amount);
        if client.balance(&env.current_contract_address()) != total {
            panic_with_error!(&env, Error::TransferMismatch);
        }
        state.total = total;
        state.supply = add(&env, state.supply, minted);
        state.free = add(&env, state.free, minted);
        ShareMinted {
            owner,
            assets: amount,
            shares: minted,
        }
        .publish(&env);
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
        let burned = shares(&env, &state, amount, true);
        if burned > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        state.free -= burned;
        state.supply -= burned;
        state.total -= amount;
        ShareBurned {
            owner: owner.clone(),
            assets: amount,
            shares: burned,
        }
        .publish(&env);
        transfer_out(&env, &owner, amount);
        check_total(&env, state.total);
        write(&env, &state);
        movement(&env, "withdrawn", None, Some(owner), amount);
    }
    // 자유 CV 지분을 내림 환산해 반환함 — 0자산 지분도 소각 가능하며 Router 최종 검사는 필수
    pub fn redeem(env: Env, amount: i128) {
        Self::router(env.clone()).require_auth();
        let owner = Self::owner(env.clone());
        owner.require_auth();
        positive(&env, amount);
        let (mut state, _, _) = sync(&env);
        if amount > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        let returned = assets(&env, &state, amount);
        state.free -= amount;
        state.supply -= amount;
        state.total -= returned;
        if returned > 0 {
            transfer_out(&env, &owner, returned);
        }
        check_total(&env, state.total);
        write(&env, &state);
        ShareBurned {
            owner: owner.clone(),
            assets: returned,
            shares: amount,
        }
        .publish(&env);
        movement(&env, "redeemed", None, Some(owner), returned);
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
        let locked = shares(&env, &state, amount, true);
        if locked > state.free {
            panic_with_error!(&env, Error::InsufficientFree);
        }
        if let Some(i) = market_index(&state, &market) {
            let mut a = state.allocations.get(i).unwrap();
            a.amount = add(&env, a.amount, locked);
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
                    amount: locked,
                },
            );
        }
        state.free -= locked;
        write(&env, &state);
        movement(&env, "locked", Some(market), None, amount);
    }
    // lock의 반대 동작: 해당 시장 승인으로 배정분을 자유 담보로 되돌린다. 토큰 인출은 별도다.
    pub fn unlock(env: Env, market: Address) {
        market_auth(&env, &market);
        let (mut state, _, _) = sync(&env);
        // 회수로 가치가 0이 되어도 지분 배정은 유지되므로 상환 시 해제함
        if let Some(i) = market_index(&state, &market) {
            let a = state.allocations.get(i).unwrap();
            state.allocations.remove(i);
            state.free = add(&env, state.free, a.amount);
            write(&env, &state);
            movement(
                &env,
                "released",
                Some(market),
                None,
                assets(&env, &state, a.amount),
            );
        }
    }
    // 하위 LV의 현금은 현재 마켓 LV로 직접 수령함. 소각한 지분은 해당 마켓 할당에서만 차감함
    pub fn collect_lower(env: Env, market: Address, recipient: Address, cash: i128, spent: i128) {
        positive(&env, cash);
        positive(&env, spent);
        market_auth(&env, &market);
        let owner = env.current_contract_address();
        if Self::asset_config(env.clone()).kind != AssetKind::LendingShare || recipient == owner {
            panic_with_error!(&env, Error::InvalidRecipient);
        }
        let state = debit_allocation(env.clone(), market.clone(), spent);
        let lv = LowerVaultClient::new(&env, &Self::asset(env.clone()));
        if lv.withdraw(&cash, &recipient, &owner, &owner) != spent {
            panic_with_error!(&env, Error::TransferMismatch);
        }
        check_total(&env, state.total);
        write(&env, &state);
        movement(&env, "lower_cash", Some(market), Some(recipient), spent);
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
        let state = debit_allocation(env.clone(), market.clone(), amount);
        transfer_out(&env, &recipient, amount);
        check_total(&env, state.total);
        write(&env, &state);
        movement(&env, "seized", Some(market), Some(recipient), amount);
    }
}

#[contractclient(name = "LowerVaultClient")]
pub trait LowerVault {
    fn withdraw(e: Env, amount: i128, receiver: Address, owner: Address, operator: Address)
        -> i128;
}
fn debit_allocation(env: Env, market: Address, amount: i128) -> Accounting {
    let (mut state, _, _) = sync(&env);
    let i = market_index(&state, &market)
        .unwrap_or_else(|| panic_with_error!(&env, Error::InsufficientAllocation));
    let mut a = state.allocations.get(i).unwrap();
    let burned = shares(&env, &state, amount, true);
    if burned > a.amount {
        panic_with_error!(&env, Error::InsufficientAllocation);
    }
    a.amount -= burned;
    if a.amount == 0 {
        state.allocations.remove(i);
    } else {
        state.allocations.set(i, a);
    }
    state.total -= amount;
    state.supply -= burned;
    ShareBurned {
        owner: CollateralVault::owner(env.clone()),
        assets: amount,
        shares: burned,
    }
    .publish(&env);
    state
}

#[cfg(test)]
mod test;
