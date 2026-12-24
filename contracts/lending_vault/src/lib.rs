#![no_std]
use radius_repo_types::{
    LendingTerms, LiquidationQuote, LiquidationRequest, NavClient, NavPolicy, TTL_EXTEND,
    TTL_THRESHOLD,
};

// 시장별 현금을 보관하고 대여자의 청구권을 지분 토큰으로 표현한다.
// 지분 가격은 내부 현금 + 현재 발생 채무 - 미정산 이자 수수료로 계산한다. 직접 기부는 장부에 포함하지 않는다.

use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, token, Address, Env, Executable, MuxedAddress, String, U256,
};
use stellar_tokens::{
    fungible::{
        total_supply::{FungibleTotalSupply, TotalSupply},
        Base, FungibleToken,
    },
    vault::{emit_deposit, emit_withdraw, FungibleVault, Vault},
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidAmount = 1,
    InvalidContract = 2,
    UnsupportedAsset = 3,
    Ineligible = 4,
    // 예치 자금 출처와 지분 수령자는 모두 고정 대여자여야 한다.
    NotLenderAccount = 5,
    InsufficientCash = 6,
    Overflow = 7,
    MissingAccounting = 8,
    PositionExists = 9,
    UnknownPosition = 10,
    TransferMismatch = 11,
    InvalidSettlement = 12,
    // 만기 도달 후 신규 현금 공급은 허용하지 않음.
    Matured = 13,
    // NAV 조회 실패·오래된 가격·하한 미달로 신규 예치를 거부한다.
    NavUnavailable = 14,
    // 배포 시 금리·일수 기준·수수료 정책이 유효하지 않다.
    InvalidTerms = 15,
    // Market이 전달한 채권과 볼트의 원금·시간 장부가 일치하지 않는다.
    AccountingMismatch = 16,
}
#[contractclient(name = "RegistryClient")]
pub trait Registry {
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
    fn can_receive(env: Env, asset: Address, recipient: Address) -> bool;
}
#[contracttype]
#[derive(Clone)]
enum Key {
    NavPolicy,
    Lender,
    Maturity,
    Market,
    Registry,
    Debt,
    Position(Address),
    Terms,
    Cash,
    Accrual,
    HolderAccrual(Address),
    // 수령자 전송 실패로 보류한 프로토콜 수수료. 대여자 현금(Cash)과 분리해 보관한다.
    DeferredFee,
}
// 원금과 각 차입 원금 × 실행 시각의 합. 전체 장부와 보유자별 장부를 함께 보존한다.
#[contracttype]
#[derive(Clone)]
struct Accrual {
    principal: i128,
    principal_times_start: U256,
}
use radius_repo_types::VIRTUAL_SHARES;

