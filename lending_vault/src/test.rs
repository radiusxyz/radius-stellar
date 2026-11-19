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
    pub fn accrued(e: Env, vault: Address, holder: Address, payer: Address, amount: i128) {
        payer.require_auth();
        let l: Address = e.storage().instance().get(&1u32).unwrap();
        l.require_auth();
        LendingVaultClient::new(&e, &vault).settle(&holder, &payer, &amount, &0);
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
struct F {
    e: Env,
    l: Address,
    b: Address,
    a: Address,
    v: Address,
    m: Address,
    r: Address,
    g: Address,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
            ..Default::default()
        });
        e.mock_all_auths();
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
                u64::MAX,
                NavPolicy {
                    adapter: g.clone(),
                    floor: 9_500_000,
                },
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
        }
    }
    fn c(&self) -> LendingVaultClient<'_> {
        LendingVaultClient::new(&self.e, &self.v)
    }
    // 고정 대여자가 현금 1,000을 공급하고 지분을 받는 공통 준비 동작이다.
    fn fund(&self) {
        assert_eq!(self.c().deposit(&1000, &self.l, &self.l, &self.l), 1000);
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
    assert_eq!(f.c().deposit(&100, &f.l, &f.l, &f.l), 100);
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
    assert_eq!(f.c().total_assets(), 1050);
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
    assert_eq!(burned, 477);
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
// [유형: 계약 단위 · Mock 의존성]
// 검증 대상: 발생 이자 상환 경로에서 대여자와 지급자 승인 요구를 확인한다.
// 사전 조건: 경과 이자 기준 상환을 처리하는 Market Mock과 활성 채권을 준비한다.
// 실행: 지급자·대여자 승인 조합을 바꾸어 할인 상환한다.
// 기대 결과: 필요한 양측 동의가 있을 때만 경과 금액 정산이 가능하다.
#[test]
fn accrued_repayment_requires_lender_and_payer() {
    let f = F::new();
    f.fund();
    f.open();
    f.e.mock_auths(&[]);
    assert!(MarketClient::new(&f.e, &f.m)
        .try_accrued(&f.v, &f.b, &f.b, &510)
        .is_err());
    let transfers = [MockAuthInvoke {
        contract: &f.a,
        fn_name: "transfer",
        args: (&f.b, &f.v, 510i128).into_val(&f.e),
        sub_invokes: &[],
    }];
    let settlements = [MockAuthInvoke {
        contract: &f.v,
        fn_name: "settle",
        args: (&f.b, &f.b, 510i128, 0i128).into_val(&f.e),
        sub_invokes: &transfers,
    }];
    let payer_tree = MockAuthInvoke {
        contract: &f.m,
        fn_name: "accrued",
        args: (&f.v, &f.b, &f.b, 510i128).into_val(&f.e),
        sub_invokes: &settlements,
    };
    let lender_tree = MockAuthInvoke {
        sub_invokes: &[],
        ..payer_tree.clone()
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &payer_tree,
    }]);
    assert!(MarketClient::new(&f.e, &f.m)
        .try_accrued(&f.v, &f.b, &f.b, &510)
        .is_err());
    f.e.mock_auths(&[MockAuth {
        address: &f.l,
        invoke: &lender_tree,
    }]);
    assert!(MarketClient::new(&f.e, &f.m)
        .try_accrued(&f.v, &f.b, &f.b, &510)
        .is_err());
    f.e.mock_auths(&[
        MockAuth {
            address: &f.l,
            invoke: &lender_tree,
        },
        MockAuth {
            address: &f.b,
            invoke: &payer_tree,
        },
    ]);
    MarketClient::new(&f.e, &f.m).accrued(&f.v, &f.b, &f.b, &510);
    let auth = f.e.auths();
    assert!(auth.iter().any(|(a, _)| a == &f.l));
    assert!(auth.iter().any(|(a, _)| a == &f.b));
    assert_eq!(f.c().total_assets(), 1010);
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
    assert!(f.c().try_transfer(&f.l, &to, &100).is_err());
    f.c().approve(&f.l, &f.b, &100, &1000);
    assert!(f.c().try_transfer_from(&f.b, &f.l, &f.b, &100).is_err());
    assert_eq!(f.c().allowance(&f.l, &f.b), 100);
    RegistryMockClient::new(&f.e, &f.g).allow(&f.b, &true);
    f.c().transfer_from(&f.b, &f.l, &f.b, &100);
    assert_eq!(f.c().balance(&f.b), 100);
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
    f.c().approve(&f.l, &f.b, &100, &1000);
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
    a.set_authorized(&f.v, &false);
    assert!(MarketClient::new(&f.e, &f.m)
        .try_repay(&f.v, &f.b, &f.b)
        .is_err());
    assert_eq!(f.c().outstanding(), 550);
    assert!(f.c().try_withdraw(&100, &f.l, &f.l, &f.l).is_err());
    assert_eq!(f.c().balance(&f.l), 1000);
}
// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: 예상 입출금의 반올림 방향과 보유자별 채권 분리를 검사한다.
// 사전 조건: 기존 채권이 있는 Vault에 두 번째 보유자와 추가 지분 발행을 준비한다.
// 실행: preview·mint·음수 예치·중복 포지션·새 포지션 개시를 실행한다.
// 기대 결과: 수취 금액·소각 지분의 반올림 방향이 맞고 보유자별 채권이 분리된다.
#[test]
fn previews_round_correctly_and_positions_are_separate() {
    let f = F::new();
    f.fund();
    f.open();
    assert!(f.c().preview_withdraw(&100) >= f.c().convert_to_shares(&100));
    assert!(f.c().preview_mint(&100) >= f.c().convert_to_assets(&100));
    assert_eq!(f.c().mint(&100, &f.l, &f.l, &f.l), 105);
    assert!(f.c().try_deposit(&-1, &f.l, &f.l, &f.l).is_err());
    assert!(RouterClient::new(&f.e, &f.r)
        .try_open(&f.m, &f.v, &f.b, &10, &11)
        .is_err());
    let other = Address::generate(&f.e);
    token::StellarAssetClient::new(&f.e, &f.a).set_authorized(&other, &true);
    RouterClient::new(&f.e, &f.r).open(&f.m, &f.v, &other, &10, &11);
    assert_eq!(f.c().position_due(&f.b), 550);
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
    assert_eq!(f.c().balance(&f.l), 1000);
}
// [유형: 계약 단위 · Mock 의존성 · 회계·반올림]
// 검증 대상: 기부 뒤 소액 예치 거부와 직접·위임 소각의 총공급량 감소를 확인한다.
// 사전 조건: 공급량 0인 Vault에 현금을 먼저 기부한 경우와 정상 지분 보유 경우를 준비한다.
// 실행: 지분 0이 되는 소액 예치를 거부하고 직접·위임 소각을 실행한다.
// 기대 결과: 빈 지분 발행으로 현금을 잃지 않으며 소각량만큼 총공급량이 감소한다.
#[test]
fn donation_rounding_and_supply_limits_do_not_break_deposits() {
    let f = F::new();
    token::Client::new(&f.e, &f.a).transfer(&f.l, &f.v, &1000);
    assert!(f.c().try_deposit(&1, &f.l, &f.l, &f.l).is_err());
    assert_eq!(f.c().total_supply(), 0);
    let f = F::new();
    f.fund();
    f.c().burn(&f.l, &10);
    assert_eq!(f.c().total_supply(), 990);
    f.c().approve(&f.l, &f.b, &10, &1000);
    f.c().burn_from(&f.b, &f.l, &10);
    assert_eq!(f.c().total_supply(), 980);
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
    let wasm = include_bytes!("../../artifacts/radius_lending_vault.wasm");
    let v = f.e.register(
        &wasm[..],
        (
            f.l.clone(),
            f.a.clone(),
            f.m.clone(),
            f.g.clone(),
            u64::MAX,
            NavPolicy {
                adapter: f.g.clone(),
                floor: 9_500_000,
            },
        ),
    );
    token::StellarAssetClient::new(&f.e, &f.a).set_authorized(&v, &true);
    f.e.mock_all_auths();
    let c = LendingVaultClient::new(&f.e, &v);
    c.deposit(&1000, &f.l, &f.l, &f.l);
    RouterClient::new(&f.e, &f.r).open(&f.m, &v, &f.b, &500, &550);
    assert_eq!(c.total_assets(), 1050);
    assert_eq!(c.max_withdraw(&f.l), 500);
    c.withdraw(&100, &f.l, &f.l, &f.l);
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
    assert_eq!(c.deposit(&10, &f.l, &f.l, &f.l), 10);
    assert_eq!(c.mint(&10, &f.l, &f.l, &f.l), 10);
    assert_eq!(c.balance(&f.l), 20);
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
    assert_eq!(c.balance(&f.l), 1000);
    c.withdraw(&100, &f.l, &f.l, &f.l);
    RegistryMockClient::new(&f.e, &f.g).set_nav(&9_500_000);
    c.deposit(&10, &f.l, &f.l, &f.l);
}
