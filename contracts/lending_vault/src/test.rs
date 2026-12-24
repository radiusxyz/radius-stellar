// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
extern crate std;
use super::*;
use soroban_sdk::{
    testutils::{Address as _, IssuerFlags, Ledger, MockAuth, MockAuthInvoke},
    IntoVal,
};
#[contract]
// 지분 수령 허용 여부와 담보 출처를 테스트에서 제어하는 대역이다.
struct RegistryMock;
#[contractimpl]
impl RegistryMock {
    pub fn get_price(e: Env) -> i128 {
        e.storage().instance().get(&"nav").unwrap_or(10_000_000)
    }
    pub fn set_nav(e: Env, price: i128) {
        e.storage().instance().set(&"nav", &price);
    }
    pub fn asset_config(e: Env, asset: Address) -> Option<radius_collateral_vault::AssetConfig> {
        e.storage().instance().get(&asset)
    }
    pub fn set_asset(e: Env, asset: Address, cfg: radius_collateral_vault::AssetConfig) {
        e.storage().instance().set(&asset, &cfg);
    }

    pub fn can_receive(e: Env, _asset: Address, recipient: Address) -> bool {
        e.storage().instance().get(&recipient).unwrap_or(false)
    }
    pub fn allow(e: Env, who: Address, allowed: bool) {
        e.storage().instance().set(&who, &allowed);
    }
}
// 이 Market은 권한 검사용 대역이다. 실제 Market의 만기·담보·자격·가격·부도 정책은
// 실제 구현을 연결하는 통합 테스트에서 별도로 검증한다.
#[contract]
// 지급·상환 요청을 볼트에 전달하는 권한 검사용 대역이다. 실제 RepoMarket의 만기·LTV 검사는 별도다.
struct Market;
#[contractimpl]
impl Market {
    pub fn __constructor(e: Env, router: Address, lender: Address) {
        e.storage().instance().set(&0u32, &router);
        e.storage().instance().set(&1u32, &lender);
    }
    pub fn open(e: Env, vault: Address, holder: Address, principal: i128, due: i128) {
        let r: Address = e.storage().instance().get(&0u32).unwrap();
        r.require_auth();
        holder.require_auth();
        LendingVaultClient::new(&e, &vault).pay_out(&holder, &principal, &due);
    }
    pub fn repay(e: Env, vault: Address, holder: Address, payer: Address) {
        payer.require_auth();
        let c = LendingVaultClient::new(&e, &vault);
        c.settle(&holder, &payer, &c.position_due(&holder), &0);
    }
    pub fn settle_amount(
        e: Env,
        vault: Address,
        holder: Address,
        payer: Address,
        paid: i128,
        remaining: i128,
    ) {
        payer.require_auth();
        LendingVaultClient::new(&e, &vault).settle(&holder, &payer, &paid, &remaining);
    }
    pub fn repay_with_fee(
        e: Env,
        vault: Address,
        holder: Address,
        payer: Address,
        recipient: Address,
        fee: i128,
    ) {
        payer.require_auth();
        let c = LendingVaultClient::new(&e, &vault);
        c.settle(&holder, &payer, &c.position_due(&holder), &0);
        if fee > 0 {
            c.pay_fee(&recipient, &fee);
        }
    }
    pub fn indirect(e: Env, proxy: Address, vault: Address, holder: Address) {
        ProxyClient::new(&e, &proxy).forward(&vault, &holder);
    }
}
#[contract]
// 차입자 승인 트리를 시작하고 고정 Market을 직접 호출하는 시험용 진입점이다.
struct Router;
#[contractimpl]
impl Router {
    pub fn open(
        e: Env,
        market: Address,
        vault: Address,
        holder: Address,
        principal: i128,
        due: i128,
    ) {
        holder.require_auth();
        MarketClient::new(&e, &market).open(&vault, &holder, &principal, &due);
    }
}
#[contract]
// Market을 우회한 간접 호출을 만들어 직접 호출자 권한이 자동 전파되지 않음을 확인한다.
struct Proxy;
#[contractimpl]
impl Proxy {
    pub fn forward(e: Env, vault: Address, holder: Address) {
        LendingVaultClient::new(&e, &vault).pay_out(&holder, &100, &110);
    }
}
// 실제 LendingVault와 현금 SAC에 Mock Router·Market·수령 정책을 연결한 단위 테스트 환경이다.
const START: u64 = 1000;
const DAY: u64 = 86400;
const SHARE: i128 = 1_000_000;
struct F {
    e: Env,
    l: Address,
    b: Address,
    a: Address,
    v: Address,
    m: Address,
    r: Address,
    g: Address,
    maturity: u64,
}
impl F {
    fn new() -> Self {
        Self::with_terms(LendingTerms {
            apr: 1000,
            year_basis_days: 360,
            fee_bps: 0,
        })
    }
    fn with_terms(terms: LendingTerms) -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
            ..Default::default()
        });
        e.mock_all_auths();
        e.ledger().set_timestamp(START);
        let maturity = START + terms.year_basis_days as u64 * DAY;
        let l = Address::generate(&e);
        let b = Address::generate(&e);
        let sac = e.register_stellar_asset_contract_v2(Address::generate(&e));
        sac.issuer().set_flag(IssuerFlags::RequiredFlag);
        sac.issuer().set_flag(IssuerFlags::RevocableFlag);
        let a = sac.address();
        let r = e.register(Router, ());
        let m = e.register(Market, (r.clone(), l.clone()));
        let g = e.register(RegistryMock, ());
        let v = e.register(
            LendingVault,
            (
                l.clone(),
                a.clone(),
                m.clone(),
                g.clone(),
                maturity,
                NavPolicy {
                    adapter: g.clone(),
                    floor: 9_500_000,
                },
                terms,
            ),
        );
        let t = token::StellarAssetClient::new(&e, &a);
        for who in [&l, &b, &v] {
            t.set_authorized(who, &true);
        }
        t.mint(&l, &2000);
        t.mint(&b, &100);
        RegistryMockClient::new(&e, &g).allow(&l, &true);
        Self {
            e,
            l,
            b,
            a,
            v,
            m,
            r,
            g,
            maturity,
        }
    }
    fn mature(&self) {
        self.e.ledger().set_timestamp(self.maturity);
    }
    fn c(&self) -> LendingVaultClient<'_> {
        LendingVaultClient::new(&self.e, &self.v)
    }
    // 고정 대여자가 현금 1,000을 공급하고 지분을 받는 공통 준비 동작이다.
    fn fund(&self) {
        assert_eq!(
            self.c().deposit(&1000, &self.l, &self.l, &self.l),
            1000 * SHARE
        );
    }
    // Mock 경로에서 원금 500을 지급하고 만기 채권 550을 기록한다. 남는 유휴 현금은 500이다.
    fn open(&self) {
        RouterClient::new(&self.e, &self.r).open(&self.m, &self.v, &self.b, &500, &550);
    }
}
// [유형: 계약 단위 · Mock 의존성]
// 검증 대상: 고정 대여자만 자금을 입금하고 정확한 입금 승인 트리가 필요한지 확인한다.
// 사전 조건: 고정 대여자와 현금 SAC가 있는 LendingVault를 준비한다.
// 실행: 다른 자금 출처나 불완전한 승인으로 예치한 뒤 정확한 승인 트리로 예치한다.
// 기대 결과: 허용된 대여자의 현금만 수취하고 그에 대응하는 지분을 발행한다.
#[test]
fn lender_only_and_exact_deposit_tree() {
    let f = F::new();
    RegistryMockClient::new(&f.e, &f.g).allow(&f.b, &true);
    assert!(f.c().try_deposit(&10, &f.b, &f.b, &f.b).is_err());
    f.e.mock_auths(&[]);
    assert!(f.c().try_deposit(&100, &f.l, &f.l, &f.l).is_err());
    let t = MockAuthInvoke {
        contract: &f.a,
        fn_name: "transfer",
        args: (&f.l, &f.v, 100i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let root = MockAuthInvoke {
        contract: &f.v,
        fn_name: "deposit",
        args: (100i128, &f.l, &f.l, &f.l).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.l,
        invoke: &root,
    }]);
    assert!(f.c().try_deposit(&100, &f.l, &f.l, &f.l).is_err());
    let children = [t];
    let full = MockAuthInvoke {
        sub_invokes: &children,
        ..root
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.l,
        invoke: &full,
    }]);
    assert_eq!(f.c().deposit(&100, &f.l, &f.l, &f.l), 100 * SHARE);
}
// [유형: 계약 단위 · Mock 의존성 · 권한]
// 검증 대상: 차입자의 개시 승인 트리와 시장의 직접 호출 권한으로 지급이 가능한지 확인한다.
// 사전 조건: 대여자 현금을 예치하고 Router·Market Mock을 연결한다.
// 실행: 차입자의 승인 트리로 Market을 거쳐 Vault 지급을 요청한다.
// 기대 결과: 차입자 동의와 고정 Market의 직접 호출 권한으로 원금 지급·채권 기록이 성공한다.
#[test]
fn borrower_only_open_tree_and_market_direct_authority() {
    let f = F::new();
    f.fund();
    f.e.mock_auths(&[]);
    assert!(f.c().try_pay_out(&f.b, &500, &550).is_err());
    assert!(MarketClient::new(&f.e, &f.m)
        .try_open(&f.v, &f.b, &500, &550)
        .is_err());
    let inner = MockAuthInvoke {
        contract: &f.m,
        fn_name: "open",
        args: (&f.v, &f.b, 500i128, 550i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let children = [inner];
    let root = MockAuthInvoke {
        contract: &f.r,
        fn_name: "open",
        args: (&f.m, &f.v, &f.b, 500i128, 550i128).into_val(&f.e),
        sub_invokes: &children,
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &root,
    }]);
    assert!(RouterClient::new(&f.e, &f.r)
        .try_open(&f.m, &f.v, &f.b, &501, &550)
        .is_err());
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &root,
    }]);
    f.open();
    assert_eq!(f.e.auths().len(), 1);
    assert_eq!(f.c().outstanding(), 550);
    assert_eq!(f.c().total_assets(), 1000);
}
// [유형: 계약 단위 · Mock 의존성 · 권한]
// 검증 대상: 중간 컨트랙트를 거친 시장 권한이 자동 전파되지 않는지 확인한다.
// 사전 조건: 고정 Market과 중간 호출용 계약을 준비한다.
// 실행: 고정 Market의 권한이 중간 계약을 거쳐 자동 전달된다고 가정하고 지급을 요청한다.
// 기대 결과: 직접 호출자가 아닌 Market 권한은 자동 충족되지 않아 지급이 실패한다.
#[test]
fn indirect_market_call_has_no_automatic_authority() {
    let f = F::new();
    f.fund();
    let proxy = f.e.register(Proxy, ());
    f.e.mock_auths(&[]);
    assert!(MarketClient::new(&f.e, &f.m)
        .try_indirect(&proxy, &f.v, &f.b)
        .is_err());
    assert_eq!(f.c().available_cash(), 1000);
}
// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: 대출 중에도 유휴 현금 한도에서 인출하고 대여자가 추가 예치할 수 있는지 확인한다.
// 사전 조건: 현금 1,000 중 500을 대출하고 채권 550을 기록한다.
// 실행: 유휴 현금 초과 출금을 거부한 뒤 500을 인출하고 현금 100을 추가 예치한다.
// 기대 결과: 대출 중에도 실제 현금 범위의 출금과 추가 예치가 가능하며 채권은 임의 소멸하지 않는다.
#[test]
fn active_debt_allows_idle_cash_exit_and_lender_deposit() {
    let f = F::new();
    f.fund();
    f.open();
    assert_eq!(f.c().max_withdraw(&f.l), 500);
    assert!(f.c().try_withdraw(&501, &f.l, &f.l, &f.l).is_err());
    let burned = f.c().withdraw(&500, &f.l, &f.l, &f.l);
    assert_eq!(burned, 500 * SHARE);
    assert_eq!(f.c().available_cash(), 0);
    assert_eq!(f.c().outstanding(), 550);
    assert!(f.c().try_redeem(&1, &f.l, &f.l, &f.l).is_err());
    assert!(f.c().deposit(&100, &f.l, &f.l, &f.l) > 0);
    assert_eq!(f.c().available_cash(), 100);
}
// [유형: 계약 단위 · Mock 의존성]
// 검증 대상: 일반 상환에는 지급자 승인이 필요하고 출금은 별도 수령 자격 게이트를 사용하지 않는지 확인한다.
// 사전 조건: 대출 후 대여자의 Registry 자격을 철회한다.
// 실행: 지급자 승인 트리만으로 상환한 뒤 대여자가 현금을 인출한다.
// 기대 결과: 일반 상환에 대여자 공동 서명이 필요하지 않고 현금 환매에는 별도 진입 자격 게이트가 없다.
#[test]
fn repayment_tree_has_payer_no_lender_and_exits_ignore_registry() {
    let f = F::new();
    f.fund();
    f.open();
    RegistryMockClient::new(&f.e, &f.g).allow(&f.l, &false);
    f.mature();
    f.e.mock_auths(&[]);
    let transfer = MockAuthInvoke {
        contract: &f.a,
        fn_name: "transfer",
        args: (&f.b, &f.v, 550i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let ts = [transfer];
    let settle = MockAuthInvoke {
        contract: &f.v,
        fn_name: "settle",
        args: (&f.b, &f.b, 550i128, 0i128).into_val(&f.e),
        sub_invokes: &ts,
    };
    let ss = [settle];
    let root = MockAuthInvoke {
        contract: &f.m,
        fn_name: "repay",
        args: (&f.v, &f.b, &f.b).into_val(&f.e),
        sub_invokes: &ss,
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &root,
    }]);
    MarketClient::new(&f.e, &f.m).repay(&f.v, &f.b, &f.b);
    assert_eq!(f.c().outstanding(), 0);
    let out = MockAuthInvoke {
        contract: &f.v,
        fn_name: "withdraw",
        args: (100i128, &f.l, &f.l, &f.l).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.l,
        invoke: &out,
    }]);
    f.c().withdraw(&100, &f.l, &f.l, &f.l);
}
// [정산 제한] 고정 Market을 통한 호출도 만기 전 상환·부분 상환·할인 상환은 허용하지 않는다.
#[test]
fn settlement_rejects_early_partial_or_discounted_payment() {
    let f = F::new();
    f.fund();
    f.open();
    let market = MarketClient::new(&f.e, &f.m);
    assert_eq!(
        market.try_settle_amount(&f.v, &f.b, &f.b, &550, &0),
        Err(Ok(Error::InvalidSettlement.into()))
    );
    f.mature();
    for (paid, remaining) in [(100, 450), (510, 0), (551, 0)] {
        assert_eq!(
            market.try_settle_amount(&f.v, &f.b, &f.b, &paid, &remaining),
            Err(Ok(Error::InvalidSettlement.into()))
        );
        assert_eq!(f.c().outstanding(), 550);
        assert_eq!(f.c().available_cash(), 500);
    }
    market.repay(&f.v, &f.b, &f.b);
    assert_eq!(f.c().total_assets(), 1050);
}
// [유형: 계약 단위 · Mock 의존성]
// 검증 대상: 직접·위임 지분 이전 모두 수령자 정책을 적용하는지 확인한다.
// 사전 조건: 지분 보유자와 수령자 정책을 준비한다.
// 실행: 직접 이전과 allowance 기반 대리 이전을 미승인·승인 수령자에게 각각 시도한다.
// 기대 결과: 어떤 이전 방식이든 지분 수령 정책을 우회할 수 없다.
#[test]
fn transfer_and_transfer_from_both_enforce_recipient_policy() {
    let f = F::new();
    f.fund();
    let to: MuxedAddress = f.b.clone().into();
    assert!(f.c().try_transfer(&f.l, &to, &(100 * SHARE)).is_err());
    f.c().approve(&f.l, &f.b, &(100 * SHARE), &1000);
    assert!(f
        .c()
        .try_transfer_from(&f.b, &f.l, &f.b, &(100 * SHARE))
        .is_err());
    assert_eq!(f.c().allowance(&f.l, &f.b), 100 * SHARE);
    RegistryMockClient::new(&f.e, &f.g).allow(&f.b, &true);
    f.c().transfer_from(&f.b, &f.l, &f.b, &(100 * SHARE));
    assert_eq!(f.c().balance(&f.b), 100 * SHARE);
    assert_eq!(f.c().allowance(&f.l, &f.b), 0);
    f.c().withdraw(&50, &f.b, &f.b, &f.b);
}
// [유형: 계약 단위 · Mock 의존성 · 권한]
// 검증 대상: 다른 소유자 지분의 위임 출금에 allowance와 실행자 승인이 필요한지 확인한다.
// 사전 조건: 소유자와 다른 실행자가 지분을 출금하려 한다.
// 실행: allowance 또는 실행자 서명을 누락한 뒤 둘 다 제공해 출금한다.
// 기대 결과: 위임 출금에는 지분 사용 한도와 실행자 승인이 모두 필요하다.
#[test]
fn delegated_exit_needs_allowance_and_signature() {
    let f = F::new();
    f.fund();
    assert!(f.c().try_withdraw(&100, &f.b, &f.l, &f.b).is_err());
    f.c().approve(&f.l, &f.b, &(100 * SHARE), &1000);
    f.e.mock_auths(&[]);
    assert!(f.c().try_withdraw(&100, &f.b, &f.l, &f.b).is_err());
    let root = MockAuthInvoke {
        contract: &f.v,
        fn_name: "withdraw",
        args: (100i128, &f.b, &f.l, &f.b).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &root,
    }]);
    f.c().withdraw(&100, &f.b, &f.l, &f.b);
    assert_eq!(f.c().allowance(&f.l, &f.b), 0);
}
// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: SAC 동결로 전송이 실패하면 채권과 지분 변경이 롤백되는지 확인한다.
// 사전 조건: 현금이 대출된 Vault의 SAC 보유 승인을 철회한다.
// 실행: 상환과 현금 인출을 시도한다.
// 기대 결과: SAC 전송 실패로 채권·현금·지분 상태가 잘못 갱신되지 않는다.
#[test]
fn sac_freeze_rolls_back_debt_and_shares() {
    let f = F::new();
    f.fund();
    let a = token::StellarAssetClient::new(&f.e, &f.a);
    a.set_authorized(&f.b, &false);
    assert!(RouterClient::new(&f.e, &f.r)
        .try_open(&f.m, &f.v, &f.b, &500, &550)
        .is_err());
    assert_eq!(f.c().outstanding(), 0);
    a.set_authorized(&f.b, &true);
    f.open();
    f.mature();
    a.set_authorized(&f.v, &false);
    assert!(MarketClient::new(&f.e, &f.m)
        .try_repay(&f.v, &f.b, &f.b)
        .is_err());
    assert_eq!(f.c().outstanding(), 550);
    assert!(f.c().try_withdraw(&100, &f.l, &f.l, &f.l).is_err());
    assert_eq!(f.c().balance(&f.l), 1000 * SHARE);
}
// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: 예상 입출금의 반올림 방향과 보유자별 채권 분리를 검사한다.
// 사전 조건: 기존 채권이 있는 Vault에 두 번째 보유자와 추가 지분 발행을 준비한다.
// 실행: preview·mint·음수 예치·추가 차입·새 포지션 개시를 실행한다.
// 기대 결과: 수취 금액·소각 지분의 반올림 방향이 맞고 보유자별 채권이 분리된다.
#[test]
fn previews_round_correctly_and_positions_are_separate() {
    let f = F::new();
    f.fund();
    f.open();
    assert!(f.c().preview_withdraw(&100) >= f.c().convert_to_shares(&100));
    assert!(f.c().preview_mint(&100) >= f.c().convert_to_assets(&100));
    assert_eq!(f.c().mint(&(100 * SHARE), &f.l, &f.l, &f.l), 100);
    assert!(f.c().try_deposit(&-1, &f.l, &f.l, &f.l).is_err());
    RouterClient::new(&f.e, &f.r).open(&f.m, &f.v, &f.b, &10, &11);
    let other = Address::generate(&f.e);
    token::StellarAssetClient::new(&f.e, &f.a).set_authorized(&other, &true);
    RouterClient::new(&f.e, &f.r).open(&f.m, &f.v, &other, &10, &11);
    assert_eq!(f.c().position_due(&f.b), 561);
    assert_eq!(f.c().position_due(&other), 11);
}

// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: 실제 LendingVault 지분이 CollateralVault에 예치·인출되는지 확인한다.
// 사전 조건: 실제 LendingVault 지분을 담보 자산으로 등록한다.
// 실행: 담보 볼트 수령 자격을 허용하기 전후로 예치하고 다시 인출한다.
// 기대 결과: 미승인 예치는 거부되며 승인 후 실제 지분이 예치·반환되어 원래 지분 잔고를 회복한다.
#[test]
fn actual_shares_enter_and_leave_collateral_vault() {
    let f = F::new();
    f.fund();
    let g = RegistryMockClient::new(&f.e, &f.g);
    g.set_asset(
        &f.v,
        &radius_collateral_vault::AssetConfig {
            kind: radius_collateral_vault::AssetKind::LendingShare,
            base_asset: f.a.clone(),
            depth: 1,
        },
    );
    let cv = f.e.register(
        radius_collateral_vault::CollateralVault,
        (f.l.clone(), f.v.clone(), f.r.clone(), f.g.clone()),
    );
    let c = radius_collateral_vault::CollateralVaultClient::new(&f.e, &cv);
    assert!(c.try_deposit(&100).is_err());
    g.allow(&cv, &true);
    c.deposit(&100);
    assert_eq!(c.total_assets(), 100);
    c.withdraw(&100);
    assert_eq!(f.c().balance(&f.l), 1000 * SHARE);
}
// [기부·소각] 직접 SAC 기부는 지분 가격·출금 현금에 포함하지 않고, 소각은 총지분만 줄인다.
#[test]
fn donation_does_not_change_price_cash_or_initial_share_issuance() {
    let f = F::new();
    token::Client::new(&f.e, &f.a).transfer(&f.l, &f.v, &1000);
    assert_eq!(f.c().total_assets(), 0);
    assert_eq!(f.c().available_cash(), 0);
    assert_eq!(f.c().deposit(&1, &f.l, &f.l, &f.l), SHARE);
    assert_eq!(f.c().convert_to_assets(&SHARE), 1);
    assert_eq!(f.c().max_withdraw(&f.l), 1);
    assert_eq!(f.c().redeem(&SHARE, &f.l, &f.l, &f.l), 1);
    assert_eq!(token::Client::new(&f.e, &f.a).balance(&f.v), 1000);
    assert_eq!(f.c().available_cash(), 0);
    let f = F::new();
    f.fund();
    f.c().burn(&f.l, &(10 * SHARE));
    assert_eq!(f.c().total_supply(), 990 * SHARE);
    f.c().approve(&f.l, &f.b, &(10 * SHARE), &1000);
    f.c().burn_from(&f.b, &f.l, &(10 * SHARE));
    assert_eq!(f.c().total_supply(), 980 * SHARE);
}