#[contractevent]
pub struct DebtChanged {
    pub holder: Address,
    pub previous: i128,
    pub current: i128,
    pub cash: i128,
}
// 저장 키에 대응하는 고정 컨트랙트 주소를 읽는다.
fn addr(e: &Env, k: Key) -> Address {
    e.storage().instance().get(&k).unwrap()
}
// 수량이 음수이면 거부한다. 0은 호출별 추가 조건에서 판단한다.
fn nonnegative(e: &Env, x: i128) {
    if x < 0 {
        panic_with_error!(e, Error::InvalidAmount)
    }
}
// 덧셈 오버플로를 검사하고 범위를 넘으면 거래를 실패시킨다.
fn add(e: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
// 스토리지의 TTL(원장 보존 기간)을 연장해 사용 중인 상태의 만료를 늦춘다.
fn bump(e: &Env, k: &Key) {
    e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    e.storage()
        .persistent()
        .extend_ttl(k, TTL_THRESHOLD, TTL_EXTEND);
}
// 전체 잔여 청구권 장부값을 조회한다. 회계 항목 누락은 오류로 처리한다.
fn debt(e: &Env) -> i128 {
    let n = e
        .storage()
        .persistent()
        .get(&Key::Debt)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, &Key::Debt);
    n
}
// 기부를 제외한 내부 현금 장부. 실제 SAC 잔고는 전송 전후 정합성 검증에만 사용한다.
fn cash(e: &Env) -> i128 {
    let amount = e
        .storage()
        .persistent()
        .get(&Key::Cash)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, &Key::Cash);
    amount
}
fn set_cash(e: &Env, amount: i128) {
    nonnegative(e, amount);
    e.storage().persistent().set(&Key::Cash, &amount);
    bump(e, &Key::Cash);
}
// 보류 중인 수수료 합계. 항목이 없으면 0이다.
fn deferred_fee(e: &Env) -> i128 {
    let k = Key::DeferredFee;
    if !e.storage().persistent().has(&k) {
        return 0;
    }
    bump(e, &k);
    e.storage().persistent().get(&k).unwrap()
}
fn actual_cash(e: &Env) -> i128 {
    token::Client::new(e, &Vault::query_asset(e)).balance(&e.current_contract_address())
}
fn accrual(e: &Env, key: &Key) -> Accrual {
    let value = e
        .storage()
        .persistent()
        .get(key)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, key);
    value
}
fn set_accrual(e: &Env, key: &Key, value: &Accrual) {
    e.storage().persistent().set(key, value);
    bump(e, key);
}
fn empty_accrual(e: &Env) -> Accrual {
    Accrual {
        principal: 0,
        principal_times_start: U256::from_u128(e, 0),
    }
}
fn accrue_draw(e: &Env, value: &Accrual, principal: i128) -> Accrual {
    Accrual {
        principal: add(e, value.principal, principal),
        principal_times_start: value.principal_times_start.add(
            &U256::from_u128(e, principal as u128)
                .mul(&U256::from_u128(e, e.ledger().timestamp() as u128)),
        ),
    }
}
// Ethereum InterestMath와 같은 가중 단리. 개별 만기 채무는 올림, 전체 현재 채무는 내림한다.
fn debt_at(e: &Env, value: &Accrual, at: u64, up: bool) -> i128 {
    let terms: LendingTerms = e.storage().instance().get(&Key::Terms).unwrap();
    let maturity: u64 = e.storage().instance().get(&Key::Maturity).unwrap();
    let end = U256::from_u128(e, value.principal as u128)
        .mul(&U256::from_u128(e, at.min(maturity) as u128));
    if end < value.principal_times_start {
        panic_with_error!(e, Error::AccountingMismatch);
    }
    let numerator = end
        .sub(&value.principal_times_start)
        .mul(&U256::from_u128(e, terms.apr as u128));
    let denominator = U256::from_u128(e, 10000 * terms.year_basis_days as u128 * 86400);
    let q = numerator.div(&denominator);
    let interest = q
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    add(
        e,
        value.principal,
        if up && numerator != q.mul(&denominator) {
            add(e, interest, 1)
        } else {
            interest
        },
    )
}
// 현재 발생 채무에서 프로토콜 몫을 내림 차감한다. 만기 P2 전체를 미리 지분 가격에 넣지 않는다.
fn assets(e: &Env) -> i128 {
    let _ = debt(e); // P2 정산 증빙도 현재 평가 장부와 함께 연장한다.
    let value = accrual(e, &Key::Accrual);
    let borrows = debt_at(e, &value, e.ledger().timestamp(), false);
    let terms: LendingTerms = e.storage().instance().get(&Key::Terms).unwrap();
    let fee = ratio(
        e,
        borrows - value.principal,
        terms.fee_bps as i128,
        10000,
        false,
    );
    add(e, cash(e), borrows - fee)
}
// 만기까지 이자가 누적되어도 i128 및 가상 자산 1을 넘지 않도록 입금 여유를 보수적으로 예약한다.
fn asset_room(e: &Env) -> i128 {
    i128::MAX - 1 - add(e, cash(e), debt(e))
}
// MarketFactory의 지분 수령 정책을 조회한다.
fn eligible(e: &Env, to: &Address) -> bool {
    RegistryClient::new(e, &addr(e, Key::Registry)).can_receive(&e.current_contract_address(), to)
}
// 수령 자격이 없는 주소로의 지분 발행·이전을 거부한다.
fn receipt(e: &Env, to: &Address) {
    if !eligible(e, to) {
        panic_with_error!(e, Error::Ineligible)
    }
}
// U256으로 곱셈·나눗셈을 수행하고 up에 따라 나머지가 있으면 올림한다.
fn ratio(e: &Env, x: i128, n: i128, d: i128, up: bool) -> i128 {
    nonnegative(e, x);
    let p = U256::from_u128(e, x as u128).mul(&U256::from_u128(e, n as u128));
    let den = U256::from_u128(e, d as u128);
    let q = p.div(&den);
    let mut v = q
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    if up && p != q.mul(&den) {
        v = add(e, v, 1)
    }
    v
}
// 최대 입금·발행 한도 계산용 비율이다. 계산값이 i128 범위를 넘으면 최대값으로 제한한다.
fn capacity(e: &Env, x: i128, n: i128, d: i128) -> i128 {
    let q = U256::from_u128(e, x as u128)
        .mul(&U256::from_u128(e, n as u128))
        .div(&U256::from_u128(e, d as u128));
    if q > U256::from_u128(e, i128::MAX as u128) {
        i128::MAX
    } else {
        q.to_u128().unwrap() as i128
    }
}
// 자산을 지분으로 환산한다. 가상 지분 10^6·가상 자산 1과 지정된 반올림을 적용한다.
fn shares(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, TotalSupply::total_supply(e), VIRTUAL_SHARES),
        add(e, assets(e), 1),
        up,
    )
}
// 지분을 자산으로 환산한다. 현금뿐 아니라 청구권 장부값과 가상 자산·지분을 사용한다.
fn value(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, assets(e), 1),
        add(e, TotalSupply::total_supply(e), VIRTUAL_SHARES),
        up,
    )
}
// 고정 가격으로 대체하지 않는다. 상환·환매에서는 호출하지 않는다.
fn nav_open(e: &Env) -> bool {
    let policy: NavPolicy = e.storage().instance().get(&Key::NavPolicy).unwrap();
    matches!(NavClient::new(e, &policy.adapter).try_get_price(), Ok(Ok(price)) if price > 0 && price >= policy.floor)
}
// 입금 자금 출처와 지분 수령자는 모두 고정 대여자만 허용한다. 대여자·별도 operator 승인과 지분 수령 자격을 검사한다.
fn enter(e: &Env, receiver: &Address, from: &Address, operator: &Address) {
    if e.ledger().timestamp()
        >= e.storage()
            .instance()
            .get::<_, u64>(&Key::Maturity)
            .unwrap()
    {
        panic_with_error!(e, Error::Matured)
    }
    if *from != addr(e, Key::Lender) || *receiver != addr(e, Key::Lender) {
        panic_with_error!(e, Error::NotLenderAccount)
    }
    from.require_auth();
    if operator != from {
        operator.require_auth();
    }
    receipt(e, receiver);
    if !nav_open(e) {
        panic_with_error!(e, Error::NavUnavailable);
    }
}
// 개별 포지션 채권과 총채권을 함께 갱신한다. 잔액이 0이면 개별 항목을 제거하고 변경 이벤트를 남긴다.
fn put_debt(e: &Env, holder: &Address, old: i128, new: i128, paid: i128) {
    let total = add(e, debt(e) - old, new);
    // Reserve the virtual asset used by every conversion.
    let _ = add(e, total, 1);
    e.storage().persistent().set(&Key::Debt, &total);
    bump(e, &Key::Debt);
    let k = Key::Position(holder.clone());
    if new == 0 {
        e.storage().persistent().remove(&k)
    } else {
        e.storage().persistent().set(&k, &new);
        bump(e, &k)
    }
    DebtChanged {
        holder: holder.clone(),
        previous: old,
        current: new,
        cash: paid,
    }
    .publish(e);
}
// 신규 입금을 받을 수 있는 수령자인지 판단한다. 조건 확인 순서는 max_deposit·max_mint와 같다.
fn accepts(e: &Env, receiver: &Address) -> bool {
    *receiver == addr(e, Key::Lender)
        && e.ledger().timestamp() < LendingVault::maturity(e.clone())
        && eligible(e, receiver)
        && nav_open(e)
}
// 대여자 현금을 받아 지분을 발행하고, 실제 잔액 증가를 확인한 뒤 내부 현금과 이벤트를 갱신한다.
fn receive_cash(
    e: &Env,
    receiver: &Address,
    amount: i128,
    s: i128,
    from: &Address,
    operator: &Address,
) {
    let before = actual_cash(e);
    Vault::deposit_internal(e, receiver, amount, s, from, operator);
    if actual_cash(e) != add(e, before, amount) {
        panic_with_error!(e, Error::TransferMismatch)
    }
    set_cash(e, add(e, cash(e), amount));
    emit_deposit(e, operator, from, receiver, amount, s);
}
// 지분을 소각하고 현금을 지급한 뒤 실제 잔액 감소를 확인하고 내부 현금과 이벤트를 갱신한다.
fn pay_cash(
    e: &Env,
    receiver: &Address,
    owner: &Address,
    amount: i128,
    s: i128,
    operator: &Address,
) {
    let before = actual_cash(e);
    Vault::withdraw_internal(e, receiver, owner, amount, s, operator);
    if actual_cash(e) != before - amount {
        panic_with_error!(e, Error::TransferMismatch)
    }
    set_cash(e, cash(e) - amount);
    emit_withdraw(e, operator, receiver, owner, amount, s);
}
#[contract]
pub struct LendingVault;
#[contractimpl]
impl LendingVault {
    // 대여자 승인으로 시장·수령 정책·현금 SAC를 고정하고 청구권 장부와 지분 메타데이터를 초기화한다.
    pub fn __constructor(
        e: Env,
        lender: Address,
        asset: Address,
        market: Address,
        registry: Address,
        maturity: u64,
        nav_policy: NavPolicy,
        terms: LendingTerms,
    ) {
        lender.require_auth();
        if terms.apr == 0 || !matches!(terms.year_basis_days, 360 | 365) || terms.fee_bps > 10000 {
            panic_with_error!(&e, Error::InvalidTerms);
        }
        e.storage().instance().set(&Key::Terms, &terms);
        if nav_policy.floor <= 0
            || !matches!(nav_policy.adapter.executable(), Some(Executable::Wasm(_)))
        {
            panic_with_error!(&e, Error::InvalidContract);
        }
        e.storage().instance().set(&Key::NavPolicy, &nav_policy);
        if maturity <= e.ledger().timestamp() {
            panic_with_error!(&e, Error::Matured)
        }
        e.storage().instance().set(&Key::Maturity, &maturity);
        for a in [&market, &registry] {
            if !matches!(a.executable(), Some(Executable::Wasm(_))) {
                panic_with_error!(&e, Error::InvalidContract)
            }
        }
        if asset.executable() != Some(Executable::StellarAsset) {
            panic_with_error!(&e, Error::UnsupportedAsset)
        }
        e.storage().instance().set(&Key::Lender, &lender);
        e.storage().instance().set(&Key::Market, &market);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage().persistent().set(&Key::Debt, &0i128);
        bump(&e, &Key::Debt);
        set_cash(&e, 0);
        set_accrual(&e, &Key::Accrual, &empty_accrual(&e));
        Vault::set_asset(&e, asset);
        Vault::set_decimals_offset(&e, 6);
        Base::set_metadata(
            &e,
            Vault::decimals(&e),
            String::from_str(&e, "radius Lending Vault"),
            String::from_str(&e, "rlVault"),
        );
    }
    pub fn terms(e: Env) -> LendingTerms {
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        e.storage().instance().get(&Key::Terms).unwrap()
    }
    // 현재 전체 채무: 개별 채무 올림과 달리 전체 원금·가중시각으로 한 번만 내림한다.
    #[allow(non_snake_case)]
    pub fn totalBorrows(e: Env) -> i128 {
        let _ = debt(&e);
        debt_at(
            &e,
            &accrual(&e, &Key::Accrual),
            e.ledger().timestamp(),
            false,
        )
    }
    // 현재 발생 이자에 대한 프로토콜 수수료를 내림 계산한다.
    #[allow(non_snake_case)]
    pub fn accruedFees(e: Env) -> i128 {
        let value = accrual(&e, &Key::Accrual);
        let borrows = debt_at(&e, &value, e.ledger().timestamp(), false);
        ratio(
            &e,
            borrows - value.principal,
            Self::terms(e.clone()).fee_bps as i128,
            10000,
            false,
        )
    }
    // 시장에 고정된 대여자 주소를 조회한다.
    pub fn nav_policy(e: Env) -> NavPolicy {
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        e.storage().instance().get(&Key::NavPolicy).unwrap()
    }
    pub fn maturity(e: Env) -> u64 {
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        e.storage().instance().get(&Key::Maturity).unwrap()
    }
    pub fn lender(e: Env) -> Address {
        addr(&e, Key::Lender)
    }
    // 이 볼트의 지급·정산을 요청할 수 있는 고정 시장 주소를 조회한다.
    pub fn market(e: Env) -> Address {
        addr(&e, Key::Market)
    }
    // 기부를 제외하고 대여자에게 귀속된 내부 현금 잔고를 반환한다.
    pub fn available_cash(e: Env) -> i128 {
        cash(&e)
    }
    // 아직 정산되지 않은 전체 청구권 장부값을 반환한다.
    pub fn outstanding(e: Env) -> i128 {
        debt(&e)
    }
    // 보유자별 잔여 청구권을 조회한다. 항목이 없으면 0이다.
    pub fn position_due(e: Env, holder: Address) -> i128 {
        let k = Key::Position(holder);
        if e.storage().persistent().has(&k) {
            bump(&e, &k)
        }
        e.storage().persistent().get(&k).unwrap_or(0)
    }
    // 고정 Market만 호출한다. 자체 원금·실행시각 장부로 전달된 만기 채권 증가분을 교차 확인한다.
    pub fn pay_out(e: Env, holder: Address, principal: i128, due: i128) {
        addr(&e, Key::Market).require_auth();
        if principal <= 0 || due < principal || holder == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidAmount)
        }
        if e.ledger().timestamp() >= Self::maturity(e.clone()) {
            panic_with_error!(&e, Error::Matured);
        }
        let old_due = Self::position_due(e.clone(), holder.clone());
        let holder_key = Key::HolderAccrual(holder.clone());
        let old_accrual = if old_due == 0 {
            empty_accrual(&e)
        } else {
            accrual(&e, &holder_key)
        };
        let new_accrual = accrue_draw(&e, &old_accrual, principal);
        let new_due = add(&e, old_due, due);
        if new_due != debt_at(&e, &new_accrual, Self::maturity(e.clone()), true) {
            panic_with_error!(&e, Error::AccountingMismatch);
        }
        let before = cash(&e);
        if principal > before {
            panic_with_error!(&e, Error::InsufficientCash)
        }
        let projected = add(&e, before - principal, add(&e, debt(&e), due));
        let _ = add(&e, projected, 1);
        let total = accrue_draw(&e, &accrual(&e, &Key::Accrual), principal);
        set_accrual(&e, &Key::Accrual, &total);
        set_accrual(&e, &holder_key, &new_accrual);
        set_cash(&e, before - principal);
        put_debt(&e, &holder, old_due, new_due, principal);
        let actual_before = actual_cash(&e);
        let t = token::Client::new(&e, &Vault::query_asset(&e));
        let b = t.balance(&holder);
        t.transfer(&e.current_contract_address(), &holder, &principal);
        if actual_cash(&e) != actual_before - principal
            || t.balance(&holder) != add(&e, b, principal)
        {
            panic_with_error!(&e, Error::TransferMismatch)
        }
    }
    // 전액 정산 직후의 순자산으로 지분 납부액을 계산함. 담보 볼트에 잠긴 지분은 지갑 잔고에 포함되지 않음
    pub fn preview_liquidation_payment(
        e: Env,
        payer: Address,
        amount: i128,
        max_shares: i128,
    ) -> (i128, i128) {
        nonnegative(&e, amount);
        nonnegative(&e, max_shares);
        if amount == 0 || max_shares == 0 {
            return (0, 0);
        }
        let principal = accrual(&e, &Key::Accrual).principal;
        let due = debt(&e);
        let fee = ratio(
            &e,
            due - principal,
            Self::terms(e.clone()).fee_bps as i128,
            10000,
            false,
        );
        let net = add(&e, cash(&e), due - fee);
        let shares = add(&e, TotalSupply::total_supply(&e), VIRTUAL_SHARES);
        let pay = amount.min(net);
        let burn = ratio(&e, pay, shares, add(&e, net, 1), true)
            .min(max_shares)
            .min(Base::balance(&e, &payer));
        let value = ratio(&e, burn, add(&e, net, 1), shares, false).min(pay);
        if value == 0 {
            (0, 0)
        } else {
            (burn, value)
        }
    }
    // 만기 전액 상환만 수납한다. Market 역호출 없이 해당 원금·가중시각을 전체 장부에서 제거한다.
    pub fn settle(e: Env, holder: Address, payer: Address, paid: i128, remaining: i128) {
        addr(&e, Key::Market).require_auth();
        nonnegative(&e, paid);
        let old = Self::position_due(e.clone(), holder.clone());
        if old == 0 {
            panic_with_error!(&e, Error::UnknownPosition)
        }
        if remaining != 0
            || paid != old
            || payer == e.current_contract_address()
            || e.ledger().timestamp() < Self::maturity(e.clone())
        {
            panic_with_error!(&e, Error::InvalidSettlement)
        }
        payer.require_auth();
        let before = actual_cash(&e);
        token::Client::new(&e, &Vault::query_asset(&e)).transfer(
            &payer,
            &e.current_contract_address(),
            &paid,
        );
        if actual_cash(&e) != add(&e, before, paid) {
            panic_with_error!(&e, Error::TransferMismatch)
        }
        Self::close_debt(&e, holder, old, paid);
    }

    // 전용 마켓만 호출할 수 있음. 기존 settle의 만기 검사와 분리함
    pub fn settle_direct(
        e: Env,
        request: LiquidationRequest,
        quote: LiquidationQuote,
        prior_cash: i128,
    ) {
        addr(&e, Key::Market).require_auth();
        let payer = &request.liquidator;
        let old = Self::position_due(e.clone(), request.holder.clone());
        if old <= 0
            || old != debt(&e)
            || quote.due != old
            || quote.lower_cash < 0
            || quote.lower_cash > old
            || quote.cash < 0
            || quote.cash > request.max_cash
            || *payer == e.current_contract_address()
            || actual_cash(&e) != add(&e, prior_cash, quote.lower_cash)
        {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        let rest = old - quote.lower_cash;
        let (burn, credit) =
            Self::preview_liquidation_payment(e.clone(), payer.clone(), rest, request.max_shares);
        if (burn, credit) != (quote.shares_burned, quote.share_payment)
            || quote.cash != rest - credit
        {
            panic_with_error!(&e, Error::AccountingMismatch);
        }
        if burn > 0 {
            // OZ burn이 동일한 호출 범위에서 지분 소유자 승인을 직접 요구함
            TotalSupply::burn(&e, payer, burn);
        } else {
            payer.require_auth();
        }
        if quote.cash > 0 {
            token::Client::new(&e, &Vault::query_asset(&e)).transfer(
                payer,
                &e.current_contract_address(),
                &quote.cash,
            );
        }
        let received = old - credit;
        if actual_cash(&e) != add(&e, prior_cash, received) {
            panic_with_error!(&e, Error::TransferMismatch);
        }
        Self::close_debt(&e, request.holder, old, received);
    }

    fn close_debt(e: &Env, holder: Address, old: i128, paid: i128) {
        let key = Key::HolderAccrual(holder.clone());
        let position = accrual(e, &key);
        let mut total = accrual(e, &Key::Accrual);
        if total.principal < position.principal
            || total.principal_times_start < position.principal_times_start
        {
            panic_with_error!(e, Error::AccountingMismatch);
        }
        total.principal -= position.principal;
        total.principal_times_start = total
            .principal_times_start
            .sub(&position.principal_times_start);
        let next_cash = add(e, cash(&e), paid);
        let _ = add(e, add(e, next_cash, debt(&e) - old), 1);
        set_cash(e, next_cash);
        set_accrual(e, &Key::Accrual, &total);
        e.storage().persistent().remove(&key);
        put_debt(e, &holder, old, 0, paid);
    }
    // 고정 Market이 계산한 상환 수수료를 대여자 현금에서 떼어 전송한다. Market을 재호출하지 않는다.
    // 수령자 trustline 해제 등으로 전송이 실패해도 상환을 막지 않도록 수수료를 보류 장부로 옮긴다.
    // 실제로 전송했으면 true, 보류했으면 false를 반환한다.
    pub fn pay_fee(e: Env, recipient: Address, amount: i128) -> bool {
        addr(&e, Key::Market).require_auth();
        if amount <= 0 || recipient == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        if amount > cash(&e) {
            panic_with_error!(&e, Error::InsufficientCash);
        }
        let before = actual_cash(&e);
        set_cash(&e, cash(&e) - amount);
        let sent = matches!(
            token::Client::new(&e, &Vault::query_asset(&e)).try_transfer(
                &e.current_contract_address(),
                &recipient,
                &amount,
            ),
            Ok(Ok(()))
        );
        if sent {
            if actual_cash(&e) != before - amount {
                panic_with_error!(&e, Error::TransferMismatch);
            }
        } else {
            // 실패한 전송은 롤백되므로 실제 잔고는 그대로여야 한다.
            if actual_cash(&e) != before {
                panic_with_error!(&e, Error::TransferMismatch);
            }
            let k = Key::DeferredFee;
            e.storage()
                .persistent()
                .set(&k, &add(&e, deferred_fee(&e), amount));
            bump(&e, &k);
        }
        sent
    }
    // 보류 중인 프로토콜 수수료 합계를 조회한다.
    pub fn deferred_fees(e: Env) -> i128 {
        deferred_fee(&e)
    }
    // 고정 Market의 요청으로 보류 수수료 전액을 수령자에게 전송한다. 전송 실패 시 보류 상태를 유지한다.
    pub fn claim_deferred_fee(e: Env, recipient: Address) -> i128 {
        addr(&e, Key::Market).require_auth();
        if recipient == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        let amount = deferred_fee(&e);
        if amount == 0 {
            return 0;
        }
        e.storage().persistent().remove(&Key::DeferredFee);
        let before = actual_cash(&e);
        token::Client::new(&e, &Vault::query_asset(&e)).transfer(
            &e.current_contract_address(),
            &recipient,
            &amount,
        );
        if actual_cash(&e) != before - amount {
            panic_with_error!(&e, Error::TransferMismatch);
        }
        amount
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(e: Env, holder: Address) {
        let _ = debt(&e);
        let _ = cash(&e);
        let _ = accrual(&e, &Key::Accrual);
        let _ = deferred_fee(&e);
        // 지분 수량과 총공급량은 OpenZeppelin의 영속 키임. 기한이 있는 위임 한도는 제외함
        let _ = TotalSupply::total_supply(&e);
        let _ = Base::balance(&e, &holder);
        if Self::position_due(e.clone(), holder.clone()) > 0 {
            let _ = accrual(&e, &Key::HolderAccrual(holder));
        }
    }
}
pub struct RepoVault;
impl stellar_tokens::fungible::ContractOverrides for RepoVault {}
impl stellar_tokens::fungible::total_supply::TotalSupplyOverrides for RepoVault {}
impl stellar_tokens::vault::VaultOverrides for RepoVault {}
#[contractimpl]
impl LendingVault {
    // 보유자의 지분을 OpenZeppelin 소각 경로로 처리한다. 현금을 인출하는 redeem과 다르다.
    pub fn burn(e: Env, from: Address, amount: i128) {
        TotalSupply::burn(&e, &from, amount);
    }
    // 위임된 지분 소각을 OpenZeppelin 승인·allowance 경로로 처리한다.
    pub fn burn_from(e: Env, spender: Address, from: Address, amount: i128) {
        TotalSupply::burn_from(&e, &spender, &from, amount);
    }
}
#[contractimpl(contracttrait)]
impl FungibleToken for LendingVault {
    type ContractType = RepoVault;
    // 기초 자산과 오프셋에 따라 지분 표시 소수 자릿수를 조회한다.
    fn decimals(e: &Env) -> u32 {
        Vault::decimals(e)
    }
    // 수령 자격을 검사한 뒤 지분을 이전한다. 송신자 승인과 잔고 처리는 OpenZeppelin에 위임한다.
    fn transfer(e: &Env, from: Address, to: MuxedAddress, amount: i128) {
        receipt(e, &to.address());
        Base::transfer(e, &from, &to, amount);
    }
    // 수령 자격을 검사한 뒤 allowance를 사용하는 지분 이전을 OpenZeppelin에 위임한다.
    fn transfer_from(e: &Env, spender: Address, from: Address, to: Address, amount: i128) {
        receipt(e, &to);
        Base::transfer_from(e, &spender, &from, &to, amount);
    }
}
#[contractimpl(contracttrait)]
impl FungibleTotalSupply for LendingVault {}
// OpenZeppelin 기본 Vault는 현금만 평가하므로 여기서는 모든 가격 함수를 현금 + 채권 기준으로 재정의한다.
// All pricing methods are overridden: OZ's default Vault prices cash only.
#[contractimpl(contracttrait)]
impl FungibleVault for LendingVault {
    // LendingVault가 현금으로 사용하는 기초 SAC 주소를 조회한다.
    fn query_asset(e: &Env) -> Address {
        Vault::query_asset(e)
    }
    // 내부 현금 + 현재 발생 채무 - 미정산 수수료를 총자산으로 반환한다.
    fn total_assets(e: &Env) -> i128 {
        assets(e)
    }
    // 자산 수량을 현재 장부 비율에 따라 지분 수량으로 내림 환산한다.
    fn convert_to_shares(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    // 지분 수량을 현재 순자산 기준의 자산 수량으로 내림 환산한다.
    fn convert_to_assets(e: &Env, x: i128) -> i128 {
        value(e, x, false)
    }
    // 입금할 현금에 대해 받을 지분을 내림 계산한다. 자산은 이동하지 않는다.
    fn preview_deposit(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    // 목표 지분 발행에 필요한 현금을 올림 계산한다.
    fn preview_mint(e: &Env, x: i128) -> i128 {
        value(e, x, true)
    }
    // 지정 현금을 인출할 때 소각해야 할 지분 수량을 올림 계산한다.
    fn preview_withdraw(e: &Env, x: i128) -> i128 {
        shares(e, x, true)
    }
    // 소각할 지분으로 받을 현금을 내림 계산한다.
    fn preview_redeem(e: &Env, x: i128) -> i128 {
        value(e, x, false)
    }
    // 수령 자격과 자산·지분의 정수 범위를 고려한 입금 상한을 계산한다.
    fn max_deposit(e: &Env, receiver: Address) -> i128 {
        if !accepts(e, &receiver) {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        let room = asset_room(e);
        room.min(capacity(
            e,
            i128::MAX - VIRTUAL_SHARES - supply,
            total + 1,
            supply + VIRTUAL_SHARES,
        ))
    }
    // 수령 자격과 정수 범위를 고려한 지분 발행 상한을 계산한다.
    fn max_mint(e: &Env, receiver: Address) -> i128 {
        if !accepts(e, &receiver) {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        (i128::MAX - VIRTUAL_SHARES - supply).min(capacity(
            e,
            asset_room(e),
            supply + VIRTUAL_SHARES,
            total + 1,
        ))
    }
    // 소유자 지분의 가치와 실제 현금 중 작은 값을 출금 한도로 삼는다.
    fn max_withdraw(e: &Env, owner: Address) -> i128 {
        cash(e).min(value(e, Base::balance(e, &owner), false))
    }
    // 보유 지분과 현재 현금으로 감당할 수 있는 지분 수량 중 작은 값을 반환한다.
    fn max_redeem(e: &Env, owner: Address) -> i128 {
        Base::balance(e, &owner).min(shares(e, cash(e), false))
    }
    // 대여자 현금을 받고 내림 계산한 지분을 발행한다. 실제 현금 증가와 이벤트를 확인한다.
    fn deposit(e: &Env, amount: i128, receiver: Address, from: Address, operator: Address) -> i128 {
        enter(e, &receiver, &from, &operator);
        nonnegative(e, amount);
        if amount > Self::max_deposit(e, receiver.clone()) {
            panic_with_error!(e, Error::Overflow)
        }
        let s = shares(e, amount, false);
        receive_cash(e, &receiver, amount, s, &from, &operator);
        s
    }
    // 목표 지분을 발행하고 올림 계산한 현금을 대여자에게서 받는다.
    fn mint(e: &Env, s: i128, receiver: Address, from: Address, operator: Address) -> i128 {
        enter(e, &receiver, &from, &operator);
        nonnegative(e, s);
        if s > Self::max_mint(e, receiver.clone()) {
            panic_with_error!(e, Error::Overflow)
        }
        let amount = value(e, s, true);
        receive_cash(e, &receiver, amount, s, &from, &operator);
        amount
    }
    // operator 승인으로 지정 현금을 지급하고 필요한 지분을 올림 소각한다.
    // operator와 owner가 다르면 내부 OpenZeppelin 경로에서 지분 allowance를 사용한다.
    fn withdraw(
        e: &Env,
        amount: i128,
        receiver: Address,
        owner: Address,
        operator: Address,
    ) -> i128 {
        operator.require_auth();
        nonnegative(e, amount);
        if amount > Self::max_withdraw(e, owner.clone()) {
            panic_with_error!(e, Error::InsufficientCash)
        }
        let s = shares(e, amount, true);
        pay_cash(e, &receiver, &owner, amount, s, &operator);
        s
    }
    // amount는 소각할 LV 지분 수량이다. operator 승인 후 현금을 내림 지급하며 유휴 현금 한도를 넘을 수 없다.
    fn redeem(e: &Env, amount: i128, receiver: Address, owner: Address, operator: Address) -> i128 {
        operator.require_auth();
        nonnegative(e, amount);
        if amount > Self::max_redeem(e, owner.clone()) {
            panic_with_error!(e, Error::InsufficientCash)
        }
        let assets = value(e, amount, false);
        pay_cash(e, &receiver, &owner, assets, amount, &operator);
        assets
    }
}
#[cfg(test)]
mod test;
