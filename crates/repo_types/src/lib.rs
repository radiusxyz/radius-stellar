#![no_std]

pub mod upgrade;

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
// 시장 생성 입력 11개. 어댑터·일수 기준·우선 기간·청산 할인율은 ProtocolConfig에서 공급한다.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketParams {
    // ProtocolConfig의 담보·단계별 상한 이하로 선택하는 차입 LTV(bps).
    pub borrow_ltv: u32,
    // 고정 청산 임계값(bps). 기초 마켓은 차입 LTV보다 크고 할인과의 합이 10,000 이하인 값을 고르고,
    // 재담보 마켓은 0을 넘겨 하위 마켓의 값을 물려받는다.
    pub liquidation_ltv: u32,
    // 첫 차입 시 지급 직전 현금 잔고 대비 최소 원금 비율(1~10,000bps).
    pub min_first_draw_bps: u32,
    pub lender: Address,
    pub collateral: Address,
    pub asset: Address,
    pub maturity: u64,
    pub apr: u32,
    // LV 지분을 발행한 하위 마켓. 기초 SAC 담보이면 None.
    pub collateral_market: Option<Address>,
    // 지정 차입자. None이면 첫 성공 차입자로 고정. 자격 검사는 매번 적용.
    pub designated_borrower: Option<Address>,
    // 만기 후 청산이 열리기까지의 초. 기초 마켓은 ProtocolConfig 범위 안에서 고르고,
    // 재담보 마켓은 0을 넘겨 하위 마켓의 값을 물려받는다.
    pub grace_period: u64,
}
// 기존 Rust 호출부의 타입 별칭. 생성 요청은 위 11개 필드만 사용한다.
pub type MarketRequest = MarketParams;