// [유형: 실제 WASM 표준 인터페이스]
// 검증 대상: 컴파일된 WASM에서 표준 볼트와 지분 토큰 인터페이스를 실행한다.
// 사전 조건: LendingVault를 실제 WASM으로 등록하고 현금을 공급한다.
// 실행: 예치·대출 지급·출금과 표준 지분 토큰 경로를 실행한다.
// 기대 결과: WASM에서도 현금+채권 회계 및 표준 Vault·토큰 인터페이스가 동작한다.
#[test]
fn compiled_wasm_supports_standard_vault_and_token_paths() {
    let f = F::new();
    f.e.mock_all_auths_allowing_non_root_auth();
    let wasm = include_bytes!("../../../artifacts/radius_lending_vault.wasm");
    let v = f.e.register(
        &wasm[..],
        (
            f.l.clone(),
            f.a.clone(),
            f.m.clone(),
            f.g.clone(),
            f.maturity,
            NavPolicy {
                adapter: f.g.clone(),
                floor: 9_500_000,
            },
            f.c().terms(),
        ),
    );
    token::StellarAssetClient::new(&f.e, &f.a).set_authorized(&v, &true);
    f.e.mock_all_auths();
    let c = LendingVaultClient::new(&f.e, &v);
    c.deposit(&1000, &f.l, &f.l, &f.l);
    RouterClient::new(&f.e, &f.r).open(&f.m, &v, &f.b, &500, &550);
    assert_eq!(c.total_assets(), 1000);
    assert_eq!(c.max_withdraw(&f.l), 500);
    c.withdraw(&100, &f.l, &f.l, &f.l);
    f.mature();
    MarketClient::new(&f.e, &f.m).repay(&v, &f.b, &f.b);
    assert_eq!(c.outstanding(), 0);
    assert_eq!(c.total_assets(), 950);
}

