// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
extern crate std;
use super::*;
use soroban_sdk::{
    testutils::{Address as _, IssuerFlags, MockAuth, MockAuthInvoke},
    IntoVal,
};
#[contract]
struct RegistryMock;
#[contractimpl]
impl RegistryMock {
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
// Auth harness only: production Market must additionally enforce maturity,
// collateral, eligibility, pricing and default rules from the architecture.
#[contract]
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
struct Proxy;
#[contractimpl]
impl Proxy {
    pub fn forward(e: Env, vault: Address, holder: Address) {
        LendingVaultClient::new(&e, &vault).pay_out(&holder, &100, &110);
    }
}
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
        let v = e.register(LendingVault, (l.clone(), a.clone(), m.clone(), g.clone()));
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
    fn fund(&self) {
        assert_eq!(self.c().deposit(&1000, &self.l, &self.l, &self.l), 1000);
    }
    fn open(&self) {
        RouterClient::new(&self.e, &self.r).open(&self.m, &self.v, &self.b, &500, &550);
    }
}
// 검증: 고정 대여자만 자금을 입금하고 정확한 입금 승인 트리가 필요한지 확인한다.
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
// 검증: 차입자의 개시 승인 트리와 시장의 직접 호출 권한으로 지급이 가능한지 확인한다.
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
// 검증: 중간 컨트랙트를 거친 시장 권한이 자동 전파되지 않는지 확인한다.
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
// 검증: 대출 중에도 유휴 현금 한도에서 인출하고 대여자가 추가 예치할 수 있는지 확인한다.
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
// 검증: 일반 상환에는 지급자 승인이 필요하고 출금은 별도 수령 자격 게이트를 사용하지 않는지 확인한다.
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
// 검증: 발생 이자 상환 경로에서 대여자와 지급자 승인 요구를 확인한다.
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
// 검증: 직접·위임 지분 이전 모두 수령자 정책을 적용하는지 확인한다.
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
// 검증: 다른 소유자 지분의 위임 출금에 allowance와 실행자 승인이 필요한지 확인한다.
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
// 검증: SAC 동결로 전송이 실패하면 채권과 지분 변경이 롤백되는지 확인한다.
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
// 검증: 예상 입출금의 반올림 방향과 보유자별 채권 분리를 검사한다.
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

// 검증: 실제 LendingVault 지분이 CollateralVault에 예치·인출되는지 확인한다.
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
// 검증: 기부·반올림·공급 상한 근처에서도 입금 계산이 안전하게 동작하는지 검사한다.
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

// 검증: 컴파일된 WASM에서 표준 볼트와 지분 토큰 인터페이스를 실행한다.
#[test]
fn compiled_wasm_supports_standard_vault_and_token_paths() {
    let f = F::new();
    f.e.mock_all_auths_allowing_non_root_auth();
    let wasm = include_bytes!("../../artifacts/radius_lending_vault.wasm");
    let v = f.e.register(
        &wasm[..],
        (f.l.clone(), f.a.clone(), f.m.clone(), f.g.clone()),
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