// LendingVault가 Market 역호출 없이 현재 채권과 수수료를 계산하는 배포 고정 조건.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LendingTerms {
    pub apr: u32,
    pub year_basis_days: u32,
    pub fee_bps: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollateralProfile {
    pub collateral_vault_factory: Address,
    pub price_adapter: Address,
    pub participants: Address,
    // 청산인이 만기 채무를 넘어 받을 수 있는 담보 할인(bps). 1~MAX_LIQUIDATION_DISCOUNT_BPS
    pub liquidation_discount_bps: u32,
    // NAV 진입 정책은 동일 기초 담보의 nav_policy에서 별도 관리한다.
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NavPolicy {
    pub adapter: Address,
    // USD/담보 1토큰, 7자리 정수. 0.95 USD = 9_500_000.
    pub floor: i128,
}
#[contractclient(name = "NavClient")]
pub trait NavSource {
    fn collateral(e: Env) -> Address;
    fn get_price(e: Env) -> i128;
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LendingPolicy {
    // 현금 토큰 최소 단위의 첫 차입 원금 하한. 추가 차입에는 재적용하지 않는다.
    pub min_debt: i128,
    pub day_count_basis: u32,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProtocolPolicy {
    // 신규 시장 APR 상한(bps). 0이면 설정 전이므로 신규 생성 불가.
    pub max_apr: u32,
    // 생성 시점부터 만기까지 허용하는 최대 초. 0이면 신규 시장 생성 불가.
    pub max_term: u64,
    pub fee_bps: u32,
    pub fee_recipient: Option<Address>,
    pub max_rehypothecation_depth: u32,
    pub revision: u64,
    // 기초 마켓이 고를 수 있는 유예 기간의 범위(초). max 0은 설정 전이므로 신규 생성 불가.
    pub min_grace_period: u64,
    pub max_grace_period: u64,
    // 유예 기간 뒤 대여자만 만기 청산할 수 있는 기간(초). 0이면 우선 기간 없음
    pub lender_priority_period: u64,
}
// 청산 할인율 상한: 15%
pub const MAX_LIQUIDATION_DISCOUNT_BPS: u32 = 1_500;
// 유예 기간 하한: 10분. 상환은 만기에 열리므로 차입자가 청산 전 상환할 수 있는 최소 시간임
pub const GRACE_PERIOD_FLOOR: u64 = 600;
// 유예 기간과 대여자 우선 기간의 상한: 30일
pub const MAX_PERIOD: u64 = 30 * 86_400;
#[contractclient(name = "ProtocolConfigClient")]
pub trait ProtocolConfiguration {
    fn liquidation_ltv_cap(e: Env, asset: Address) -> Option<u32>;
    fn nav_policy(e: Env, collateral: Address) -> Option<NavPolicy>;
    fn policy(e: Env) -> ProtocolPolicy;
    fn lending_policy(e: Env, asset: Address) -> Option<LendingPolicy>;
    fn collateral_profile(e: Env, collateral: Address) -> Option<CollateralProfile>;
    fn borrow_ltv(e: Env, collateral: Address, depth: u32) -> Option<u32>;
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
// Factory가 생성 요청과 ProtocolConfig를 결합한 내부 저장 조건.
pub struct MarketTerms {
    // 첫 차입 원금의 현금 잔고 대비 하한(bps).
    pub min_first_draw_bps: u32,
    // 시장 생성·자금 공급을 승인하는 고정 대여자
    pub lender: Address,
    // 담보 토큰 주소: 기초 SAC 또는 등록된 LendingVault 지분
    pub collateral: Address,
    // 대출·상환에 사용하는 현금 SAC 주소
    pub asset: Address,
    // 담보와 현금의 가치 환산을 담당하는 고정 어댑터
    pub adapter: Address,
    // 시장 만기: Unix 초
    pub maturity: u64,
    // 연 단리 금리: 10,000bps = 100%
    pub apr: u32,
    // LV 지분을 발행한 하위 마켓. 기초 SAC 담보이면 None.
    pub collateral_market: Option<Address>,
    // 지정 차입자. None이면 첫 성공 차입자로 고정. 자격 검사는 매번 적용.
    pub designated_borrower: Option<Address>,
    // ProtocolConfig에서 선택한 360 또는 365를 시장 생성 시 고정한다.
    pub year_basis_days: u32,
    // 개시·보충 검사에 사용하는 차입 LTV: 10,000분율
    pub borrow_ltv: u32,
    // 고정 청산 임계값(bps). 차입 LTV보다 크고 할인과의 합이 10,000 이하임. 재담보 마켓은 하위 마켓 값과 같음
    pub liquidation_ltv: u32,
    // 만기 후 청산이 열리기까지의 초. 재담보 마켓은 하위 마켓 값과 같음
    pub grace_period: u64,
    // 유예 기간 뒤 대여자만 만기 청산할 수 있는 초. 재담보 마켓은 하위 마켓 값과 같음
    pub lender_priority_period: u64,
    // 청산 할인(bps). 기초 마켓은 담보 프로필에서, 재담보 마켓은 하위 마켓에서 복사함
    pub liquidation_discount_bps: u32,
}
impl MarketTerms {
    pub fn valid_ltv(&self) -> bool {
        self.borrow_ltv > 0
            && self.borrow_ltv < self.liquidation_ltv
            && self.liquidation_ltv <= 10_000
    }
    // 생성 시 고정하는 청산 조건의 절대 범위. 할인 뒤에도 담보 가치가 부채 이상이어야 하고,
    // 유예 기간은 프로토콜 하한·상한 안이며, 두 기한의 합이 u64를 넘지 않아야 함
    pub fn valid_liquidation_terms(&self) -> bool {
        self.liquidation_discount_bps > 0
            && self.liquidation_discount_bps <= MAX_LIQUIDATION_DISCOUNT_BPS
            && self.liquidation_ltv as u64 + self.liquidation_discount_bps as u64 <= 10_000
            && self.grace_period >= GRACE_PERIOD_FLOOR
            && self.grace_period <= MAX_PERIOD
            && self.lender_priority_period <= MAX_PERIOD
            && self.public_liquidation_opens_at().is_some()
    }
    // 대여자가 미상환 채무를 만기 청산할 수 있는 시각: 만기 + 유예 기간
    pub fn liquidation_opens_at(&self) -> Option<u64> {
        self.maturity.checked_add(self.grace_period)
    }
    // 누구나 미상환 채무를 만기 청산할 수 있는 시각: 유예 종료 + 대여자 우선 기간
    pub fn public_liquidation_opens_at(&self) -> Option<u64> {
        self.liquidation_opens_at()?
            .checked_add(self.lender_priority_period)
    }
}

// 7자리 현금과 13자리 지분의 가상 유동성. 대여 볼트와 담보 평가가 같은 값을 사용함
pub const VIRTUAL_SHARES: i128 = 1_000_000;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PositionHealth {
    pub status: LiquidationStatus,
    pub value_num: U256,
    pub value_den: U256,
    pub borrow_ltv: u32,
    pub below_borrow_limit: bool,
    // 담보 가치 × 한도(bps) ÷ P2. 10,000이 경계이며 표시용으로만 내림함
    pub borrow_health_bps: Option<U256>,
    pub liquidation_health_bps: Option<U256>,
}

// 개별 마켓의 P2 기준 평가. 무담보 상태의 비율은 정의되지 않음
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiquidationStatus {
    pub due: i128,
    pub collateral_value: i128,
    pub ltv_bps: Option<U256>,
    pub lltv_bps: u32,
    pub liquidatable: bool,
}
impl From<&MarketTerms> for MarketRequest {
    fn from(p: &MarketTerms) -> Self {
        Self {
            borrow_ltv: p.borrow_ltv,
            liquidation_ltv: p.liquidation_ltv,
            min_first_draw_bps: p.min_first_draw_bps,
            lender: p.lender.clone(),
            collateral: p.collateral.clone(),
            asset: p.asset.clone(),
            maturity: p.maturity,
            apr: p.apr,
            collateral_market: p.collateral_market.clone(),
            designated_borrower: p.designated_borrower.clone(),
            grace_period: p.grace_period,
        }
    }
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketConfig {
    // 생성 시점의 정책 증빙. 이후 Config 변경은 이 시장의 조건을 바꾸지 않는다.
    pub protocol_policy: ProtocolPolicy,
    pub min_debt: i128,
    pub params: MarketTerms,
    pub lending_vault: Address,
    pub router: Address,
    pub vault_factory: Address,
    pub market_factory: Address,
    pub registry: Address,
    // 재담보 깊이: 기초 자산은 0, 첫 시장·지분은 1
    pub depth: u32,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Position {
    // 현재 포지션의 누적 차입 원금 P1
    pub principal: i128,
    // 만기에 갚을 원금+약정 이자(P2). 추가 차입 시 누적하고 전액 상환 시 포지션을 삭제한다.
    pub due: i128,
    // 포지션 개시 시각: Unix 초
    pub opened: u64,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketRecord {
    pub lending_vault: Address,
    // 담보 토큰 주소: 기초 SAC 또는 등록된 LendingVault 지분
    pub collateral: Address,
    // 대출·상환에 사용하는 현금 SAC 주소
    pub cash: Address,
    // 재담보 깊이: 기초 자산은 0, 첫 시장·지분은 1
    pub depth: u32,
    // 시장 만기: Unix 초
    pub maturity: u64,
}
// 중앙 Registry가 보관하는 마켓 출처와 하위 연결.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegisteredMarket {
    pub info: MarketRecord,
    pub factory: Address,
    pub collateral_market: Option<Address>,
}
#[contractclient(name = "MarketRegistryClient")]
pub trait MarketRegistration {
    fn is_factory(e: Env, factory: Address) -> bool;
    fn register(e: Env, factory: Address, market: Address);
    fn market_info(e: Env, market: Address) -> Option<MarketRecord>;
    fn share_market(e: Env, share: Address) -> Option<Address>;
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
    // 제거된 부도 상태 오류 코드 109·111·118은 재사용하지 않는다.
    NotClaimant = 110,
    Priority = 112,
    NotLiquidatable = 113,
    Depth = 114,
    UnsupportedAsset = 115,
    Overflow = 116,
    InvalidRecipient = 117,
    NoCollateral = 119,
    AlreadyCreated = 120,
    MissingState = 121,
    // 청산 정책이 확정되지 않아 담보 처리를 지원하지 않음.
    LiquidationNotSupported = 122,
    /// 상환 가능한 만기에 도달하지 않았다.
    NotMatured = 123,
    /// 상환할 채무가 없다.
    NoDebt = 124,
    /// 압류 진행 중에는 상환할 수 없다.
    SeizureInProgress = 125,
    /// 기초 담보 NAV 조회 실패 또는 하한 미달로 신규 진입을 거부한다.
    NavUnavailable = 126,
    PriceUnavailable = 127,
    UpgradePending = 128,
    NoUpgrade = 129,
    UpgradeNotReady = 130,
    UpgradeMismatch = 131,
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
// 초 단위 시각 덧셈에서 오버플로를 방지한다.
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
// 남은 TTL이 이 원장 수 아래로 내려가면 연장한다.
pub const TTL_THRESHOLD: u32 = 100_000;
// 연장할 때 목표로 하는 TTL 원장 수.
pub const TTL_EXTEND: u32 = 500_000;
// 스토리지의 TTL(원장 보존 기간)을 연장해 사용 중인 상태의 만료를 늦춘다.
pub fn bump(e: &Env) {
    e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND)
}
// 외부 KYC의 온체인 승인 기록을 조회하는 인터페이스. SAC 검사는 Registry에서 수행한다.
#[contractclient(name = "PermissionAdapterClient")]
pub trait PermissionProvider {
    fn is_address_whitelisted(e: Env, participant: Address, asset: Address) -> bool;
    fn is_approved(e: Env, participant: Address, asset: Address) -> bool;
}
// 각 조회 함수는 자신의 저장소만 읽음. 호출 중인 Factory를 다시 호출하지 않음
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketLinks {
    pub router: Address,
    pub participants: Address,
    pub vault_factory: Address,
    pub market_registry: Address,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RouterLinks {
    pub market_factory: Address,
    pub participants: Address,
    pub vault_factory: Address,
}

#[contractclient(name = "RouterLinksClient")]
pub trait RouterConfiguration {
    fn router_links(e: Env) -> RouterLinks;
}

impl MarketLinks {
    pub fn matches_router_and_registry(&self, e: &Env, factory: &Address) -> bool {
        let router = RouterLinksClient::new(e, &self.router).router_links();
        router.market_factory == *factory
            && router.participants == self.participants
            && router.vault_factory == self.vault_factory
            && RegistryClient::new(e, &self.participants).market_factory() == *factory
    }
}

#[contractclient(name = "RegistryClient")]
pub trait Registry {
    fn market_factory(e: Env) -> Address;
    // 대여자는 현금 SAC, 차입자는 기초 담보 SAC와 별도 승인을 검사함
    fn can_lend(e: Env, lender: Address, cash: Address) -> Result<(), Error>;
    fn is_lender_eligible(e: Env, lender: Address, cash: Address) -> bool;
    fn is_vault_authorized(e: Env, vault: Address, collateral: Address) -> bool;
    fn can_borrow(e: Env, participant: Address, asset: Address) -> Result<(), Error>;
    // 이전 호출자의 진입 검사는 차입 정책을 유지함
    fn can_enter(e: Env, participant: Address, asset: Address) -> Result<(), Error>;
    // 해당 자산 또는 지분의 기초 SAC에서 보유 승인 상태를 조회한다.
    fn is_eligible(e: Env, who: Address, asset: Address) -> bool;
    // 신규 시장 생성·대출 개시 중지 상태를 조회한다.
    fn openings_paused(e: Env) -> bool;
    // 참여자가 해당 주소를 대리인으로 등록했는지 조회한다.
    fn is_delegate(e: Env, participant: Address, agent: Address) -> bool;
}

// 기초 SAC 담보에만 사용함. Registry 조회 실패나 잘못된 응답도 지급을 거절함
pub fn require_vault_authorized(e: &Env, registry: &Address, vault: &Address, asset: &Address) {
    require(
        e,
        matches!(
            RegistryClient::new(e, registry).try_is_vault_authorized(vault, asset),
            Ok(Ok(true))
        ),
        Error::Ineligible,
    );
}
#[contractclient(name = "FactoryClient")]
pub trait Factory {
    fn market_links(e: Env) -> MarketLinks;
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
    fn router(e: Env) -> Address;
    fn market_factory(e: Env) -> Address;
    // 이 팩토리가 만든 볼트의 소유자와 보관 자산을 조회한다.
    fn vault_identity(e: Env, vault: Address) -> Option<(Address, Address)>;
    // 소유자·자산 조합으로 이미 배포된 볼트를 조회한다. 없으면 None이다.
    fn vault_of(e: Env, owner: Address, asset: Address) -> Option<Address>;
    // 소유자·자산에서 유도한 salt로 배포 전 볼트 주소를 계산한다.
    fn compute_address(e: Env, owner: Address, asset: Address) -> Address;
}
#[contractclient(name = "CollateralClient")]
pub trait Collateral {
    fn collect_lower(e: Env, market: Address, recipient: Address, cash: i128, spent: i128);
    // 이 담보 볼트에 고정된 소유자 주소를 반환한다.
    fn owner(e: Env) -> Address;
    // 이 담보 볼트가 보관하는 토큰 컨트랙트 주소를 반환한다.
    fn asset(e: Env) -> Address;
    fn allocations(e: Env) -> Vec<VaultAllocation>;
    fn deposit(e: Env, amount: i128);
    fn withdraw(e: Env, amount: i128);
    // CV 지분 수량을 지정해 환매하며 Router 최종 검사 경로에서만 호출함
    fn redeem(e: Env, amount: i128);
    fn lock(e: Env, market: Address, amount: i128);
    fn unlock(e: Env, market: Address);
    fn seize(e: Env, market: Address, recipient: Address, amount: i128);
    fn allocation(e: Env, market: Address) -> i128;
    fn recorded_free(e: Env) -> i128;
    fn sync_balance(e: Env) -> (i128, i128);
}
#[contractclient(name = "LendingClient")]
pub trait Lending {
    fn settle_direct(
        e: Env,
        request: LiquidationRequest,
        quote: LiquidationQuote,
        prior_cash: i128,
    );
    fn position_due(e: Env, holder: Address) -> i128;
    fn preview_liquidation_payment(
        e: Env,
        payer: Address,
        amount: i128,
        max_shares: i128,
    ) -> (i128, i128);
    fn total_supply(e: Env) -> i128;
    fn total_assets(e: Env) -> i128;
    fn outstanding(e: Env) -> i128;
    fn terms(e: Env) -> LendingTerms;
    #[allow(non_snake_case)]
    fn totalBorrows(e: Env) -> i128;
    #[allow(non_snake_case)]
    fn accruedFees(e: Env) -> i128;
    fn nav_policy(e: Env) -> NavPolicy;
    fn market(e: Env) -> Address;
    fn lender(e: Env) -> Address;
    fn maturity(e: Env) -> u64;
    fn available_cash(e: Env) -> i128;
    fn balance(e: Env, account: Address) -> i128;
    // LendingVault가 현금으로 사용하는 기초 SAC 주소를 조회한다.
    fn query_asset(e: Env) -> Address;
    // 지분 수량을 현금과 잔여 청구권 장부값 기준의 자산 수량으로 내림 환산한다.
    fn convert_to_assets(e: Env, shares: i128) -> i128;
    // 자산 수량을 현재 장부 비율에 따라 지분 수량으로 내림 환산한다.
    fn convert_to_shares(e: Env, assets: i128) -> i128;
    // 지정 현금을 인출할 때 소각해야 할 지분 수량을 올림 계산한다.
    fn preview_withdraw(e: Env, assets: i128) -> i128;
    fn pay_out(e: Env, holder: Address, principal: i128, due: i128);
    fn settle(e: Env, holder: Address, payer: Address, paid: i128, remaining: i128);
    // 전송했으면 true, 수령자 전송 실패로 보류했으면 false를 반환한다.
    fn pay_fee(e: Env, recipient: Address, amount: i128) -> bool;
    fn deferred_fees(e: Env) -> i128;
    fn claim_deferred_fee(e: Env, recipient: Address) -> i128;
    fn deposit(e: Env, assets: i128, receiver: Address, from: Address, operator: Address) -> i128;
    fn withdraw(e: Env, assets: i128, receiver: Address, owner: Address, operator: Address)
        -> i128;
}
// 금액은 현금·담보·지분 각각의 최소 단위임
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiquidationRequest {
    pub holder: Address,
    pub liquidator: Address,
    pub recipient: Address,
    pub max_cash: i128,
    pub max_shares: i128,
    pub min_seized: i128,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Trigger {
    Margin,
    Maturity,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiquidationQuote {
    pub trigger: Trigger,
    pub due: i128,
    pub lower_cash: i128,
    pub lower_shares: i128,
    pub shares_burned: i128,
    pub share_payment: i128,
    pub cash: i128,
    pub seized: i128,
    pub fee: i128,
}

#[contractclient(name = "MarketClient")]
pub trait Market {
    fn settle_direct(e: Env, request: LiquidationRequest) -> LiquidationQuote;
    fn preview_liquidation(e: Env, request: LiquidationRequest) -> LiquidationQuote;
    fn borrower(e: Env) -> Option<Address>;
    // 배포 시 고정한 설정을 조회한다.
    fn config(e: Env) -> MarketConfig;
    // 보유자의 원금·만기 채무·개시 시각을 조회한다.
    fn position(e: Env, holder: Address) -> Option<Position>;
    // Ethereum과 동일하게 현재 시각이 만기 이상인지 조회한다.
    #[allow(non_snake_case)]
    fn isMatured(e: Env) -> bool;
    #[allow(non_snake_case)]
    fn navAboveFloor(e: Env) -> bool;
    fn repay(e: Env, account: Address, payer: Address) -> i128;
    #[allow(non_snake_case)]
    fn debtOf(e: Env, account: Address) -> i128;
    fn open_position(e: Env, holder: Address, collateral: i128, principal: i128);
    // 담보를 현금 가치로 환산하여 잔여 채무가 차입 LTV 이내인지 검사한다.
    fn check_position(e: Env, holder: Address) -> bool;
    // 채무가 없으면 가격 조회 없이 통과하는 계정 건전성 검사.
    fn check_account_status(e: Env, holder: Address) -> bool;
    // 실제 담보 잔고를 동기화한 뒤 부족 여부를 이벤트로 알린다.
    fn check_margin(e: Env, holder: Address);
    fn liquidation_status(e: Env, holder: Address) -> LiquidationStatus;
    fn position_health(e: Env, holder: Address) -> PositionHealth;
    // 대여자가 미상환 채무를 만기 청산할 수 있는 시각
    fn liquidation_opens_at(e: Env) -> u64;
    // 누구나 미상환 채무를 만기 청산할 수 있는 시각
    fn public_liquidation_opens_at(e: Env) -> u64;
    // 지분 직접 보유 또는 본인의 지분 볼트 보유를 통해 현재 청구권자인지 확인한다.
    fn is_claimant(e: Env, who: Address) -> bool;
}
#[contractclient(name = "AdapterClient")]
pub trait Adapter {
    // SAC 두 자산의 최소 단위 간 환율. 한 번 읽은 가격을 표시와 경계 판정에 함께 사용함
    fn base_ratio(e: Env, asset: Address, cash: Address) -> (i128, i128);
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