// [유형: 예치 계정 제한] 수령 자격이 있어도 대여자 이외 주소로 직접 발행할 수 없다.
#[test]
fn deposit_and_mint_require_lender_as_sender_and_receiver() {
    let f = F::new();
    RegistryMockClient::new(&f.e, &f.g).allow(&f.b, &true);
    let c = f.c();
    let cash = token::Client::new(&f.e, &f.a);
    let before = cash.balance(&f.l);
    for (from, receiver) in [(&f.l, &f.b), (&f.b, &f.l), (&f.b, &f.b)] {
        assert_eq!(
            c.try_deposit(&10, receiver, from, from),
            Err(Ok(Error::NotLenderAccount.into()))
        );
        assert_eq!(
            c.try_mint(&10, receiver, from, from),
            Err(Ok(Error::NotLenderAccount.into()))
        );
    }
    assert_eq!(c.max_deposit(&f.b), 0);
    assert_eq!(c.max_mint(&f.b), 0);
    assert_eq!(cash.balance(&f.l), before);
    assert_eq!(cash.balance(&f.v), 0);
    assert_eq!(c.total_supply(), 0);
    assert_eq!(c.deposit(&10, &f.l, &f.l, &f.l), 10 * SHARE);
    assert_eq!(c.mint(&(10 * SHARE), &f.l, &f.l, &f.l), 10);
    assert_eq!(c.balance(&f.l), 20 * SHARE);
}

