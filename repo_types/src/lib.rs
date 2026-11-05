#![no_std]
use soroban_sdk::{
    contractclient, contracterror, contracttype, panic_with_error, Address, BytesN, Env, U256,
};
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AssetKind {
    BaseSac,
    LendingShare,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetConfig {
    pub kind: AssetKind,
    pub base_asset: Address,
    pub depth: u32,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketParams {
    pub lender: Address,
    pub collateral: Address,
    pub cash: Address,
    pub adapter: Address,
    pub maturity: u64,
    pub rate_bps: u32,
    pub borrow_ltv: u32,
    pub liquidation_ltv: u32,
    pub max_discount: u32,
    pub notice: u64,
    pub ladder: u64,
    pub cure: u64,
    pub priority: u64,
    pub min_principal: i128,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketConfig {
    pub params: MarketParams,
    pub lending_vault: Address,
    pub router: Address,
    pub vault_factory: Address,
    pub market_factory: Address,
    pub registry: Address,
    pub controller: Address,
    pub depth: u32,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Position {
    pub principal: i128,
    pub due: i128,
    pub opened: u64,
    pub cure_until: Option<u64>,
    pub default_at: Option<u64>,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketRecord {
    pub lending_vault: Address,
    pub collateral: Address,
    pub cash: Address,
    pub depth: u32,
    pub maturity: u64,
}
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidAmount = 100,
    InvalidConfig = 101,
    UnknownMarket = 102,
    Ineligible = 103,
    Paused = 104,
    Maturity = 105,
    PositionExists = 106,
    NoPosition = 107,
    Undercollateralized = 108,
    NotDefaultable = 109,
    NotClaimant = 110,
    NotDefaulted = 111,
    Priority = 112,
    NotLiquidatable = 113,
    Depth = 114,
    UnsupportedAsset = 115,
    Overflow = 116,
    InvalidRecipient = 117,
    AlreadyDefaulted = 118,
    NoCollateral = 119,
    AlreadyCreated = 120,
    MissingState = 121,
}
pub fn require(e: &Env, ok: bool, err: Error) {
    if !ok {
        panic_with_error!(e, err)
    }
}
pub fn add(e: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
pub fn time_add(e: &Env, a: u64, b: u64) -> u64 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
pub fn mul_div(e: &Env, x: i128, n: i128, d: i128, up: bool) -> i128 {
    require(e, x >= 0 && n >= 0 && d > 0, Error::InvalidAmount);
    let p = U256::from_u128(e, x as u128).mul(&U256::from_u128(e, n as u128));
    let den = U256::from_u128(e, d as u128);
    let q = p.div(&den);
    let v = q
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    if up && p != q.mul(&den) {
        add(e, v, 1)
    } else {
        v
    }
}
pub fn accrued(e: &Env, principal: i128, rate: u32, seconds: u64) -> i128 {
    let n = (rate as i128)
        .checked_mul(seconds as i128)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    add(
        e,
        principal,
        mul_div(e, principal, n, 10000 * 360 * 86400, true),
    )
}
pub fn bump(e: &Env) {
    e.storage().instance().extend_ttl(100_000, 500_000)
}
#[contractclient(name = "RegistryClient")]
pub trait Registry {
    fn is_eligible(e: Env, who: Address, asset: Address) -> bool;
    fn openings_paused(e: Env) -> bool;
    fn is_delegate(e: Env, participant: Address, agent: Address) -> bool;
}
#[contractclient(name = "FactoryClient")]
pub trait Factory {
    fn asset_config(e: Env, asset: Address) -> Option<AssetConfig>;
    fn market_info(e: Env, market: Address) -> Option<MarketRecord>;
    fn market_asset(e: Env, market: Address) -> Option<Address>;
    fn can_receive(e: Env, asset: Address, recipient: Address) -> bool;
}
#[contractclient(name = "VaultFactoryClient")]
pub trait VaultFactory {
    fn vault_identity(e: Env, vault: Address) -> Option<(Address, Address)>;
    fn vault_of(e: Env, owner: Address, asset: Address) -> Option<Address>;
    fn compute_address(e: Env, owner: Address, asset: Address) -> Address;
}
#[contractclient(name = "CollateralClient")]
pub trait Collateral {
    fn owner(e: Env) -> Address;
    fn asset(e: Env) -> Address;
    fn deposit(e: Env, amount: i128);
    fn withdraw(e: Env, amount: i128);
    fn lock(e: Env, market: Address, amount: i128);
    fn release(e: Env, market: Address);
    fn seize(e: Env, market: Address, recipient: Address, amount: i128);
    fn allocation(e: Env, market: Address) -> i128;
    fn sync_balance(e: Env) -> (i128, i128);
}
#[contractclient(name = "LendingClient")]
pub trait Lending {
    fn balance(e: Env, account: Address) -> i128;
    fn query_asset(e: Env) -> Address;
    fn convert_to_assets(e: Env, shares: i128) -> i128;
    fn convert_to_shares(e: Env, assets: i128) -> i128;
    fn preview_withdraw(e: Env, assets: i128) -> i128;
    fn pay_out(e: Env, holder: Address, principal: i128, due: i128);
    fn settle(e: Env, holder: Address, payer: Address, paid: i128, remaining: i128);
    fn deposit(e: Env, assets: i128, receiver: Address, from: Address, operator: Address) -> i128;
    fn withdraw(e: Env, assets: i128, receiver: Address, owner: Address, operator: Address)
        -> i128;
}
#[contractclient(name = "MarketClient")]
pub trait Market {
    fn config(e: Env) -> MarketConfig;
    fn position(e: Env, holder: Address) -> Option<Position>;
    fn open_position(e: Env, holder: Address, collateral: i128, principal: i128);
    fn check_position(e: Env, holder: Address) -> bool;
    fn check_margin(e: Env, holder: Address);
    fn is_claimant(e: Env, who: Address) -> bool;
    fn mark_default(e: Env, holder: Address, by: Address);
}
#[contractclient(name = "AdapterClient")]
pub trait Adapter {
    fn quote(e: Env, asset: Address, cash: Address, amount: i128) -> i128;
    fn amount_for_value(e: Env, asset: Address, cash: Address, value: i128) -> i128;
}
#[contractclient(name = "HashClient")]
pub trait Hash {
    fn wasm_hash(e: Env) -> BytesN<32>;
}
