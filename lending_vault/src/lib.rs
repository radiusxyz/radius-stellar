#![no_std]
use radius_repo_types::{NavClient, NavPolicy};

// 시장별 현금을 보관하고 대여자의 청구권을 지분 토큰으로 표현한다.
// 지분 가격은 유휴 현금 + 잔여 청구권 장부값으로 계산하며, 출금은 실제 현금 한도에 묶인다.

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
}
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
    e.storage().instance().extend_ttl(100_000, 500_000);
    e.storage().persistent().extend_ttl(k, 100_000, 500_000);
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
// 기초 SAC에서 이 볼트가 실제로 보유한 현금 잔고를 읽는다.
fn cash(e: &Env) -> i128 {
    token::Client::new(e, &Vault::query_asset(e)).balance(&e.current_contract_address())
}
// 실제 현금과 잔여 채권을 더한 총자산 장부값이다. 전액이 즉시 출금 가능한 현금은 아니다.
fn assets(e: &Env) -> i128 {
    add(e, cash(e), debt(e))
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
// 자산을 지분으로 환산한다. 분자·분모에 가상 지분·자산 1을 더하고 지정된 반올림을 적용한다.
fn shares(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, TotalSupply::total_supply(e), 1),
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
        add(e, TotalSupply::total_supply(e), 1),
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
    ) {
        lender.require_auth();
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
        Vault::set_asset(&e, asset);
        Vault::set_decimals_offset(&e, 0);
        Base::set_metadata(
            &e,
            Vault::decimals(&e),
            String::from_str(&e, "radius Lending Vault"),
            String::from_str(&e, "rlVault"),
        );
    }
    // 시장에 고정된 대여자 주소를 조회한다.
    pub fn nav_policy(e: Env) -> NavPolicy {
        e.storage().instance().extend_ttl(100_000, 500_000);
        e.storage().instance().get(&Key::NavPolicy).unwrap()
    }
    pub fn maturity(e: Env) -> u64 {
        e.storage().instance().extend_ttl(100_000, 500_000);
        e.storage().instance().get(&Key::Maturity).unwrap()
    }
    pub fn lender(e: Env) -> Address {
        addr(&e, Key::Lender)
    }
    // 이 볼트의 지급·정산을 요청할 수 있는 고정 시장 주소를 조회한다.
    pub fn market(e: Env) -> Address {
        addr(&e, Key::Market)
    }
    // 지금 실제로 보유한 현금 잔고를 반환한다.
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
    /// Only the fixed Market may open a receivable and pay cash. It validates
    /// Router authority, borrower consent, maturity, pricing and collateral.
    // 고정 Market만 원금을 지급하고 상환 청구권을 기록할 수 있다. 추가 차입 청구권을 누적하고 잔고 부족·전송 불일치를 거부한다.
    pub fn pay_out(e: Env, holder: Address, principal: i128, due: i128) {
        addr(&e, Key::Market).require_auth();
        if principal <= 0 || due < principal || holder == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidAmount)
        }
        let old_due = Self::position_due(e.clone(), holder.clone());
        let new_due = add(&e, old_due, due);
        let before = cash(&e);
        if principal > before {
            panic_with_error!(&e, Error::InsufficientCash)
        }
        // Every conversion reserves one virtual asset. Reject an opening
        // that would make pricing overflow after the cash payout.
        let projected = add(&e, before - principal, add(&e, debt(&e), due));
        let _ = add(&e, projected, 1);
        put_debt(&e, &holder, old_due, new_due, principal);
        let t = token::Client::new(&e, &Vault::query_asset(&e));
        let b = t.balance(&holder);
        t.transfer(&e.current_contract_address(), &holder, &principal);
        if cash(&e) != before - principal || t.balance(&holder) != add(&e, b, principal) {
            panic_with_error!(&e, Error::TransferMismatch)
        }
    }
    /// Market supplies settlement amount and remaining receivable after validating
    /// repayment/accrued repayment/liquidation. No calls back into Market.
    // 고정 Market이 검증한 상환·청산 금액을 수납하고 남은 청구권으로 장부를 갱신한다.
    // 실제 지급액이 있으면 지급자 승인도 요구한다. 상환 할인·손실의 정당성은 Market이 판단한다.
    pub fn settle(e: Env, holder: Address, payer: Address, paid: i128, remaining: i128) {
        addr(&e, Key::Market).require_auth();
        nonnegative(&e, paid);
        nonnegative(&e, remaining);
        let old = Self::position_due(e.clone(), holder.clone());
        if old == 0 {
            panic_with_error!(&e, Error::UnknownPosition)
        }
        if remaining >= old || paid > old - remaining || payer == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidSettlement)
        }
        let before = cash(&e);
        if paid > 0 {
            payer.require_auth();
            token::Client::new(&e, &Vault::query_asset(&e)).transfer(
                &payer,
                &e.current_contract_address(),
                &paid,
            );
        }
        if cash(&e) != add(&e, before, paid) {
            panic_with_error!(&e, Error::TransferMismatch)
        }
        let projected = add(&e, cash(&e), add(&e, debt(&e) - old, remaining));
        let _ = add(&e, projected, 1);
        put_debt(&e, &holder, old, remaining, paid);
    }
    // 고정 Market이 계산한 상환 수수료를 전송한다. Market을 재호출하지 않는다.
    pub fn pay_fee(e: Env, recipient: Address, amount: i128) {
        addr(&e, Key::Market).require_auth();
        if amount <= 0 || recipient == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidSettlement);
        }
        let before = cash(&e);
        token::Client::new(&e, &Vault::query_asset(&e)).transfer(
            &e.current_contract_address(),
            &recipient,
            &amount,
        );
        if cash(&e) != before - amount {
            panic_with_error!(&e, Error::TransferMismatch);
        }
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(e: Env, holder: Address) {
        let _ = debt(&e);
        let _ = Self::position_due(e.clone(), holder);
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
    // 현금 + 잔여 채권 장부값을 지분 가격 계산의 총자산으로 반환한다.
    fn total_assets(e: &Env) -> i128 {
        assets(e)
    }
    // 자산 수량을 현재 장부 비율에 따라 지분 수량으로 내림 환산한다.
    fn convert_to_shares(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    // 지분 수량을 현금과 잔여 청구권 장부값 기준의 자산 수량으로 내림 환산한다.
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
        if receiver != addr(e, Key::Lender)
            || e.ledger().timestamp() >= Self::maturity(e.clone())
            || !eligible(e, &receiver)
            || !nav_open(e)
        {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        let room = i128::MAX - 1 - total;
        room.min(capacity(e, i128::MAX - 1 - supply, total + 1, supply + 1))
    }
    // 수령 자격과 정수 범위를 고려한 지분 발행 상한을 계산한다.
    fn max_mint(e: &Env, receiver: Address) -> i128 {
        if receiver != addr(e, Key::Lender)
            || e.ledger().timestamp() >= Self::maturity(e.clone())
            || !eligible(e, &receiver)
            || !nav_open(e)
        {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        (i128::MAX - 1 - supply).min(capacity(e, i128::MAX - 1 - total, supply + 1, total + 1))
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
        if amount > 0 && s == 0 {
            panic_with_error!(e, Error::InvalidAmount)
        }
        let before = cash(e);
        Vault::deposit_internal(e, &receiver, amount, s, &from, &operator);
        if cash(e) != add(e, before, amount) {
            panic_with_error!(e, Error::TransferMismatch)
        }
        emit_deposit(e, &operator, &from, &receiver, amount, s);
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
        let before = cash(e);
        Vault::deposit_internal(e, &receiver, amount, s, &from, &operator);
        if cash(e) != add(e, before, amount) {
            panic_with_error!(e, Error::TransferMismatch)
        }
        emit_deposit(e, &operator, &from, &receiver, amount, s);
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
        let before = cash(e);
        Vault::withdraw_internal(e, &receiver, &owner, amount, s, &operator);
        if cash(e) != before - amount {
            panic_with_error!(e, Error::TransferMismatch)
        }
        emit_withdraw(e, &operator, &receiver, &owner, amount, s);
        s
    }
    // operator 승인으로 지정 지분을 소각하고 현금을 내림 지급한다. 유휴 현금 한도를 넘을 수 없다.
    fn redeem(e: &Env, s: i128, receiver: Address, owner: Address, operator: Address) -> i128 {
        operator.require_auth();
        nonnegative(e, s);
        if s > Self::max_redeem(e, owner.clone()) {
            panic_with_error!(e, Error::InsufficientCash)
        }
        let amount = value(e, s, false);
        if s > 0 && amount == 0 {
            panic_with_error!(e, Error::InvalidAmount)
        }
        let before = cash(e);
        Vault::withdraw_internal(e, &receiver, &owner, amount, s, &operator);
        if cash(e) != before - amount {
            panic_with_error!(e, Error::TransferMismatch)
        }
        emit_withdraw(e, &operator, &receiver, &owner, amount, s);
        amount
    }
}
#[cfg(test)]
mod test;