// NAV 하한 미달은 입금·발행만 막고 지분 잔고와 기존 환매는 유지한다.
#[test]
fn nav_floor_blocks_new_deposits_but_preserves_exit() {
    let f = F::new();
    let c = f.c();
    f.fund();
    RegistryMockClient::new(&f.e, &f.g).set_nav(&9_499_999);
    assert_eq!(c.max_deposit(&f.l), 0);
    assert_eq!(c.max_mint(&f.l), 0);
    assert_eq!(
        c.try_deposit(&10, &f.l, &f.l, &f.l),
        Err(Ok(Error::NavUnavailable.into()))
    );
    assert_eq!(
        c.try_mint(&10, &f.l, &f.l, &f.l),
        Err(Ok(Error::NavUnavailable.into()))
    );
    assert_eq!(c.balance(&f.l), 1000 * SHARE);
    c.withdraw(&100, &f.l, &f.l, &f.l);
    RegistryMockClient::new(&f.e, &f.g).set_nav(&9_500_000);
    c.deposit(&10, &f.l, &f.l, &f.l);
}

// [현재 채권·수수료] 360/365 기준 모두 현재 이자만 평가하고 만기 이후 더 늘리지 않는다.
#[test]
fn current_accrual_and_fee_follow_weighted_draws_without_market_callbacks() {
    for basis in [360u32, 365] {
        let f = F::with_terms(LendingTerms {
            apr: 1000,
            year_basis_days: basis,
            fee_bps: 1000,
        });
        f.fund();
        f.open();
        let c = f.c();
        assert_eq!(c.decimals(), 13);
        assert_eq!(c.totalBorrows(), 500);
        assert_eq!(c.accruedFees(), 0);
        assert_eq!(c.total_assets(), 1000);
        f.e.ledger().set_timestamp(START + basis as u64 * DAY / 2);
        assert_eq!(c.totalBorrows(), 525);
        assert_eq!(c.accruedFees(), 2); // 25 × 10% = 2.5, 내림
        assert_eq!(c.total_assets(), 1023);
        assert_eq!(c.preview_redeem(&(100 * SHARE)), 102);
        assert_eq!(c.preview_mint(&(100 * SHARE)), 103);
        RouterClient::new(&f.e, &f.r).open(&f.m, &f.v, &f.b, &100, &105);
        assert_eq!(c.position_due(&f.b), 655); // 500의 1년 이자 50 + 100의 반년 이자 5
        assert_eq!(c.totalBorrows(), 625);
        assert_eq!(c.total_assets(), 1023);
        for timestamp in [f.maturity, f.maturity + 100 * DAY] {
            f.e.ledger().set_timestamp(timestamp);
            assert_eq!(c.totalBorrows(), 655);
            assert_eq!(c.accruedFees(), 5);
            assert_eq!(c.total_assets(), 1050);
        }
        let before = token::Client::new(&f.e, &f.a).balance(&f.l);
        MarketClient::new(&f.e, &f.m).repay_with_fee(&f.v, &f.b, &f.b, &f.l, &5);
        assert_eq!(c.totalBorrows(), 0);
        assert_eq!(c.accruedFees(), 0);
        assert_eq!(c.available_cash(), 1050);
        assert_eq!(c.total_assets(), 1050);
        assert_eq!(token::Client::new(&f.e, &f.a).balance(&f.l), before + 5);
    }
}

