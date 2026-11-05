#![no_std]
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
    LenderOnly = 5,
    InsufficientCash = 6,
    Overflow = 7,
    MissingAccounting = 8,
    PositionExists = 9,
    UnknownPosition = 10,
    TransferMismatch = 11,
    InvalidSettlement = 12,
}
#[contractclient(name = "RegistryClient")]
pub trait Registry {
    fn can_receive(env: Env, asset: Address, recipient: Address) -> bool;
}
#[contracttype]
#[derive(Clone)]
enum Key {
    Lender,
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
fn addr(e: &Env, k: Key) -> Address {
    e.storage().instance().get(&k).unwrap()
}
fn nonnegative(e: &Env, x: i128) {
    if x < 0 {
        panic_with_error!(e, Error::InvalidAmount)
    }
}
fn add(e: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
fn bump(e: &Env, k: &Key) {
    e.storage().instance().extend_ttl(100_000, 500_000);
    e.storage().persistent().extend_ttl(k, 100_000, 500_000);
}
fn debt(e: &Env) -> i128 {
    let n = e
        .storage()
        .persistent()
        .get(&Key::Debt)
        .unwrap_or_else(|| panic_with_error!(e, Error::MissingAccounting));
    bump(e, &Key::Debt);
    n
}
fn cash(e: &Env) -> i128 {
    token::Client::new(e, &Vault::query_asset(e)).balance(&e.current_contract_address())
}
fn assets(e: &Env) -> i128 {
    add(e, cash(e), debt(e))
}
fn eligible(e: &Env, to: &Address) -> bool {
    RegistryClient::new(e, &addr(e, Key::Registry)).can_receive(&e.current_contract_address(), to)
}
fn receipt(e: &Env, to: &Address) {
    if !eligible(e, to) {
        panic_with_error!(e, Error::Ineligible)
    }
}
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
fn shares(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, TotalSupply::total_supply(e), 1),
        add(e, assets(e), 1),
        up,
    )
}
fn value(e: &Env, x: i128, up: bool) -> i128 {
    ratio(
        e,
        x,
        add(e, assets(e), 1),
        add(e, TotalSupply::total_supply(e), 1),
        up,
    )
}
fn enter(e: &Env, receiver: &Address, from: &Address, operator: &Address) {
    if *from != addr(e, Key::Lender) {
        panic_with_error!(e, Error::LenderOnly)
    }
    from.require_auth();
    if operator != from {
        operator.require_auth();
    }
    receipt(e, receiver);
}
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
    pub fn __constructor(
        e: Env,
        lender: Address,
        asset: Address,
        market: Address,
        registry: Address,
    ) {
        lender.require_auth();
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
            String::from_str(&e, "Radius Lending Share"),
            String::from_str(&e, "rlSHARE"),
        );
    }
    pub fn lender(e: Env) -> Address {
        addr(&e, Key::Lender)
    }
    pub fn market(e: Env) -> Address {
        addr(&e, Key::Market)
    }
    pub fn available_cash(e: Env) -> i128 {
        cash(&e)
    }
    pub fn outstanding(e: Env) -> i128 {
        debt(&e)
    }
    pub fn position_due(e: Env, holder: Address) -> i128 {
        let k = Key::Position(holder);
        if e.storage().persistent().has(&k) {
            bump(&e, &k)
        }
        e.storage().persistent().get(&k).unwrap_or(0)
    }
    /// Only the fixed Market may open a receivable and pay cash. It validates
    /// Router authority, borrower consent, maturity, pricing and collateral.
    pub fn pay_out(e: Env, holder: Address, principal: i128, due: i128) {
        addr(&e, Key::Market).require_auth();
        if principal <= 0 || due < principal || holder == e.current_contract_address() {
            panic_with_error!(&e, Error::InvalidAmount)
        }
        if Self::position_due(e.clone(), holder.clone()) != 0 {
            panic_with_error!(&e, Error::PositionExists)
        }
        let before = cash(&e);
        if principal > before {
            panic_with_error!(&e, Error::InsufficientCash)
        }
        // Every conversion reserves one virtual asset. Reject an opening
        // that would make pricing overflow after the cash payout.
        let projected = add(&e, before - principal, add(&e, debt(&e), due));
        let _ = add(&e, projected, 1);
        put_debt(&e, &holder, 0, due, principal);
        let t = token::Client::new(&e, &Vault::query_asset(&e));
        let b = t.balance(&holder);
        t.transfer(&e.current_contract_address(), &holder, &principal);
        if cash(&e) != before - principal || t.balance(&holder) != add(&e, b, principal) {
            panic_with_error!(&e, Error::TransferMismatch)
        }
    }
    /// Market supplies settlement amount and remaining receivable after validating
    /// repayment/accrued repayment/liquidation. No calls back into Market.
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
    pub fn burn(e: Env, from: Address, amount: i128) {
        TotalSupply::burn(&e, &from, amount);
    }
    pub fn burn_from(e: Env, spender: Address, from: Address, amount: i128) {
        TotalSupply::burn_from(&e, &spender, &from, amount);
    }
}
#[contractimpl(contracttrait)]
impl FungibleToken for LendingVault {
    type ContractType = RepoVault;
    fn decimals(e: &Env) -> u32 {
        Vault::decimals(e)
    }
    fn transfer(e: &Env, from: Address, to: MuxedAddress, amount: i128) {
        receipt(e, &to.address());
        Base::transfer(e, &from, &to, amount);
    }
    fn transfer_from(e: &Env, spender: Address, from: Address, to: Address, amount: i128) {
        receipt(e, &to);
        Base::transfer_from(e, &spender, &from, &to, amount);
    }
}
#[contractimpl(contracttrait)]
impl FungibleTotalSupply for LendingVault {}
// All pricing methods are overridden: OZ's default Vault prices cash only.
#[contractimpl(contracttrait)]
impl FungibleVault for LendingVault {
    fn query_asset(e: &Env) -> Address {
        Vault::query_asset(e)
    }
    fn total_assets(e: &Env) -> i128 {
        assets(e)
    }
    fn convert_to_shares(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    fn convert_to_assets(e: &Env, x: i128) -> i128 {
        value(e, x, false)
    }
    fn preview_deposit(e: &Env, x: i128) -> i128 {
        shares(e, x, false)
    }
    fn preview_mint(e: &Env, x: i128) -> i128 {
        value(e, x, true)
    }
    fn preview_withdraw(e: &Env, x: i128) -> i128 {
        shares(e, x, true)
    }
    fn preview_redeem(e: &Env, x: i128) -> i128 {
        value(e, x, false)
    }
    fn max_deposit(e: &Env, receiver: Address) -> i128 {
        if !eligible(e, &receiver) {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        let room = i128::MAX - 1 - total;
        room.min(capacity(e, i128::MAX - 1 - supply, total + 1, supply + 1))
    }
    fn max_mint(e: &Env, receiver: Address) -> i128 {
        if !eligible(e, &receiver) {
            return 0;
        }
        let supply = TotalSupply::total_supply(e);
        let total = assets(e);
        (i128::MAX - 1 - supply).min(capacity(e, i128::MAX - 1 - total, supply + 1, total + 1))
    }
    fn max_withdraw(e: &Env, owner: Address) -> i128 {
        cash(e).min(value(e, Base::balance(e, &owner), false))
    }
    fn max_redeem(e: &Env, owner: Address) -> i128 {
        Base::balance(e, &owner).min(shares(e, cash(e), false))
    }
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
