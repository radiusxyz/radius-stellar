#![no_std]

// 여러 컨트랙트가 공유하는 설정·포지션·오류와 호출 인터페이스를 정의한다.
// contractclient trait는 상대 컨트랙트 호출용이며 그 함수의 실제 구현은 각 컨트랙트에 있다.
// 금액은 토큰 최소 단위, 비율은 10,000분율(bps), 시각·기간은 초를 사용한다.

use soroban_sdk::{
    contractclient, contracterror, contracttype, panic_with_error, Address, BytesN, Env, Vec, U256,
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
    // 참여 자격을 조회할 기초 SAC 주소
    pub base_asset: Address,
    // 재담보 깊이: 기초 자산은 0, 첫 시장·지분은 1
    pub depth: u32,
}
// 생성자가 지정하는 거래 조건. 어댑터·LTV·일수 기준은 ProtocolConfig에서 공급한다.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketRequest {
    pub lender: Address,
    pub collateral: Address,
    pub cash: Address,
    pub maturity: u64,
    pub rate_bps: u32,
    pub liquidation_ltv: u32,
    pub max_discount: u32,
    pub notice: u64,
    pub ladder: u64,
    pub cure: u64,
    pub priority: u64,
    // 기존 최소 지급 원금 정책은 최소 잔여 채무와 구분해 유지한다.
    pub min_principal: i128,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollateralProfile {
    pub collateral_vault_factory: Address,
    pub price_adapter: Address,
    pub participants: Address,
    // TODO: nav_floor — NAV API 연동 이후 별도 설계한다. 현재 저장·검사하지 않는다.
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LendingPolicy {
    // 현금 토큰 최소 단위로 표시한 최소 채무. USD 소수점 없는 숫자가 아니다.
    pub min_debt: i128,
    pub day_count_basis: u32,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolPolicy {
    pub fee_bps: u32,
    pub fee_recipient: Option<Address>,
    pub max_rehypothecation_depth: u32,
    pub revision: u64,
}
#[contractclient(name = "ProtocolConfigClient")]
pub trait ProtocolConfiguration {
    fn policy(e: Env) -> ProtocolPolicy;
    fn lending_policy(e: Env, asset: Address) -> Option<LendingPolicy>;
    fn collateral_profile(e: Env, collateral: Address) -> Option<CollateralProfile>;
    fn borrow_ltv(e: Env, collateral: Address, depth: u32) -> Option<u32>;
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketParams {
    // 시장 생성·자금 공급을 승인하는 고정 대여자
    pub lender: Address,
    // 담보 토큰 주소: 기초 SAC 또는 등록된 DebtVault 지분
    pub collateral: Address,
    // 대출·상환에 사용하는 현금 SAC 주소
    pub cash: Address,
    // 담보와 현금의 가치 환산을 담당하는 고정 어댑터
    pub adapter: Address,
    // 시장 만기: Unix 초
    pub maturity: u64,
    // 연 단리 금리: 10,000bps = 100%
    pub rate_bps: u32,
    // ProtocolConfig에서 선택한 360 또는 365를 시장 생성 시 고정한다.
    pub year_basis_days: u32,
    // 개시·보충 검사에 사용하는 차입 LTV: 10,000분율
    pub borrow_ltv: u32,
    // 시장 조건으로 저장·범위 검사하는 청산 LTV. 현재 시간별 청산 기준은 borrow_ltv에서 계산한다.
    pub liquidation_ltv: u32,
    // 일반 청산인에게 적용할 할인율: 10,000 미만의 bps
    pub max_discount: u32,
    // 부도 선언을 청구권자·대리인에 우선 허용하는 기간: 초
    pub notice: u64,
    // 부도 후 청산 기준이 0까지 하락하는 기간: 초
    pub ladder: u64,
    // 담보 부족을 보충할 유예 기간: 초
    pub cure: u64,
    // 부도 후 청구권자 청산 우선 기간: 초
    pub priority: u64,
    // 허용할 최소 대출 원금: 현금 최소 단위
    pub min_principal: i128,
}
impl From<&MarketParams> for MarketRequest {
    fn from(p: &MarketParams) -> Self {
        Self {
            lender: p.lender.clone(),
            collateral: p.collateral.clone(),
            cash: p.cash.clone(),
            maturity: p.maturity,
            rate_bps: p.rate_bps,
            liquidation_ltv: p.liquidation_ltv,
            max_discount: p.max_discount,
            notice: p.notice,
            ladder: p.ladder,
            cure: p.cure,
            priority: p.priority,
            min_principal: p.min_principal,
        }
    }
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketConfig {
    // 생성 시점의 정책 증빙. 이후 Config 변경은 이 시장의 조건을 바꾸지 않는다.
    pub protocol_policy: ProtocolPolicy,
    pub min_debt: i128,
    pub params: MarketParams,
    pub lending_vault: Address,
    pub router: Address,
    pub vault_factory: Address,
    pub market_factory: Address,
    pub registry: Address,
    pub controller: Address,
    // 재담보 깊이: 기초 자산은 0, 첫 시장·지분은 1
    pub depth: u32,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Position {
    // 개시 때 지급한 원금 P1
    pub principal: i128,
    // 잔여 채무: 개시 시 P2, 상환·청산·조기 부도에 따라 감소
    pub due: i128,
    // 포지션 개시 시각: Unix 초
    pub opened: u64,
    // 보충 기한. 부족 상태가 아니면 None
    pub cure_until: Option<u64>,
    // 부도 선언 시각. 정상 상태면 None
    pub default_at: Option<u64>,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketRecord {
    pub lending_vault: Address,
    // 담보 토큰 주소: 기초 SAC 또는 등록된 DebtVault 지분
    pub collateral: Address,
    // 대출·상환에 사용하는 현금 SAC 주소
    pub cash: Address,
    // 재담보 깊이: 기초 자산은 0, 첫 시장·지분은 1
    pub depth: u32,
    // 시장 만기: Unix 초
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
// 조건이 거짓이면 지정된 프로토콜 오류로 호출을 중단한다.
pub fn require(e: &Env, ok: bool, err: Error) {
    if !ok {
        panic_with_error!(e, err)
    }
}
// 덧셈 오버플로를 검사하고 범위를 넘으면 거래를 실패시킨다.
pub fn add(e: &Env, a: i128, b: i128) -> i128 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
// 만기·통지·보충 기한의 초 단위 덧셈에서 오버플로를 방지한다.
pub fn time_add(e: &Env, a: u64, b: u64) -> u64 {
    a.checked_add(b)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow))
}
// 양수 범위의 x*n/d를 U256 중간값으로 계산하고 up이면 올림한다.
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
// ACT/360 또는 ACT/365 Fixed 기준 단리로 원금 + 경과 이자를 계산한다. 수취할 이자는 최소 단위로 올림한다.
pub fn accrued(e: &Env, principal: i128, rate: u32, seconds: u64, year_basis_days: u32) -> i128 {
    require(
        e,
        matches!(year_basis_days, 360 | 365),
        Error::InvalidConfig,
    );
    let n = (rate as i128)
        .checked_mul(seconds as i128)
        .unwrap_or_else(|| panic_with_error!(e, Error::Overflow));
    add(
        e,
        principal,
        mul_div(
            e,
            principal,
            n,
            10000 * year_basis_days as i128 * 86400,
            true,
        ),
    )
}
// 스토리지의 TTL(원장 보존 기간)을 연장해 사용 중인 상태의 만료를 늦춘다.
pub fn bump(e: &Env) {
    e.storage().instance().extend_ttl(100_000, 500_000)
}
#[contractclient(name = "RegistryClient")]
pub trait Registry {
    // 해당 자산 또는 지분의 기초 SAC에서 보유 승인 상태를 조회한다.
    fn is_eligible(e: Env, who: Address, asset: Address) -> bool;
    // 신규 시장 생성·대출 개시 중지 상태를 조회한다.
    fn openings_paused(e: Env) -> bool;
    // 참여자가 해당 주소를 대리인으로 등록했는지 조회한다.
    fn is_delegate(e: Env, participant: Address, agent: Address) -> bool;
}
#[contractclient(name = "FactoryClient")]
pub trait Factory {
    // 자산 종류, 기초 SAC, 재담보 깊이 등의 등록 정보를 조회한다.
    fn asset_config(e: Env, asset: Address) -> Option<AssetConfig>;
    // 팩토리에 등록된 시장의 담보·현금·만기·깊이 정보를 조회한다.
    fn market_info(e: Env, market: Address) -> Option<MarketRecord>;
    // 등록된 시장이 받는 담보 자산 주소를 조회한다.
    fn market_asset(e: Env, market: Address) -> Option<Address>;
    // 수령자의 자격 또는 등록된 지분 담보 볼트 여부를 확인한다.
    fn can_receive(e: Env, asset: Address, recipient: Address) -> bool;
}
#[contractclient(name = "VaultFactoryClient")]
pub trait VaultFactory {
    // 이 팩토리가 만든 볼트의 소유자와 보관 자산을 조회한다.
    fn vault_identity(e: Env, vault: Address) -> Option<(Address, Address)>;
    // 소유자·자산 조합으로 이미 배포된 볼트를 조회한다. 없으면 None이다.
    fn vault_of(e: Env, owner: Address, asset: Address) -> Option<Address>;
    // 소유자·자산에서 유도한 salt로 배포 전 볼트 주소를 계산한다.
    fn compute_address(e: Env, owner: Address, asset: Address) -> Address;
}
#[contractclient(name = "CollateralClient")]
pub trait Collateral {
    // 이 담보 볼트에 고정된 소유자 주소를 반환한다.
    fn owner(e: Env) -> Address;
    // 이 담보 볼트가 보관하는 토큰 컨트랙트 주소를 반환한다.
    fn asset(e: Env) -> Address;
    fn allocations(e: Env) -> Vec<VaultAllocation>;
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
    // DebtVault가 현금으로 사용하는 기초 SAC 주소를 조회한다.
    fn query_asset(e: Env) -> Address;
    // 지분 수량을 현금과 잔여 청구권 장부값 기준의 자산 수량으로 내림 환산한다.
    fn convert_to_assets(e: Env, shares: i128) -> i128;
    // 자산 수량을 현재 장부 비율에 따라 지분 수량으로 내림 환산한다.
    fn convert_to_shares(e: Env, assets: i128) -> i128;
    // 지정 현금을 인출할 때 소각해야 할 지분 수량을 올림 계산한다.
    fn preview_withdraw(e: Env, assets: i128) -> i128;
    fn pay_out(e: Env, holder: Address, principal: i128, due: i128);
    fn settle(e: Env, holder: Address, payer: Address, paid: i128, remaining: i128);
    fn deposit(e: Env, assets: i128, receiver: Address, from: Address, operator: Address) -> i128;
    fn withdraw(e: Env, assets: i128, receiver: Address, owner: Address, operator: Address)
        -> i128;
}
#[contractclient(name = "MarketClient")]
pub trait Market {
    // 배포 시 고정한 설정을 조회한다.
    fn config(e: Env) -> MarketConfig;
    // 보유자의 원금·잔여 채무·개시·보충·부도 상태를 조회한다.
    fn position(e: Env, holder: Address) -> Option<Position>;
    fn repay(e: Env, holder: Address, payer: Address);
    fn open_position(e: Env, holder: Address, collateral: i128, principal: i128);
    // 담보를 현금 가치로 환산하여 잔여 채무가 차입 LTV 이내인지 검사한다.
    fn check_position(e: Env, holder: Address) -> bool;
    // 실제 담보 잔고를 동기화한 뒤 부족하면 보충 기한을 시작하고 충분하면 해제한다.
    fn check_margin(e: Env, holder: Address);
    // 지분 직접 보유 또는 본인의 지분 볼트 보유를 통해 현재 청구권자인지 확인한다.
    fn is_claimant(e: Env, who: Address) -> bool;
    fn mark_default(e: Env, holder: Address, by: Address);
}
#[contractclient(name = "AdapterClient")]
pub trait Adapter {
    // 담보 수량을 현금 자산의 최소 단위로 환산한다. 지분은 기초 현금으로 먼저 환산한다.
    fn quote(e: Env, asset: Address, cash: Address, amount: i128) -> i128;
    // 현금 가치에 대응하는 담보 수량을 내림 계산한다. 지분도 같은 가치 상한을 검사한다.
    fn amount_for_value(e: Env, asset: Address, cash: Address, value: i128) -> i128;
}
#[contractclient(name = "HashClient")]
pub trait Hash {
    // 새 볼트 배포에 사용할 WASM 코드 해시를 반환한다.
    fn wasm_hash(e: Env) -> BytesN<32>;
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VaultAllocation {
    pub market: Address,
    pub amount: i128,
}

#[cfg(test)]
mod test;