// [합계 반올림] 개별 P2의 올림 합계를 미리 평가하지 않고 전체 현재 이자를 한 번만 내림한다.
#[test]
fn aggregate_floor_and_individual_ceil_reconcile_after_full_settlement() {
    let f = F::with_terms(LendingTerms {
        apr: 1,
        year_basis_days: 360,
        fee_bps: 0,
    });
    f.fund();
    let other = Address::generate(&f.e);
    let token = token::StellarAssetClient::new(&f.e, &f.a);
    token.set_authorized(&other, &true);
    token.mint(&other, &1);
    let r = RouterClient::new(&f.e, &f.r);
    for holder in [&f.b, &other] {
        r.open(&f.m, &f.v, holder, &1, &2);
    }
    f.mature();
    assert_eq!(f.c().outstanding(), 4);
    assert_eq!(f.c().totalBorrows(), 2);
    assert_eq!(f.c().total_assets(), 1000);
    MarketClient::new(&f.e, &f.m).repay(&f.v, &f.b, &f.b);
    assert_eq!(f.c().totalBorrows(), 1);
    assert_eq!(f.c().total_assets(), 1001);
    MarketClient::new(&f.e, &f.m).repay(&f.v, &other, &other);
    assert_eq!(f.c().totalBorrows(), 0);
    assert_eq!(f.c().outstanding(), 0);
    assert_eq!(f.c().total_assets(), 1002);
}

// [OZ 가상 지분] 1 최소 지분의 환매가 0 자산이면 지분만 소각하며, 초기 환산은 자산 1:지분 10^6이다.
#[test]
fn virtual_offset_and_zero_asset_redemption_match_erc4626_rounding() {
    let f = F::new();
    f.fund();
    let c = f.c();
    assert_eq!(c.convert_to_shares(&1), SHARE);
    assert_eq!(c.convert_to_assets(&1), 0);
    assert_eq!(c.preview_mint(&1), 1);
    assert_eq!(c.preview_withdraw(&1), SHARE);
    let before = c.total_supply();
    assert_eq!(c.redeem(&1, &f.l, &f.l, &f.l), 0);
    assert_eq!(c.total_supply(), before - 1);
    assert_eq!(c.available_cash(), 1000);
    // 충분한 현금을 먼저 공급하고 지분 대부분을 소각하면 최소 자산 예치의 계산 지분이 0이 된다.
    token::StellarAssetClient::new(&f.e, &f.a).mint(&f.l, &2_000_000);
    c.deposit(&2_000_000, &f.l, &f.l, &f.l);
    c.burn(&f.l, &(c.balance(&f.l) - 1));
    let before = c.available_cash();
    assert_eq!(c.preview_deposit(&1), 0);
    assert_eq!(c.deposit(&1, &f.l, &f.l, &f.l), 0);
    assert_eq!(c.total_supply(), 1);
    assert_eq!(c.available_cash(), before + 1);
}

// [큰 금액] U256 환산과 i128 공급량 여유를 함께 검사하고 한도를 넘은 입금은 롤백한다.
#[test]
fn large_amounts_reserve_virtual_shares_and_keep_conversions_in_range() {
    let f = F::new();
    let c = f.c();
    let limit = c.max_deposit(&f.l);
    assert!(limit > i64::MAX as i128);
    token::StellarAssetClient::new(&f.e, &f.a).mint(&f.l, &limit);
    assert_eq!(c.deposit(&limit, &f.l, &f.l, &f.l), limit * SHARE);
    let mint_room = c.max_mint(&f.l);
    if mint_room > 0 {
        c.mint(&mint_room, &f.l, &f.l, &f.l);
    }
    assert_eq!(c.total_supply(), i128::MAX - VIRTUAL_SHARES);
    assert_eq!(c.max_deposit(&f.l), 0);
    assert_eq!(c.max_mint(&f.l), 0);
    let before = (c.available_cash(), c.total_supply());
    assert_eq!(
        c.try_deposit(&1, &f.l, &f.l, &f.l),
        Err(Ok(Error::Overflow.into()))
    );
    assert_eq!((c.available_cash(), c.total_supply()), before);
    let shares = c.max_redeem(&f.l);
    let expected = c.preview_redeem(&shares);
    assert_eq!(c.redeem(&shares, &f.l, &f.l, &f.l), expected);
}

// [회계 일치] 지정 Market도 잘못된 P2를 적을 수 없고 누락된 원금 장부를 0 채무로 취급하지 않는다.
#[test]
fn mismatched_p2_and_missing_accrual_fail_closed() {
    let f = F::new();
    f.fund();
    assert_eq!(
        RouterClient::new(&f.e, &f.r).try_open(&f.m, &f.v, &f.b, &500, &551),
        Err(Ok(Error::AccountingMismatch.into()))
    );
    assert_eq!(f.c().available_cash(), 1000);
    f.open();
    f.e.as_contract(&f.v, || f.e.storage().persistent().remove(&Key::Accrual));
    assert_eq!(
        f.c().try_total_assets(),
        Err(Ok(Error::MissingAccounting.into()))
    );
}

// [TTL] 현금·P2·전체/개별 원금 가중합 모두 Keeper 호출로 갱신하고 상환 시 개별 장부는 제거한다.
#[test]
fn keep_alive_retains_all_accounting_keys_and_settlement_removes_holder_keys() {
    use soroban_sdk::testutils::storage::Persistent;
    let f = F::new();
    f.fund();
    f.open();
    f.e.ledger()
        .set_sequence_number(f.e.ledger().sequence() + 450_001);
    // 대여자 지분과 차입자 채권은 서로 다른 주소에 귀속됨
    use stellar_tokens::fungible::{
        total_supply::storage::TotalSupplyStorageKey, FungibleStorageKey,
    };
    f.c().keep_alive(&f.l);
    f.e.as_contract(&f.v, || {
        let entries = f.e.storage().persistent();
        assert!(entries.get_ttl(&FungibleStorageKey::Balance(f.l.clone())) > 490_000);
        assert!(entries.get_ttl(&TotalSupplyStorageKey::TotalSupply) > 490_000);
        assert!(!entries.has(&FungibleStorageKey::Balance(f.b.clone())));
    });
    f.c().keep_alive(&f.b);
    f.e.as_contract(&f.v, || {
        for key in [
            Key::Cash,
            Key::Debt,
            Key::Accrual,
            Key::Position(f.b.clone()),
            Key::HolderAccrual(f.b.clone()),
        ] {
            assert!(f.e.storage().persistent().get_ttl(&key) > 490_000);
        }
    });
    f.mature();
    MarketClient::new(&f.e, &f.m).repay(&f.v, &f.b, &f.b);
    f.e.as_contract(&f.v, || {
        assert!(!f.e.storage().persistent().has(&Key::Position(f.b.clone())));
        assert!(!f
            .e
            .storage()
            .persistent()
            .has(&Key::HolderAccrual(f.b.clone())));
    });
    assert_eq!(f.c().totalBorrows(), 0);
}

// [환매 한도] 유휴 현금 기준 max_redeem의 직전·정확한 경계는 성공하고 초과는 전체 상태를 보존한다.
#[test]
fn redemption_cash_boundary_matches_preview_and_burns_exact_shares() {
    for delta in [-1i128, 0, 1] {
        let f = F::new();
        f.fund();
        f.open();
        f.e.ledger().set_timestamp(START + 180 * DAY);
        let c = f.c();
        let max = c.max_redeem(&f.l);
        let requested = max + delta;
        let expected = c.preview_redeem(&requested);
        let token = token::Client::new(&f.e, &f.a);
        let before = (
            c.available_cash(),
            c.total_supply(),
            c.balance(&f.l),
            token.balance(&f.l),
        );
        if delta > 0 {
            assert_eq!(
                c.try_redeem(&requested, &f.l, &f.l, &f.l),
                Err(Ok(Error::InsufficientCash.into()))
            );
            assert_eq!(
                (
                    c.available_cash(),
                    c.total_supply(),
                    c.balance(&f.l),
                    token.balance(&f.l)
                ),
                before
            );
        } else {
            assert_eq!(c.redeem(&requested, &f.l, &f.l, &f.l), expected);
            assert_eq!(c.available_cash(), before.0 - expected);
            assert_eq!(c.total_supply(), before.1 - requested);
            assert_eq!(c.balance(&f.l), before.2 - requested);
            assert_eq!(token.balance(&f.l), before.3 + expected);
        }
    }
}

// [예치 후 기부] 기존 지분의 환산·환매 한도는 직접 기부 전후 같고 전액 환매해도 기부만 남는다.
#[test]
fn donation_after_deposit_preserves_previews_and_full_redemption_leaves_donation() {
    let f = F::new();
    f.fund();
    let c = f.c();
    let shares = c.balance(&f.l);
    let before = (
        c.preview_redeem(&shares),
        c.preview_deposit(&1),
        c.max_redeem(&f.l),
        c.max_withdraw(&f.l),
    );
    let token = token::Client::new(&f.e, &f.a);
    token.transfer(&f.l, &f.v, &77);
    assert_eq!(
        (
            c.preview_redeem(&shares),
            c.preview_deposit(&1),
            c.max_redeem(&f.l),
            c.max_withdraw(&f.l)
        ),
        before
    );
    assert_eq!(c.redeem(&shares, &f.l, &f.l, &f.l), before.0);
    assert_eq!(c.total_supply(), 0);
    assert_eq!(c.total_assets(), 0);
    assert_eq!(c.available_cash(), 0);
    assert_eq!(token.balance(&f.v), 77);
}

// [최소 단위] 현금 0.0000001개는 지분 0.0000001개로 환산된다.
// 지분 최소 단위는 더 작으므로 현금 1 최소 단위의 직전·정확·직후 환매를 각각 검증한다.
#[test]
fn thirteen_decimal_shares_preserve_minimum_deposit_and_redemption_boundaries() {
    let f = F::new();
    let c = f.c();
    let token = token::Client::new(&f.e, &f.a);
    let before = token.balance(&f.l);
    assert_eq!(token.decimals(), 7);
    assert_eq!(c.decimals(), 13);
    assert_eq!(c.deposit(&1, &f.l, &f.l, &f.l), SHARE);
    assert_eq!(c.redeem(&SHARE, &f.l, &f.l, &f.l), 1);
    assert_eq!(token.balance(&f.l), before);
    assert_eq!(c.total_supply(), 0);
    assert_eq!(c.available_cash(), 0);

    for (requested, paid) in [(SHARE - 1, 0), (SHARE, 1), (SHARE + 1, 1)] {
        let f = F::new();
        f.fund();
        let c = f.c();
        let token = token::Client::new(&f.e, &f.a);
        let before = token.balance(&f.l);
        assert_eq!(c.preview_redeem(&requested), paid);
        assert_eq!(c.redeem(&requested, &f.l, &f.l, &f.l), paid);
        assert_eq!(c.balance(&f.l), 1000 * SHARE - requested);
        assert_eq!(token.balance(&f.l), before + paid);
        assert_eq!(c.available_cash(), 1000 - paid);
    }
}

// [이자 후 환산] 일반 사사오입이 아니라 예치·환매는 내림, 발행·출금은 올림이다.
// 만기 상환 후 전 지분을 환매하면 지분은 0이지만 가상 지분 몫의 현금 dust는 남을 수 있다.
#[test]
fn interest_rounding_directions_and_full_redemption_reconcile_dust() {
    let f = F::new();
    f.fund();
    f.open();
    let c = f.c();
    // 반년 이자 25가 발생한 상태: 유효 자산 1026, 유효 지분 1001 * SHARE.
    f.e.ledger().set_timestamp(START + 180 * DAY);
    assert_eq!(c.total_assets(), 1025);
    assert_eq!(c.preview_deposit(&1), (1001 * SHARE) / 1026);
    assert_eq!(c.preview_withdraw(&1), (1001 * SHARE + 1025) / 1026);
    assert_eq!(c.preview_redeem(&(100 * SHARE)), 102);
    assert_eq!(c.preview_mint(&(100 * SHARE)), 103);

    f.mature();
    MarketClient::new(&f.e, &f.m).repay(&f.v, &f.b, &f.b);
    assert_eq!(c.outstanding(), 0);
    assert_eq!(c.total_assets(), 1050);
    let token = token::Client::new(&f.e, &f.a);
    let before = token.balance(&f.l);
    let all = c.balance(&f.l);
    // floor(1000 * SHARE * 1051 / (1001 * SHARE)) = 1049。
    assert_eq!(c.preview_redeem(&all), 1049);
    assert_eq!(c.redeem(&all, &f.l, &f.l, &f.l), 1049);
    assert_eq!(c.balance(&f.l), 0);
    assert_eq!(c.total_supply(), 0);
    assert_eq!(token.balance(&f.l), before + 1049);
    assert_eq!(c.available_cash(), 1);
    assert_eq!(c.total_assets(), 1);
    assert_eq!(token.balance(&f.v), 1);
    assert_eq!(c.max_redeem(&f.l), 0);
}
