// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
extern crate std;
use radius_collateral_vault_factory::{CollateralVaultFactory, CollateralVaultFactoryClient};
use radius_fixed_price_adapter::{FixedAdapterConfig, FixedPriceAdapter};
use radius_market_factory::{MarketFactory, MarketFactoryClient};
use radius_maturity_controller::{MaturityController, MaturityControllerClient};
use radius_participant_registry::{ParticipantRegistry, ParticipantRegistryClient};
use radius_price_adapter::{
    AdapterConfig, FixedPrice, PriceAdapter, PriceAdapterClient, PriceMode,
};
use radius_repo_router::{RepoRouter, RepoRouterClient};
use radius_repo_types::{CollateralClient, LendingClient, MarketParams};
use soroban_sdk::{
    testutils::{Address as _, IssuerFlags, Ledger, MockAuth, MockAuthInvoke},
    token, Address, BytesN, Env, IntoVal, Vec,
};

const REGISTRY: &[u8] = include_bytes!("../../artifacts/radius_participant_registry.wasm");
const ROUTER: &[u8] = include_bytes!("../../artifacts/radius_repo_router.wasm");
const CONTROLLER: &[u8] = include_bytes!("../../artifacts/radius_maturity_controller.wasm");
const FIXED_ADAPTER: &[u8] = include_bytes!("../../artifacts/radius_fixed_price_adapter.wasm");
const ADAPTER: &[u8] = include_bytes!("../../artifacts/radius_price_adapter.wasm");
const VF: &[u8] = include_bytes!("../../artifacts/radius_collateral_vault_factory.wasm");
const PC: &[u8] = include_bytes!("../../artifacts/radius_protocol_config.wasm");
const MF: &[u8] = include_bytes!("../../artifacts/radius_market_factory.wasm");
const DAY: u64 = 86400;
const CV: &[u8] = include_bytes!("../../artifacts/radius_collateral_vault.wasm");
const LV: &[u8] = include_bytes!("../../artifacts/radius_lending_vault.wasm");
const MARKET: &[u8] = include_bytes!("../../artifacts/radius_repo_market.wasm");
// 프로토콜 통합 환경. a=기초 차입자, b=대여자, third=제3자이며 cv/lv/m은 담보 볼트·현금 볼트·마켓이다.
struct F {
    e: Env,
    admin: Address,
    a: Address,
    b: Address,
    third: Address,
    coll: Address,
    cash: Address,
    factory: Address,
    registry: Address,
    protocol_config: Address,
    router: Address,
    controller: Address,
    adapter: Address,
    vf: Address,
    m: Address,
    lv: Address,
    cv: Address,
}
impl F {
    // 공용 컨트랙트는 네이티브 구현, 팩토리 배포 대상은 WASM인 기본 환경을 만든다.
    fn new() -> Self {
        Self::setup(false, false)
    }
    // 공용 컨트랙트까지 실제 WASM으로 등록한 환경을 만든다.
    fn wasm() -> Self {
        Self::setup(true, false)
    }
    // 전체 WASM 환경에 로컬 오라클 대역을 연결한다.
    fn oracle() -> Self {
        Self::setup(true, true)
    }
    // SAC·참여자 승인·초기 잔액·공용 주소·팩토리·시장·담보 볼트를 구성한다.
    fn setup(vm: bool, use_oracle: bool) -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths_allowing_non_root_auth();
        e.ledger().with_mut(|l| {
            l.timestamp = 1000;
            l.sequence_number = 100;
        });
        let admin = Address::generate(&e);
        let a = Address::generate(&e);
        let b = Address::generate(&e);
        let third = Address::generate(&e);
        let cs = e.register_stellar_asset_contract_v2(Address::generate(&e));
        cs.issuer().set_flag(IssuerFlags::RequiredFlag);
        cs.issuer().set_flag(IssuerFlags::RevocableFlag);
        cs.issuer().set_flag(IssuerFlags::ClawbackEnabledFlag);
        let coll = cs.address();
        let us = e.register_stellar_asset_contract_v2(Address::generate(&e));
        us.issuer().set_flag(IssuerFlags::RequiredFlag);
        us.issuer().set_flag(IssuerFlags::RevocableFlag);
        let cash = us.address();
        let factory = Address::generate(&e);
        let registry = Address::generate(&e);
        let router = Address::generate(&e);
        let controller = Address::generate(&e);
        let adapter = Address::generate(&e);
        let vf = Address::generate(&e);
        if vm {
            e.register_at(&registry, REGISTRY, (admin.clone(), factory.clone()));
        } else {
            e.register_at(
                &registry,
                ParticipantRegistry,
                (admin.clone(), factory.clone()),
            );
        }
        if vm {
            e.register_at(
                &router,
                ROUTER,
                (factory.clone(), registry.clone(), vf.clone()),
            );
        } else {
            e.register_at(
                &router,
                RepoRouter,
                (factory.clone(), registry.clone(), vf.clone()),
            );
        }
        if vm {
            e.register_at(&controller, CONTROLLER, (factory.clone(), registry.clone()));
        } else {
            e.register_at(
                &controller,
                MaturityController,
                (factory.clone(), registry.clone()),
            );
        }
        if use_oracle {
            let pricing = oracle_config(&e, &factory, &coll, &cash);
            if vm {
                e.register_at(&adapter, ADAPTER, (pricing,));
            } else {
                e.register_at(&adapter, PriceAdapter, (pricing,));
            }
        } else {
            let pricing = FixedAdapterConfig {
                factory: factory.clone(),
                assets: soroban_sdk::vec![&e, coll.clone(), cash.clone()],
            };
            if vm {
                e.register_at(&adapter, FIXED_ADAPTER, (pricing,));
            } else {
                e.register_at(&adapter, FixedPriceAdapter, (pricing,));
            }
        }
        let ch: BytesN<32> = e.deployer().upload_contract_wasm(CV);
        let mh = e.deployer().upload_contract_wasm(MARKET);
        let lh = e.deployer().upload_contract_wasm(LV);
        if vm {
            e.register_at(&vf, VF, (ch, router.clone(), factory.clone()));
        } else {
            e.register_at(
                &vf,
                CollateralVaultFactory,
                (ch, router.clone(), factory.clone()),
            );
        }
        let pc = if vm {
            e.register(PC, (admin.clone(), 3u32))
        } else {
            e.register(
                radius_protocol_config::ProtocolConfig,
                (admin.clone(), 3u32),
            )
        };
        let policies = radius_protocol_config::ProtocolConfigClient::new(&e, &pc);
        policies.set_lending_asset(
            &cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: 360,
            },
        );
        policies.set_collateral(
            &coll,
            &radius_repo_types::CollateralProfile {
                collateral_vault_factory: vf.clone(),
                price_adapter: adapter.clone(),
                participants: registry.clone(),
            },
        );
        for d in 1..=3 {
            policies.set_borrow_ltv(&coll, &d, &9200);
        }
        let mut base = Vec::new(&e);
        base.push_back(coll.clone());
        base.push_back(cash.clone());
        if vm {
            e.register_at(
                &factory,
                MF,
                (
                    router.clone(),
                    registry.clone(),
                    vf.clone(),
                    controller.clone(),
                    pc.clone(),
                    mh,
                    lh,
                    base,
                ),
            );
        } else {
            e.register_at(
                &factory,
                MarketFactory,
                (
                    router.clone(),
                    registry.clone(),
                    vf.clone(),
                    controller.clone(),
                    pc.clone(),
                    mh,
                    lh,
                    base,
                ),
            );
        }
        let ca = token::StellarAssetClient::new(&e, &coll);
        let ua = token::StellarAssetClient::new(&e, &cash);
        for who in [&a, &b, &third] {
            ca.set_authorized(who, &true);
            ua.set_authorized(who, &true);
        }
        ca.mint(&a, &1_000_000);
        ua.mint(&b, &1_000_000);
        ua.mint(&a, &100_000);
        ua.mint(&third, &1_000_000);
        let p = MarketParams {
            lender: b.clone(),
            collateral: coll.clone(),
            cash: cash.clone(),
            adapter: adapter.clone(),
            maturity: 1000 + 30 * DAY,
            rate_bps: 1200,
            year_basis_days: 360,
            borrow_ltv: 9200,
            liquidation_ltv: 9500,
            max_discount: 200,
            notice: DAY,
            ladder: DAY,
            cure: DAY,
            priority: DAY,
            min_principal: 10,
        };
        let (m, lv) = MarketFactoryClient::new(&e, &factory)
            .create_market(&radius_repo_types::MarketRequest::from(&p));
        ua.set_authorized(&lv, &true);
        LendingClient::new(&e, &lv).deposit(&100_000, &b, &b, &b);
        let predicted = CollateralVaultFactoryClient::new(&e, &vf).compute_address(&a, &coll);
        ca.set_authorized(&predicted, &true);
        let cv = CollateralVaultFactoryClient::new(&e, &vf).deploy(&a, &coll);
        assert_eq!(cv, predicted);
        // 실제 최상위 호출의 SDK 자원 제한 검사는 유지한다. 환경 구성과
        // 모의 승인 준비에서 누적된 테스트 도구 예산만 초기화한다.
        e.mock_all_auths();
        e.cost_estimate().budget().reset_unlimited();
        Self {
            e,
            admin,
            a,
            b,
            third,
            coll,
            cash,
            factory,
            registry,
            protocol_config: pc,
            router,
            controller,
            adapter,
            vf,
            m,
            lv,
            cv,
        }
    }
    // 기본 시장의 클라이언트를 생성한다.
    fn market(&self) -> radius_repo_market::RepoMarketClient<'_> {
        radius_repo_market::RepoMarketClient::new(&self.e, &self.m)
    }
    // 기본 보유자가 담보 10,000, 원금 9,000의 포지션을 개시한다. 수량은 최소 단위다.
    fn open(&self) {
        self.e.cost_estimate().budget().reset_unlimited();
        RepoRouterClient::new(&self.e, &self.router).open(
            &self.a,
            &self.m,
            &10000,
            &10000,
            &9000,
            &(1000 + 30 * DAY),
        );
    }
    // 테스트 원장 시간을 만기로 이동하고 기본 청구권자가 부도를 선언한다.
    fn default(&self) {
        self.e.ledger().set_timestamp(1000 + 30 * DAY);
        MaturityControllerClient::new(&self.e, &self.controller)
            .declare_default(&self.m, &self.a, &self.b, &self.b);
    }
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 실제 팩토리로 만든 시장에서 개시·P2 상환·담보와 현금 인출을 확인한다. 만기 전 상환 사례다.
// 사전 조건: 실제 팩토리로 생성한 마켓·현금 볼트·담보 볼트를 준비한다.
// 실행: 담보 10,000으로 원금 9,000을 빌린 뒤 만기 전 P2를 상환하고 담보·유휴 현금을 인출한다.
// 기대 결과: P2=9,090 정산 후 채무·할당이 0이 되고 담보가 소유자에게 돌아온다.
#[test]
fn real_factories_open_repay_and_exit() {
    let f = F::new();
    f.open();
    assert_eq!(f.market().amount_due(&f.a), 9090);
    let c = CollateralClient::new(&f.e, &f.cv);
    assert_eq!(c.allocation(&f.m), 10000);
    f.market().repay(&f.a, &f.a);
    assert_eq!(c.allocation(&f.m), 0);
    c.withdraw(&10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
    assert_eq!(
        LendingClient::new(&f.e, &f.lv).withdraw(&1000, &f.b, &f.b, &f.b),
        1000
    );
    assert_eq!(f.market().amount_due(&f.a), 0);
}
// [유형: 실제 계약 혼합 통합 · 실패·롤백]
// 검증 대상: 최종 담보 검사 실패 시 담보·현금·포지션이 함께 롤백되는지 확인한다.
// 사전 조건: 담보와 대출 현금이 준비되어 있지만 최종 LTV를 통과하지 못하는 개시 조건을 만든다.
// 실행: 예치·잠금·현금 지급 이후 최종 검사에서 거부되도록 개시한다.
// 기대 결과: 같은 거래의 담보·현금·포지션 변경이 모두 취소된다.
#[test]
fn final_check_failure_reverts_collateral_cash_and_position() {
    let f = F::new();
    let r = RepoRouterClient::new(&f.e, &f.router);
    assert!(r
        .try_open(&f.a, &f.m, &1000, &1000, &9000, &(1000 + 30 * DAY))
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&f.a), 100_000);
    assert!(f.market().position(&f.a).is_none());
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 신규 개시 중지 중에도 기존 채무 상환과 자유 담보 인출이 가능한지 확인한다.
// 사전 조건: 기존 포지션을 개시한 뒤 Registry의 신규 개시를 중지한다.
// 실행: 새 개시를 시도하고 기존 포지션의 상환·자유 담보 인출을 실행한다.
// 기대 결과: 새 대출만 거부되고 기존 거래의 종료 경로는 유지된다.
#[test]
fn pause_blocks_opening_but_not_repayment_withdrawal() {
    let f = F::new();
    f.open();
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    f.market().repay(&f.a, &f.a);
    CollateralClient::new(&f.e, &f.cv).withdraw(&10000);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 차입자 서명 호출 트리를 검사하고 Router를 우회한 직접 개시를 거부한다.
// 사전 조건: 차입자의 승인 대역을 제한해 실제 호출 트리와 비교한다.
// 실행: 직접 Market 개시 및 불완전한 승인을 시도한 뒤 정확한 Router 승인 트리를 제공한다.
// 기대 결과: 고정 Router와 보유자 동의를 우회하지 못하며 올바른 호출 트리만 성공한다.
#[test]
fn exact_borrower_tree_and_router_bypass_rejection() {
    let f = F::new();
    f.e.mock_auths(&[]);
    assert!(f.market().try_open_position(&f.a, &10000, &9000).is_err());
    let token = MockAuthInvoke {
        contract: &f.coll,
        fn_name: "transfer",
        args: (&f.a, &f.cv, 10000i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let ts = [token];
    let calls = [
        MockAuthInvoke {
            contract: &f.cv,
            fn_name: "deposit",
            args: (10000i128,).into_val(&f.e),
            sub_invokes: &ts,
        },
        MockAuthInvoke {
            contract: &f.cv,
            fn_name: "lock",
            args: (&f.m, 10000i128).into_val(&f.e),
            sub_invokes: &[],
        },
        MockAuthInvoke {
            contract: &f.m,
            fn_name: "open_position",
            args: (&f.a, 10000i128, 9000i128).into_val(&f.e),
            sub_invokes: &[],
        },
    ];
    let root = MockAuthInvoke {
        contract: &f.router,
        fn_name: "open",
        args: (&f.a, &f.m, 10000i128, 10000i128, 9000i128, 1000 + 30 * DAY).into_val(&f.e),
        sub_invokes: &calls,
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &root,
    }]);
    f.open();
    assert_eq!(f.e.auths().len(), 1);
    assert_eq!(f.e.auths()[0].0, f.a);
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 서명한 만기와 시장 만기의 일치 및 현금 자산 동결의 적용을 확인한다.
// 사전 조건: 서명한 만기·마켓 만기와 현금 SAC 승인 상태를 바꿀 수 있는 환경을 준비한다.
// 실행: 만기 불일치와 현금 동결 상태에서 개시를 시도한다.
// 기대 결과: 잘못된 만기나 전송 불가 현금으로 포지션이 남지 않는다.
#[test]
fn signed_maturity_and_asset_freeze_are_enforced() {
    let f = F::new();
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1001 + 30 * DAY))
        .is_err());
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.a, &false);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 발생 이자 상환에 지급자뿐 아니라 대여자 동의가 필요한지 확인한다.
// 사전 조건: 만기 전 활성 채무와 경과 이자 할인 상환을 준비한다.
// 실행: 대여자 동의 없는 호출과 필요한 공동 승인을 갖춘 호출을 비교한다.
// 기대 결과: 할인 상환에는 지급자 외에 고정 대여자의 동의도 필요하다.
#[test]
fn accrued_repayment_requires_lender_consent() {
    let f = F::new();
    f.open();
    f.e.ledger().set_timestamp(1000 + DAY);
    assert_eq!(f.market().accrued(&f.a), 9003);
    f.e.mock_auths(&[]);
    assert!(f.market().try_repay_accrued(&f.a, &f.a).is_err());
    f.e.mock_all_auths();
    f.market().repay_accrued(&f.a, &f.a);
    let auth = f.e.auths();
    assert!(auth.iter().any(|(a, _)| a == &f.a));
    assert!(auth.iter().any(|(a, _)| a == &f.b));
    assert_eq!(f.market().amount_due(&f.a), 0);
}
// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 양측이 승인한 계산 시각 이후 원장이 진행해도 정확한 승인 트리와 금액이 유지된다.
// 사전 조건: 전체 WASM 환경에서 양측이 특정 as_of와 정산·토큰 전송 금액에 서명한다.
// 실행: 원장 시각을 진행한 뒤 동일한 승인 트리로 repay_accrued_at을 실행한다.
// 기대 결과: 실행 시각이 바뀌어도 합의한 계산 시각·정산 금액은 유지되고 필요한 양측 승인으로 상환된다.
#[test]
fn agreed_accrual_time_keeps_exact_authorization_valid_across_ledgers() {
    let f = F::wasm();
    f.open();
    let as_of = 1000 + DAY;
    f.e.ledger().set_timestamp(as_of + 60);
    assert_eq!(f.market().accrued(&f.a), 9004);
    let transfer = MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (&f.a, &f.lv, 9003i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let transfers = [transfer];
    let settle = MockAuthInvoke {
        contract: &f.lv,
        fn_name: "settle",
        args: (&f.a, &f.a, 9003i128, 0i128).into_val(&f.e),
        sub_invokes: &transfers,
    };
    let settlements = [settle];
    let payer = MockAuthInvoke {
        contract: &f.m,
        fn_name: "repay_accrued_at",
        args: (&f.a, &f.a, as_of).into_val(&f.e),
        sub_invokes: &settlements,
    };
    let lender = MockAuthInvoke {
        contract: &f.m,
        fn_name: "repay_accrued_at",
        args: (&f.a, &f.a, as_of).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &payer,
    }]);
    assert!(f.market().try_repay_accrued_at(&f.a, &f.a, &as_of).is_err());
    f.e.mock_auths(&[
        MockAuth {
            address: &f.a,
            invoke: &payer,
        },
        MockAuth {
            address: &f.b,
            invoke: &lender,
        },
    ]);
    f.market().repay_accrued_at(&f.a, &f.a, &as_of);
    let auth = f.e.auths();
    assert!(auth.iter().any(|(a, _)| a == &f.a));
    assert!(auth.iter().any(|(a, _)| a == &f.b));
    assert_eq!(f.market().amount_due(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&f.a), 99997);
}

// [유형: 전체 WASM 통합]
// 검증 대상: 합의한 계산 시각이 개시 전·미래이면 거부하고 만기·상환 완료 포지션에도 할인 상환을 허용하지 않는다.
// 사전 조건: 전체 WASM의 활성 포지션과 개시 시각·만기를 준비한다.
// 실행: 개시 전·미래 as_of를 지정하고 만기 도달·상환 완료 뒤에도 할인 상환을 시도한다.
// 기대 결과: 각 시각·상태 경계를 벗어난 요청을 거부한다.
#[test]
fn agreed_accrual_time_rejects_future_preopen_maturity_and_repaid_positions() {
    let f = F::wasm();
    f.open();
    f.e.ledger().set_timestamp(2000);
    assert!(f.market().try_repay_accrued_at(&f.a, &f.a, &999).is_err());
    assert!(f.market().try_repay_accrued_at(&f.a, &f.a, &2001).is_err());
    let maturity = f.market().config().params.maturity;
    f.e.ledger().set_timestamp(maturity);
    assert!(f.market().try_repay_accrued_at(&f.a, &f.a, &2000).is_err());
    f.market().repay(&f.a, &f.a);
    assert!(f.market().try_repay_accrued_at(&f.a, &f.a, &2000).is_err());
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 청구권자·대리인의 부도 권한과 통지 기간 종료 후 공개 호출 경계를 검사한다.
// 사전 조건: 청구권자·일반 참여자·대리인을 가진 미상환 포지션을 준비한다.
// 실행: 만기 전, 통지 기간 중, 위임 후, 통지 종료 시점의 부도 선언을 비교한다.
// 기대 결과: 만기 전 선언은 막고 통지 중에는 청구권자·대리인만, 종료 후에는 일반 선언자도 허용한다.
#[test]
fn claimant_and_delegated_default_and_public_notice_boundary() {
    let f = F::new();
    f.open();
    let d = MaturityControllerClient::new(&f.e, &f.controller);
    assert!(d.try_declare_default(&f.m, &f.a, &f.b, &f.b).is_err());
    f.e.ledger().set_timestamp(1000 + 30 * DAY);
    assert!(d
        .try_declare_default(&f.m, &f.a, &f.third, &f.third)
        .is_err());
    ParticipantRegistryClient::new(&f.e, &f.registry).set_delegate(&f.b, &f.third, &true);
    d.declare_default(&f.m, &f.a, &f.third, &f.b);
    assert!(f.market().position(&f.a).unwrap().default_at.is_some());
    let f = F::new();
    f.open();
    f.e.ledger().set_timestamp(1000 + 31 * DAY);
    MaturityControllerClient::new(&f.e, &f.controller)
        .declare_default(&f.m, &f.a, &f.third, &f.third);
}
// [유형: 전체 WASM 통합]
// 검증 대상: 만기와 공개 부도 선언의 통지 종료 직전·정확한 경계를 확인한다.
// 사전 조건: 전체 WASM 환경에서 만기와 통지 종료 시각을 읽는다.
// 실행: 각 경계 1초 전과 정확한 경계에서 부도 선언을 시도한다.
// 기대 결과: 경계 이전 거부와 경계 도달 후 허용을 구분한다.
#[test]
fn maturity_and_public_notice_exact_second_boundaries() {
    let f = F::wasm();
    f.open();
    let params = f.market().config().params;
    let d = MaturityControllerClient::new(&f.e, &f.controller);
    f.e.ledger().set_timestamp(params.maturity - 1);
    assert!(d.try_declare_default(&f.m, &f.a, &f.b, &f.b).is_err());
    f.e.ledger().set_timestamp(params.maturity);
    d.declare_default(&f.m, &f.a, &f.b, &f.b);
    assert_eq!(
        f.market().position(&f.a).unwrap().default_at,
        Some(params.maturity)
    );

    let f = F::wasm();
    f.open();
    let params = f.market().config().params;
    let d = MaturityControllerClient::new(&f.e, &f.controller);
    f.e.ledger()
        .set_timestamp(params.maturity + params.notice - 1);
    assert!(d
        .try_declare_default(&f.m, &f.a, &f.third, &f.third)
        .is_err());
    f.e.ledger().set_timestamp(params.maturity + params.notice);
    d.declare_default(&f.m, &f.a, &f.third, &f.third);
    assert!(f.market().position(&f.a).unwrap().default_at.is_some());
}

// [유형: 전체 WASM 통합]
// 검증 대상: 우선 청산 기간 종료 1초 전에는 제3자를 막고 정확한 종료 시점에는 허용한다.
// 사전 조건: 전체 WASM 포지션을 부도 처리하고 대여자 우선 기간을 준비한다.
// 실행: 우선 기간 종료 1초 전과 정확한 종료 시점에 제3자가 청산한다.
// 기대 결과: 조기 시도는 상태를 보존하며 실패하고 기간 종료 뒤에는 허용된다.
#[test]
fn third_party_liquidation_priority_exact_second_boundary() {
    let f = F::wasm();
    f.open();
    f.default();
    let params = f.market().config().params;
    let at = f.market().position(&f.a).unwrap().default_at.unwrap();
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.third);
    f.e.ledger().set_timestamp(at + params.priority - 1);
    assert!(f
        .market()
        .try_liquidate(&f.a, &f.third, &f.third, &9090, &f.third)
        .is_err());
    assert_eq!(cash.balance(&f.third), before);
    assert_eq!(f.market().amount_due(&f.a), 9090);
    f.e.ledger().set_timestamp(at + params.priority);
    f.market()
        .liquidate(&f.a, &f.third, &f.third, &9090, &f.third);
    assert_eq!(cash.balance(&f.third), before - 9090);
    assert_eq!(f.market().amount_due(&f.a), 0);
}

// [유형: 전체 WASM 통합]
// 검증 대상: 상환 완료 후 추가 조기 상환과 만기 부도 선언이 거부되고 현금이 보존된다.
// 사전 조건: 전체 WASM 포지션을 전액 상환한다.
// 실행: 추가 할인 상환을 시도하고 만기 도달 뒤 부도도 선언한다.
// 기대 결과: 이미 닫힌 채무에 추가 수납·부도·할당 변경이 생기지 않는다.
#[test]
fn repaid_position_rejects_accrued_repayment_and_maturity_default() {
    let f = F::wasm();
    f.open();
    f.market().repay(&f.a, &f.a);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    assert!(f.market().try_repay_accrued(&f.a, &f.a).is_err());
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert!(MaturityControllerClient::new(&f.e, &f.controller)
        .try_declare_default(&f.m, &f.a, &f.b, &f.b)
        .is_err());
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(f.market().amount_due(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [유형: 전체 WASM 통합 · 회계·반올림]
// 검증 대상: 전체 WASM 환경에서 만기 상환·담보 반환·전체 지분 환매와 가상 자산 반올림을 확인한다.
// 사전 조건: 전체 WASM 포지션을 만기까지 진행한다.
// 실행: P2를 상환하고 담보를 인출한 뒤 대여자의 전 지분을 환매한다.
// 기대 결과: 채무·할당이 해제되고 실제 지분 환산의 가상 자산 반올림 잔액까지 일치한다.
#[test]
fn matured_repayment_returns_collateral_and_redeems_all_lender_shares() {
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    f.market().repay(&f.a, &f.a);
    CollateralClient::new(&f.e, &f.cv).withdraw(&10000);
    let cash = token::Client::new(&f.e, &f.cash);
    let vault = LendingClient::new(&f.e, &f.lv);
    let assets = cash.balance(&f.lv);
    let shares = vault.balance(&f.b);
    let before = cash.balance(&f.b);
    assert_eq!(assets, 100090);
    let exit = radius_lending_vault::DebtVaultClient::new(&f.e, &f.lv);
    // 가상 자산 +1 환산으로 실제 현금과 전체 지분의 환매액 사이에 최소 단위 차이가 남는다.
    assert_eq!(exit.max_withdraw(&f.b), assets - 1);
    assert!(exit.try_withdraw(&assets, &f.b, &f.b, &f.b).is_err());
    assert_eq!(cash.balance(&f.b), before);
    assert_eq!(vault.balance(&f.b), shares);
    assert_eq!(exit.redeem(&shares, &f.b, &f.b, &f.b), assets - 1);
    assert_eq!(cash.balance(&f.b), before + assets - 1);
    assert_eq!(cash.balance(&f.lv), 1);
    assert_eq!(vault.balance(&f.b), 0);
    assert_eq!(f.market().amount_due(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 청구권자 우선 기간, 시간별 청산 기준, 제3자 할인과 수령 담보량을 확인한다.
// 사전 조건: 만기 부도 포지션과 제3자 청산인을 준비한다.
// 실행: 우선 기간 중 청산을 거부하고 사다리 시작·중간·끝과 이후 할인 청산을 확인한다.
// 기대 결과: 임계값은 9,200→4,600→0이며 제3자에게 설정한 할인에 맞는 담보를 지급한다.
#[test]
fn claimant_priority_and_third_party_discount() {
    let f = F::new();
    f.open();
    f.default();
    assert!(f
        .market()
        .try_liquidate(&f.a, &f.third, &f.third, &9090, &f.third)
        .is_err());
    assert_eq!(f.market().liquidation_threshold(&f.a), 9200);
    f.e.ledger().set_timestamp(1000 + 30 * DAY + DAY / 2);
    assert_eq!(f.market().liquidation_threshold(&f.a), 4600);
    f.e.ledger().set_timestamp(1000 + 31 * DAY);
    assert_eq!(f.market().liquidation_threshold(&f.a), 0);
    f.market()
        .liquidate(&f.a, &f.third, &f.third, &9090, &f.third);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.third), 9275);
    assert_eq!(f.market().amount_due(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}
// [유형: 실제 계약 혼합 통합 · 실패·롤백]
// 검증 대상: 수령 승인 철회 시 청산과 현금 지급이 롤백되고 복구 후 무할인 청산되는지 확인한다.
// 사전 조건: 청구권자의 담보 수령 승인을 철회한 부도 포지션을 준비한다.
// 실행: 무할인 청산을 시도한 뒤 승인을 복원해 재시도한다.
// 기대 결과: 수령 실패 시 현금·채무를 보존하고 복원 후에는 지급액과 같은 가치의 담보를 받는다.
#[test]
fn claimant_liquidates_without_discount_and_recipient_failure_is_atomic() {
    let f = F::new();
    f.open();
    f.default();
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &false);
    let before = token::Client::new(&f.e, &f.cash).balance(&f.b);
    assert!(f
        .market()
        .try_liquidate(&f.a, &f.b, &f.b, &9090, &f.b)
        .is_err());
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&f.b), before);
    assert_eq!(f.market().amount_due(&f.a), 9090);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &true);
    f.market().liquidate(&f.a, &f.b, &f.b, &9090, &f.b);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.b), 9090);
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 담보 회수 후 부족분 보충으로 정상화하고 다시 부족해진 경우 조기 부도까지 진행한다.
// 사전 조건: 활성 담보를 발행자가 회수해 증거금 부족을 만든다.
// 실행: 보충해 치유한 경우와 다시 부족해진 채 치유 기한이 지난 경우를 실행한다.
// 기대 결과: 정상 보충은 치유 표시를 지우며 미치유 상태에서만 조기 부도가 가능하다.
#[test]
fn clawback_cure_top_up_and_early_default() {
    let f = F::new();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
    f.market().check_margin(&f.a);
    assert_eq!(
        f.market().position(&f.a).unwrap().cure_until,
        Some(1000 + DAY)
    );
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    RepoRouterClient::new(&f.e, &f.router).top_up(&f.a, &f.m, &1000, &1000);
    assert!(f.market().position(&f.a).unwrap().cure_until.is_none());
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
    f.market().check_margin(&f.a);
    f.e.ledger().set_timestamp(1000 + DAY);
    MaturityControllerClient::new(&f.e, &f.controller).declare_default(&f.m, &f.a, &f.b, &f.b);
    assert_eq!(f.market().amount_due(&f.a), 9003);
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 직접 기부로 부족분을 해소하고 전액 회수 후 담보 소진 채권을 정산한다.
// 사전 조건: 활성 포지션에서 담보 회수·직접 토큰 전송 경로를 준비한다.
// 실행: 직접 전송한 담보로 부족을 해소한 뒤 전액 회수·부도·담보 소진 정산을 수행한다.
// 기대 결과: 치유된 포지션은 조기 부도되지 않고 실제 담보 0인 부도 포지션만 잔여 채권을 손실 정산한다.
#[test]
fn direct_donation_clears_cure_and_full_clawback_settles_loss() {
    let f = F::new();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
    f.market().check_margin(&f.a);
    token::Client::new(&f.e, &f.coll).transfer(&f.a, &f.cv, &1000);
    RepoRouterClient::new(&f.e, &f.router).top_up(&f.a, &f.m, &0, &1000);
    f.e.ledger().set_timestamp(1000 + DAY);
    assert!(MaturityControllerClient::new(&f.e, &f.controller)
        .try_declare_default(&f.m, &f.a, &f.b, &f.b)
        .is_err());
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &10000);
    f.market().check_margin(&f.a);
    f.e.ledger().set_timestamp(1000 + 2 * DAY);
    MaturityControllerClient::new(&f.e, &f.controller).declare_default(&f.m, &f.a, &f.b, &f.b);
    f.market().settle_exhausted(&f.a);
    assert_eq!(f.market().amount_due(&f.a), 0);
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 가격 환산과 여러 기간·금리의 ACT/360 단리 계산을 기준값과 비교한다.
// 사전 조건: 고정 어댑터와 네 기간·다섯 금리 조합을 준비한다.
// 실행: 담보·지분 가격과 독립 정수 계산의 ACT/360 상환액을 비교한다.
// 기대 결과: 가격 환산과 이자 올림 결과가 참조값에 일치한다.
#[test]
fn price_and_act360_reference_cases() {
    let f = F::new();
    let adapter = PriceAdapterClient::new(&f.e, &f.adapter);
    assert_eq!(adapter.quote(&f.coll, &f.cash, &12345), 12345);
    assert_eq!(adapter.quote(&f.lv, &f.cash, &100), 100);
    for days in [1u64, 7, 30, 365] {
        for rate in [0u32, 1, 100, 1200, 10000] {
            let principal = 123456789i128;
            let n = principal * rate as i128 * days as i128;
            let expected = principal + (n + 3_600_000 - 1) / 3_600_000;
            assert_eq!(
                radius_repo_types::accrued(&f.e, principal, rate, days * DAY, 360),
                expected
            );
        }
    }
}

impl F {
    // 새 시장·현금 볼트를 생성하고 테스트 발행자가 현금 볼트 수령을 승인한다.
    fn create(&self, p: &MarketParams) -> (Address, Address) {
        let pair = MarketFactoryClient::new(&self.e, &self.factory)
            .create_market(&radius_repo_types::MarketRequest::from(p));
        token::StellarAssetClient::new(&self.e, &self.cash).set_authorized(&pair.1, &true);
        pair
    }
    // 지분을 재담보할 보유자 전용 CollateralVault를 생성한다.
    fn share_vault(&self, owner: &Address, asset: &Address) -> Address {
        CollateralVaultFactoryClient::new(&self.e, &self.vf).deploy(owner, asset)
    }
}
// [유형: 전체 WASM · 대여자 자격 정책]
// 사전 조건: 대여자의 기초 담보 승인을 철회하되 현금 승인은 유지한다.
// 실행: 새 시장 생성·현금 공급·대출·상환·지분 환매를 실행한다.
// 기대 결과: 담보 승인 없이 대여할 수 있고 차입자·실제 담보 수령자의 담보 자격은 여전히 필요하다.
#[test]
fn lender_without_collateral_approval_can_create_fund_and_redeem() {
    let f = F::wasm();
    let collateral = token::StellarAssetClient::new(&f.e, &f.coll);
    collateral.set_authorized(&f.b, &false);
    let mut params = f.market().config().params;
    params.rate_bps = 0;
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    // 현금 자격도 없으면 시장 생성은 여전히 거부된다.
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    cash.set_authorized(&f.b, &false);
    assert!(factory
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
    cash.set_authorized(&f.b, &true);
    let (market, lv) = f.create(&params);
    assert!(factory.can_receive(&lv, &f.b));
    assert!(!factory.can_receive(&f.coll, &f.b));
    // 다른 비승인 수령자에게까지 지분 수령을 허용하지 않는다.
    collateral.set_authorized(&f.third, &false);
    assert!(!factory.can_receive(&lv, &f.third));
    let lender_vault = LendingClient::new(&f.e, &lv);
    lender_vault.deposit(&20000, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    collateral.set_authorized(&f.a, &false);
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &8000, &params.maturity)
        .is_err());
    collateral.set_authorized(&f.a, &true);
    router.open(&f.a, &market, &10000, &10000, &8000, &params.maturity);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    m.repay(&f.a, &f.a);
    let before = token::Client::new(&f.e, &f.cash).balance(&f.b);
    lender_vault.withdraw(&20000, &f.b, &f.b, &f.b);
    assert_eq!(
        token::Client::new(&f.e, &f.cash).balance(&f.b),
        before + 20000
    );
    assert!(!collateral.authorized(&f.b));
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 재담보 깊이 3과 상위 만기 제한을 확인하고 4단계 생성을 거부한다.
// 사전 조건: 기존 마켓의 지분을 담보로 상위 마켓을 만드는 조건을 준비한다.
// 실행: 상위 만기 제한과 연속 마켓의 깊이 한도를 검사한다.
// 기대 결과: 상위 만기는 하위보다 늦을 수 없고 4단계는 거부된다.
#[test]
fn three_depth_limit_and_maturity_order_are_enforced() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.lender = f.third.clone();
    p.maturity -= DAY;
    let (m2, lv2) = f.create(&p);
    assert_eq!(MarketFactoryClient::new(&f.e, &f.factory).depth_of(&m2), 2);
    let mut invalid = p.clone();
    invalid.maturity += 2 * DAY;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&invalid))
        .is_err());
    p.collateral = lv2;
    p.maturity -= DAY;
    let (m3, lv3) = f.create(&p);
    assert_eq!(MarketFactoryClient::new(&f.e, &f.factory).depth_of(&m3), 3);
    p.collateral = lv3;
    p.maturity -= DAY;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 중간 시장 청산으로 지분과 청구권자 자격이 이전되며 최하단 원담보가 보존되는지 확인한다.
// 사전 조건: 기초 마켓 LV1 지분으로 상위 M2를 개시한다.
// 실행: 중간 보유자의 부도·청산으로 위 대여자가 LV1 지분을 인수한다.
// 기대 결과: 기초 담보와 아래 채무는 그대로이고 새 지분 보유자는 아래 마켓의 부도 선언 권리를 가진다.
#[test]
fn step_in_transfers_actual_claim_and_default_right_without_moving_base_collateral() {
    let f = F::new();
    f.open();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.lender = f.third.clone();
    p.maturity -= DAY;
    p.rate_bps = 0;
    let (m2, lv2) = f.create(&p);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
    let cvb = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(&f.b, &m2, &10000, &10000, &8000, &p.maturity);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&cvb), 0);
    f.e.ledger().set_timestamp(p.maturity);
    MaturityControllerClient::new(&f.e, &f.controller)
        .declare_default(&m2, &f.b, &f.third, &f.third);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &m2);
    m.liquidate(&f.b, &f.third, &f.third, &8000, &f.third);
    assert!(f.market().is_claimant(&f.third));
    assert_eq!(f.market().amount_due(&f.a), 9090);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    f.e.ledger().set_timestamp(1000 + 30 * DAY);
    MaturityControllerClient::new(&f.e, &f.controller)
        .declare_default(&f.m, &f.a, &f.third, &f.third);
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 한 시장 부도·청산 후에도 같은 볼트의 다른 시장 배정분과 상환이 유지되는지 확인한다.
// 사전 조건: 동일 소유자·자산 볼트에 서로 다른 두 마켓의 할당을 만든다.
// 실행: 한 마켓을 부도·청산한 뒤 다른 마켓을 상환하고 자유 담보를 인출한다.
// 기대 결과: 한 거래의 부도가 다른 거래의 할당·채무 종료를 막지 않는다.
#[test]
fn another_market_allocation_and_repayment_survive_default() {
    let f = F::new();
    f.open();
    let mut p = f.market().config().params;
    p.lender = f.third.clone();
    p.maturity += DAY;
    let (m5, lv5) = f.create(&p);
    LendingClient::new(&f.e, &lv5).deposit(&20000, &f.third, &f.third, &f.third);
    RepoRouterClient::new(&f.e, &f.router).open(&f.a, &m5, &10000, &10000, &9000, &p.maturity);
    f.default();
    f.market().liquidate(&f.a, &f.b, &f.b, &9090, &f.b);
    let c = CollateralClient::new(&f.e, &f.cv);
    assert_eq!(c.allocation(&m5), 10000);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &m5);
    assert!(m.amount_due(&f.a) > 9000);
    m.repay(&f.a, &f.a);
    assert_eq!(c.allocation(&m5), 0);
    c.withdraw(&10910);
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 관리자·대리인 권한, SAC 승인 철회, 팩토리 출처에 따른 지분 수령 정책을 검사한다.
// 사전 조건: Registry 관리자·참여자·대리인과 정식 팩토리 지분 볼트를 준비한다.
// 실행: 무권한 설정, 위임 부여·철회, 기초 승인 철회와 지분 수령 정책을 검사한다.
// 기대 결과: 권한 없는 설정은 막고 일반 주소와 정식 지분 담보 볼트의 수령 정책을 구분한다.
#[test]
fn registry_authority_revocation_delegates_and_canonical_vault_policy() {
    let f = F::new();
    let r = ParticipantRegistryClient::new(&f.e, &f.registry);
    f.e.mock_auths(&[]);
    assert!(r.try_pause_openings(&true).is_err());
    assert!(r.try_set_delegate(&f.b, &f.third, &true).is_err());
    f.e.mock_all_auths();
    r.set_delegate(&f.b, &f.third, &true);
    assert!(r.is_delegate(&f.b, &f.third));
    r.set_delegate(&f.b, &f.third, &false);
    assert!(!r.is_delegate(&f.b, &f.third));
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.third, &false);
    assert!(!r.is_eligible(&f.third, &f.coll));
    let cv = f.share_vault(&f.third, &f.lv);
    let mf = MarketFactoryClient::new(&f.e, &f.factory);
    assert!(mf.can_receive(&f.lv, &cv));
    assert!(!mf.can_receive(&f.coll, &cv));
    assert!(!mf.can_receive(&f.lv, &f.router));
    let root = MockAuthInvoke {
        contract: &f.registry,
        fn_name: "pause_openings",
        args: (true,).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &root,
    }]);
    r.pause_openings(&true);
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 담보 동결 중 현금 상환과 배정 해제는 가능하지만 실제 담보 출금은 실패하는지 확인한다.
// 사전 조건: 포지션 개시 뒤 담보 볼트와 보유자의 WTGXX 승인을 철회한다.
// 실행: 현금으로 전액 상환하고 해제된 담보를 인출하려 한다.
// 기대 결과: 현금 상환·장부 해제는 성공하지만 실제 동결 담보 전송은 실패한다.
#[test]
fn frozen_collateral_still_allows_cash_repayment_and_release() {
    let f = F::new();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.cv, &false);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.a, &false);
    f.market().repay(&f.a, &f.a);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    assert!(CollateralClient::new(&f.e, &f.cv)
        .try_withdraw(&10000)
        .is_err());
}

// [유형: 대여자 지분 반환 회귀 · 전체 WASM]
// 사전 조건: 전체 WASM에서 LV 지분 재담보 후 보유자의 기초 WTGXX 승인을 철회하고 신규 개시도 중지한다.
// 실행: 기초 담보 자격 철회·pause 상태에서 상위 채무를 상환하고 자유 지분을 원래 대여자에게 반환한다.
// 기대 결과: 현금 자격을 유지한 고정 대여자는 기초 담보 자격 없이도 자기 LV 지분을 돌려받는다.
#[test]
fn review_revoked_holder_can_repay_and_receive_own_lender_shares() {
    let f = F::wasm();
    f.open();
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.lender = f.third.clone();
    params.maturity -= DAY;
    params.rate_bps = 0;
    let (market, lending_vault) = f.create(&params);
    LendingClient::new(&f.e, &lending_vault).deposit(&20000, &f.third, &f.third, &f.third);
    let share_vault = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &market,
        &10000,
        &10000,
        &8000,
        &params.maturity,
    );
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &false);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    m.repay(&f.b, &f.b);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &share_vault);
    assert_eq!(m.amount_due(&f.b), 0);
    assert_eq!(cv.allocation(&market), 0);
    assert_eq!(cv.unencumbered(), 10000);
    let shares = token::Client::new(&f.e, &f.lv);
    let owner_before = shares.balance(&f.b);
    cv.withdraw(&10000);
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(shares.balance(&share_vault), 0);
    assert_eq!(shares.balance(&f.b), owner_before + 10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
}

// [유형: 전체 WASM 통합]
// 검증 대상: 10종 실제 WASM으로 개시·상환·부도·청산을 실행하고 호출별 자원 측정값을 출력한다.
// 사전 조건: 공용 계약을 포함한 기본 10종을 모두 실제 WASM으로 등록한다.
// 실행: 정상 개시·상환과 별도 포지션의 만기 부도·청산을 실행하고 자원을 출력한다.
// 기대 결과: 실제 연동 동작을 검증하며 출력 비용은 로컬 측정이다. 공개 네트워크 검증으로 보지 않는다.
#[test]
fn all_ten_wasm_contracts_open_repay_and_default_liquidate() {
    let f = F::wasm();
    f.open();
    let open = f.e.cost_estimate().resources();
    f.market().repay(&f.a, &f.a);
    let repay = f.e.cost_estimate().resources();
    let f = F::wasm();
    f.open();
    f.default();
    let default = f.e.cost_estimate().resources();
    f.market().liquidate(&f.a, &f.b, &f.b, &9090, &f.b);
    let liquidation = f.e.cost_estimate().resources();
    assert_eq!(f.market().amount_due(&f.a), 0);
    std::println!("ALL_WASM_OPEN {:?}", open);
    std::println!("ALL_WASM_REPAY {:?}", repay);
    std::println!("ALL_WASM_DEFAULT {:?}", default);
    std::println!("ALL_WASM_LIQUIDATE {:?}", liquidation);
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 3단계 포지션을 실제로 열고 원담보 토큰이 최하단 볼트에만 남는지 확인한다.
// 사전 조건: 기초 SAC와 두 단계의 LV 지분 담보 볼트를 준비한다.
// 실행: 서로 이른 만기로 세 포지션을 실제 개시한다.
// 기대 결과: 위 단계에는 지분만 이동하고 원담보는 최하단 볼트에 유지된다.
#[test]
fn three_actual_open_positions_keep_original_tokens_at_the_bottom() {
    let f = F::new();
    f.open();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.lender = f.third.clone();
    p.maturity -= DAY;
    p.rate_bps = 0;
    let (m2, lv2) = f.create(&p);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
    let bcv = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(&f.b, &m2, &10000, &10000, &8000, &p.maturity);
    let d = Address::generate(&f.e);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&d, &true);
    let u = token::StellarAssetClient::new(&f.e, &f.cash);
    u.set_authorized(&d, &true);
    u.mint(&d, &100000);
    p.collateral = lv2.clone();
    p.lender = d.clone();
    p.maturity -= DAY;
    let (m3, lv3) = f.create(&p);
    LendingClient::new(&f.e, &lv3).deposit(&20000, &d, &d, &d);
    let ccv = f.share_vault(&f.third, &lv2);
    RepoRouterClient::new(&f.e, &f.router).open(&f.third, &m3, &10000, &10000, &7000, &p.maturity);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&bcv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&ccv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m2).amount_due(&f.b) > 0);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m3).amount_due(&f.third) > 0);
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 시장 생성·볼트 배포·지급·부도 처리 등 권한이 필요한 호출을 승인 없이 실행하면 거부되는지 검사한다.
// 사전 조건: 시장·볼트·지급·정산·부도 API를 호출할 환경에서 승인 대역을 제거한다.
// 실행: 권한이 필요한 진입점을 직접 호출한다.
// 기대 결과: 각 진입점이 필요한 주체의 승인 없이 상태를 바꾸지 못한다.
#[test]
fn all_new_privileged_entries_reject_missing_authority() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.maturity += 1;
    f.e.mock_auths(&[]);
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
    assert!(CollateralVaultFactoryClient::new(&f.e, &f.vf)
        .try_deploy(&f.b, &f.coll)
        .is_err());
    assert!(f.market().try_mark_default(&f.a, &f.b).is_err());
    assert!(LendingClient::new(&f.e, &f.lv)
        .try_pay_out(&f.a, &100, &101)
        .is_err());
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 만료된 시장과 등록되지 않은 담보 출처로 개시·생성할 수 없는지 검사한다.
// 사전 조건: 만료된 조건과 미등록 담보 출처를 준비한다.
// 실행: 새 마켓 생성과 포지션 개시를 시도한다.
// 기대 결과: 시간 또는 출처 검사를 우회할 수 없다.
#[test]
fn expired_markets_and_unregistered_sources_cannot_open_or_create() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.collateral = f.router.clone();
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
    f.e.ledger().set_timestamp(1000 + 30 * DAY);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 부도·청산이 Radius 관리자 서명 없이 진행되며 신규 개시 중지에 막히지 않는지 확인한다.
// 사전 조건: 포지션을 개시한 뒤 신규 개시를 중지한다.
// 실행: 참여자가 부도를 선언하고 청산을 진행한다.
// 기대 결과: Radius 관리자 서명이나 신규 개시 허용 없이도 만기·청산 규칙에 따라 종료할 수 있다.
#[test]
fn default_and_liquidation_never_require_radius_signature_or_obey_openings_pause() {
    let f = F::new();
    f.open();
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    f.default();
    f.market().liquidate(&f.a, &f.b, &f.b, &9090, &f.b);
    let auth = f.e.auths();
    assert!(!auth.iter().any(|(a, _)| a == &f.admin));
    assert_eq!(f.market().amount_due(&f.a), 0);
}
// [유형: 속성·상태 전이 · 회계·반올림]
// 검증 대상: 여러 수치 조합에서 계산의 반올림과 단조성 속성이 유지되는지 확인한다.
// 사전 조건: 다양한 원금·금리·시간과 분수 입력을 반복 생성한다.
// 실행: 발생 이자와 내림 환산의 참조 관계·시간 단조성을 비교한다.
// 기대 결과: 이자가 시간 경과로 감소하지 않고 내림 결과가 입력 범위를 벗어나지 않는다.
#[test]
fn arithmetic_property_sequences_preserve_rounding_and_monotonicity() {
    let f = F::new();
    for seed in 1..=1000u64 {
        let mut rng = seed;
        let mut previous = 0;
        for step in 1..=12 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let principal = (rng % 1_000_000 + 1) as i128;
            let rate = (rng % 10001) as u32;
            let seconds = (rng % (365 * DAY)) + 1;
            let due = radius_repo_types::accrued(&f.e, principal, rate, seconds, 360);
            assert!(due >= principal);
            let later = radius_repo_types::accrued(&f.e, principal, rate, seconds + 1, 360);
            assert!(later >= due);
            let fraction = radius_repo_types::mul_div(&f.e, principal, step, 12, false);
            assert!(fraction >= 0 && fraction <= principal);
            previous += fraction;
        }
        assert!(previous >= 0);
    }
}

// [유형: 실제 계약 혼합 통합 · 회계·반올림]
// 검증 대상: 큰 기부로 지분 가격이 오른 경우에도 압류 지분 수량을 과다 올림하지 않는지 검사한다.
// 사전 조건: 현금 볼트에 큰 금액을 직접 기부해 지분 1개의 가치를 높인다.
// 실행: 작은 현금 가치들을 압류 지분 수량으로 역환산한다.
// 기대 결과: 0주가 필요한 경우를 포함해 지급 가치보다 큰 지분을 올림 지급하지 않는다.
#[test]
fn share_seizure_conversion_rounds_down_even_after_large_donation() {
    let f = F::new();
    token::Client::new(&f.e, &f.cash).transfer(&f.b, &f.lv, &900000);
    let adapter = PriceAdapterClient::new(&f.e, &f.adapter);
    assert!(adapter.quote(&f.lv, &f.cash, &1) > 1);
    assert_eq!(adapter.amount_for_value(&f.lv, &f.cash, &1), 0);
    for n in [1, 10, 100, 12345] {
        let shares = adapter.amount_for_value(&f.lv, &f.cash, &n);
        assert!(adapter.quote(&f.lv, &f.cash, &shares) <= n);
    }
}

// [유형: 전체 WASM 통합]
// 사전 조건: 전체 WASM 환경에서 전용 FixedPriceAdapter와 지정 SAC 목록을 준비한다.
// 실행: 0·일반값·최대값 평가, 미등록 자산·음수 거부, 장기 시간 경과 뒤 평가를 수행한다.
// 기대 결과: 1:1 평가가 유지되고 외부 피드 갱신 없이 동작하며 목록·수량 검사를 통과해야 한다.
#[test]
fn fixed_adapter_wasm_is_immutable_one_to_one_and_rejects_unknown_assets() {
    use radius_fixed_price_adapter::FixedPriceAdapterClient;
    let f = F::wasm();
    let adapter = FixedPriceAdapterClient::new(&f.e, &f.adapter);
    assert_eq!(adapter.config().factory, f.factory);
    for amount in [0, 1, 12345, i128::MAX] {
        assert_eq!(adapter.quote(&f.coll, &f.cash, &amount), amount);
        assert_eq!(adapter.amount_for_value(&f.coll, &f.cash, &amount), amount);
    }
    let unknown =
        f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
            .address();
    assert!(adapter.try_quote(&unknown, &f.cash, &1).is_err());
    assert!(adapter.try_quote(&f.coll, &unknown, &1).is_err());
    assert!(adapter.try_quote(&f.coll, &f.cash, &-1).is_err());
    assert!(adapter.try_amount_for_value(&f.lv, &f.cash, &-1).is_err());
    f.e.ledger().set_timestamp(1000 + 365 * DAY);
    assert_eq!(adapter.quote(&f.coll, &f.cash, &12345), 12345);
}

// [유형: 전체 WASM 통합]
// 검증 대상: 지분은 직하위 볼트의 자산 환산값으로만 평가하고 지급 지분 수량을 과다 올림하지 않는다.
// 사전 조건: 전체 WASM의 실제 LV 지분과 현금 기부로 바뀐 지분 가치를 준비한다.
// 실행: 어댑터 평가를 직하위 convert_to_assets와 비교하고 역환산한다.
// 기대 결과: 지분 가치는 직하위 볼트 환산값이며 지급하는 지분을 과다 올림하지 않는다.
#[test]
fn fixed_adapter_values_only_the_immediate_lending_vault() {
    use radius_fixed_price_adapter::FixedPriceAdapterClient;
    let f = F::wasm();
    f.open();
    let adapter = FixedPriceAdapterClient::new(&f.e, &f.adapter);
    let vault = LendingClient::new(&f.e, &f.lv);
    for shares in [0, 1, 123, 999] {
        assert_eq!(
            adapter.quote(&f.lv, &f.cash, &shares),
            vault.convert_to_assets(&shares)
        );
    }
    token::Client::new(&f.e, &f.cash).transfer(&f.b, &f.lv, &12345);
    for value in [0, 1, 17, 999] {
        let shares = adapter.amount_for_value(&f.lv, &f.cash, &value);
        assert!(adapter.quote(&f.lv, &f.cash, &shares) <= value);
    }
}

// [유형: 네이티브 생성자 단위]
// 검증 대상: 같은 SAC 주소를 중복 지정한 고정 어댑터 배포를 거부한다.
// 사전 조건: 전용 FixedPriceAdapter의 자산 목록에 같은 SAC를 두 번 넣는다.
// 실행: 생성자를 실행한다.
// 기대 결과: 중복 설정은 배포 시 실패한다. should_panic이므로 거부되어야 통과한다.
#[test]
#[should_panic]
fn fixed_adapter_rejects_duplicate_assets() {
    let e = Env::default();
    let asset = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: Address::generate(&e),
            assets: soroban_sdk::vec![&e, asset.clone(), asset],
        },),
    );
}

// [유형: 네이티브 생성자 단위]
// 검증 대상: 평가 대상 SAC 목록이 빈 고정 어댑터 배포를 거부한다.
// 사전 조건: 전용 FixedPriceAdapter의 자산 목록을 비운다.
// 실행: 생성자를 실행한다.
// 기대 결과: 지원 자산 없는 정책은 배포 시 거부된다.
#[test]
#[should_panic]
fn fixed_adapter_rejects_empty_policy() {
    let e = Env::default();
    e.register(
        FixedPriceAdapter,
        (FixedAdapterConfig {
            factory: Address::generate(&e),
            assets: Vec::new(&e),
        },),
    );
}

// 값을 변경할 수 있는 SEP-40 대역은 테스트 전용이며 운영 오라클이 아니다.
#[soroban_sdk::contract]
// 가격·시각·메타데이터를 임의 변경하는 시험용 SEP-40 피드다. 실제 외부 가격 지원을 뜻하지 않는다.
struct MockFeed;
#[soroban_sdk::contractimpl]
impl MockFeed {
    pub fn base(e: Env) -> radius_price_adapter::OracleAsset {
        e.storage()
            .instance()
            .get(&0u32)
            .unwrap_or(radius_price_adapter::OracleAsset::Other(
                soroban_sdk::Symbol::new(&e, "USD"),
            ))
    }
    pub fn decimals(e: Env) -> u32 {
        e.storage().instance().get(&1u32).unwrap_or(8)
    }
    pub fn lastprice(
        e: Env,
        asset: radius_price_adapter::OracleAsset,
    ) -> Option<radius_price_adapter::PriceData> {
        e.storage().persistent().get(&asset)
    }
    pub fn set(
        e: Env,
        asset: radius_price_adapter::OracleAsset,
        data: Option<radius_price_adapter::PriceData>,
    ) {
        if let Some(p) = data {
            e.storage().persistent().set(&asset, &p);
        } else {
            e.storage().persistent().remove(&asset);
        }
    }
    pub fn metadata(e: Env, base: radius_price_adapter::OracleAsset, decimals: u32) {
        e.storage().instance().set(&0u32, &base);
        e.storage().instance().set(&1u32, &decimals);
    }
}
fn oracle_config(e: &Env, factory: &Address, coll: &Address, cash: &Address) -> AdapterConfig {
    use radius_price_adapter::{FeedBinding, OracleAsset, OracleConfig, PriceData};
    let feed = e.register(MockFeed, ());
    let client = MockFeedClient::new(e, &feed);
    let mut bindings = Vec::new(e);
    for (asset, price) in [(coll, 200_000_000i128), (cash, 100_000_000i128)] {
        let id = OracleAsset::Stellar(asset.clone());
        client.set(
            &id,
            &Some(PriceData {
                price,
                timestamp: e.ledger().timestamp(),
            }),
        );
        bindings.push_back(FeedBinding {
            asset: asset.clone(),
            feed_asset: id,
        });
    }
    AdapterConfig {
        factory: factory.clone(),
        mode: PriceMode::Oracle(OracleConfig {
            backend: radius_price_adapter::providers::OracleBackend::Sep40,
            network_id: e.ledger().network_id(),
            feed,
            base: OracleAsset::Other(soroban_sdk::Symbol::new(e, "USD")),
            decimals: 8,
            max_age: 300,
            bindings,
        }),
    }
}
fn feed_of(f: &F) -> Address {
    match PriceAdapterClient::new(&f.e, &f.adapter).config().mode {
        PriceMode::Oracle(o) => o.feed,
        _ => panic!("expected oracle"),
    }
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 고정 가격 모드가 설정된 명시적 비율로 환산하는지 확인한다.
// 사전 조건: 별도 기존 PriceAdapter에 담보·현금 2:1 정책을 설정한다.
// 실행: 설정 조회와 양방향 수량 환산을 실행한다.
// 기대 결과: 설정이 그대로 유지되고 지정 비율과 내림 방식으로 환산된다.
#[test]
fn unified_fixed_mode_uses_immutable_explicit_ratios() {
    let f = F::new();
    let mut prices = Vec::new(&f.e);
    prices.push_back(FixedPrice {
        asset: f.coll.clone(),
        price: 2,
    });
    prices.push_back(FixedPrice {
        asset: f.cash.clone(),
        price: 1,
    });
    let config = AdapterConfig {
        factory: f.factory.clone(),
        mode: PriceMode::Fixed(prices),
    };
    let a = f.e.register(PriceAdapter, (config.clone(),));
    let c = PriceAdapterClient::new(&f.e, &a);
    assert_eq!(c.config(), config);
    assert_eq!(c.quote(&f.coll, &f.cash, &100), 200);
    assert_eq!(c.amount_for_value(&f.coll, &f.cash, &101), 50);
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 담보·현금 양쪽 오라클 가격과 지분의 기초 현금 환산을 함께 확인한다.
// 사전 조건: 가격을 제어할 수 있는 SEP-40 피드 대역과 실제 지분 볼트를 준비한다.
// 실행: 담보·현금 양쪽 가격을 반영해 기초 담보와 지분을 평가한다.
// 기대 결과: 직하위 현금 수량을 거쳐 지정 피드 비율로 환산한다. 실제 외부 가격 지원 검증은 아니다.
#[test]
fn oracle_mode_prices_both_sides_and_resolves_share_underlying() {
    use radius_price_adapter::{OracleAsset, PriceData};
    let f = F::oracle();
    let c = PriceAdapterClient::new(&f.e, &f.adapter);
    assert_eq!(c.quote(&f.coll, &f.cash, &100), 200);
    assert_eq!(c.amount_for_value(&f.coll, &f.cash, &101), 50);
    assert_eq!(c.quote(&f.lv, &f.cash, &100), 100);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &OracleAsset::Stellar(f.cash.clone()),
        &Some(PriceData {
            price: 50_000_000,
            timestamp: 1000,
        }),
    );
    assert_eq!(c.quote(&f.coll, &f.cash, &100), 400);
    f.open();
    assert_eq!(f.market().amount_due(&f.a), 9090);
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 누락·0·음수·미래·오래된 가격을 고정값으로 대체하지 않고 거부하는지 확인한다.
// 사전 조건: 피드 대역의 가격·시각을 임의 상태로 바꿀 수 있게 한다.
// 실행: 누락·0·음수·미래·유효기간 초과 가격을 각각 평가한다.
// 기대 결과: 모두 거부하며 고정 가격으로 자동 대체하지 않는다.
#[test]
fn missing_zero_negative_future_and_stale_prices_fail_without_fixed_fallback() {
    use radius_price_adapter::{OracleAsset, PriceData};
    let f = F::oracle();
    let feed = feed_of(&f);
    let mock = MockFeedClient::new(&f.e, &feed);
    let c = PriceAdapterClient::new(&f.e, &f.adapter);
    let asset = OracleAsset::Stellar(f.coll.clone());
    for data in [
        None,
        Some(PriceData {
            price: 0,
            timestamp: 1000,
        }),
        Some(PriceData {
            price: -1,
            timestamp: 1000,
        }),
        Some(PriceData {
            price: 100,
            timestamp: 1001,
        }),
        Some(PriceData {
            price: 100,
            timestamp: 0,
        }),
        Some(PriceData {
            price: 100,
            timestamp: 699,
        }),
    ] {
        mock.set(&asset, &data);
        assert!(c.try_quote(&f.coll, &f.cash, &100).is_err());
        assert!(c.try_amount_for_value(&f.coll, &f.cash, &100).is_err());
    }
    mock.set(
        &asset,
        &Some(PriceData {
            price: 200_000_000,
            timestamp: 700,
        }),
    );
    assert_eq!(c.quote(&f.coll, &f.cash, &100), 200);
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 피드의 정밀도나 기준 자산이 배포 설정과 달라지면 거부하는지 검사한다.
// 사전 조건: 배포 시 피드의 정밀도와 기준 통화를 고정한다.
// 실행: 피드 대역의 정밀도·기준 통화를 변경한 뒤 평가한다.
// 기대 결과: 배포 정책과 다른 메타데이터를 수용하지 않는다.
#[test]
fn oracle_precision_or_base_change_is_rejected() {
    use radius_price_adapter::OracleAsset;
    let f = F::oracle();
    let mock = MockFeedClient::new(&f.e, &feed_of(&f));
    let c = PriceAdapterClient::new(&f.e, &f.adapter);
    mock.metadata(
        &OracleAsset::Other(soroban_sdk::Symbol::new(&f.e, "USD")),
        &7,
    );
    assert!(c.try_quote(&f.coll, &f.cash, &100).is_err());
    mock.metadata(
        &OracleAsset::Other(soroban_sdk::Symbol::new(&f.e, "EUR")),
        &8,
    );
    assert!(c.try_quote(&f.coll, &f.cash, &100).is_err());
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 가격이 만료되면 신규 대출은 막되 가격 조회 없는 현금 상환과 자유 담보 인출은 유지한다.
// 사전 조건: 포지션 개시 후 피드의 가격 유효기간을 넘긴다.
// 실행: 신규 개시와 기존 채무의 현금 상환·자유 담보 인출을 비교한다.
// 기대 결과: 새 신용 제공은 막지만 가격 조회가 없는 종료 경로는 유지한다.
#[test]
fn stale_oracle_blocks_new_credit_but_cash_repayment_and_free_exit_work() {
    let f = F::oracle();
    f.open();
    f.e.ledger().set_timestamp(1301);
    assert!(f.market().try_check_margin(&f.a).is_err());
    assert!(f.market().position(&f.a).unwrap().cure_until.is_none());
    f.market().repay(&f.a, &f.a);
    CollateralClient::new(&f.e, &f.cv).withdraw(&10000);
    LendingClient::new(&f.e, &f.lv).withdraw(&1000, &f.b, &f.b, &f.b);
    let f = F::oracle();
    f.e.ledger().set_timestamp(1301);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 오라클 만료 중 만기 부도 선언은 가능하지만 가격이 필요한 청산은 실패하는지 확인한다.
// 사전 조건: 가격이 만료된 포지션을 만기까지 진행한다.
// 실행: 만기 부도를 선언하고 이어 청산을 시도한다.
// 기대 결과: 만기 미상환 판단은 가능하지만 유효 가격이 필요한 청산은 실패한다.
#[test]
fn expired_oracle_does_not_prevent_maturity_default_but_does_block_liquidation() {
    let f = F::oracle();
    f.open();
    f.default();
    assert!(f.market().position(&f.a).unwrap().default_at.is_some());
    assert!(f
        .market()
        .try_liquidate(&f.a, &f.b, &f.b, &9090, &f.b)
        .is_err());
    assert_eq!(f.market().amount_due(&f.a), 9090);
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 지원하지 않는 피드 매핑과 수치 범위를 넘는 중간 계산을 거부한다.
// 사전 조건: 미매핑 자산과 큰 고정 가격·수량 조합을 준비한다.
// 실행: 지원하지 않는 환산과 수치 범위를 넘는 계산을 실행한다.
// 기대 결과: 미지원·오버플로 입력을 잘린 값으로 처리하지 않고 실패한다.
#[test]
fn unsupported_feed_mapping_and_large_intermediates_fail_closed() {
    let f = F::oracle();
    let c = PriceAdapterClient::new(&f.e, &f.adapter);
    let unknown =
        f.e.register_stellar_asset_contract_v2(Address::generate(&f.e))
            .address();
    assert!(c.try_quote(&f.coll, &unknown, &1).is_err());
    let mut prices = Vec::new(&f.e);
    prices.push_back(FixedPrice {
        asset: f.coll.clone(),
        price: i128::MAX,
    });
    prices.push_back(FixedPrice {
        asset: f.cash.clone(),
        price: 1,
    });
    let a = f.e.register(
        PriceAdapter,
        (AdapterConfig {
            factory: f.factory.clone(),
            mode: PriceMode::Fixed(prices),
        },),
    );
    assert!(PriceAdapterClient::new(&f.e, &a)
        .try_quote(&f.coll, &f.cash, &i128::MAX)
        .is_err());
}

// [유형: 별도 가격 정책 회귀]
// 검증 대상: 빈 고정 가격 목록을 사용하는 배포를 거부한다.
// 사전 조건: 기존 PriceAdapter의 Fixed 목록을 비운다.
// 실행: 계약을 배포한다.
// 기대 결과: 생성자가 정책을 거부한다.
#[test]
#[should_panic]
fn empty_fixed_policy_is_rejected_at_deployment() {
    let e = Env::default();
    let factory = Address::generate(&e);
    e.register(
        PriceAdapter,
        (AdapterConfig {
            factory,
            mode: PriceMode::Fixed(Vec::new(&e)),
        },),
    );
}
// [유형: 별도 가격 정책 회귀]
// 검증 대상: 같은 자산의 중복 고정 가격 설정을 사용하는 배포를 거부한다.
// 사전 조건: 기존 PriceAdapter의 Fixed 목록에 같은 자산을 다른 가격으로 중복 지정한다.
// 실행: 계약을 배포한다.
// 기대 결과: 모호한 가격 정책을 생성자에서 거부한다.
#[test]
#[should_panic]
fn duplicate_fixed_asset_is_rejected_at_deployment() {
    let e = Env::default();
    let asset = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let mut prices = Vec::new(&e);
    prices.push_back(FixedPrice {
        asset: asset.clone(),
        price: 1,
    });
    prices.push_back(FixedPrice { asset, price: 2 });
    e.register(
        PriceAdapter,
        (AdapterConfig {
            factory: Address::generate(&e),
            mode: PriceMode::Fixed(prices),
        },),
    );
}

#[path = "provider_tests.rs"]
mod provider_tests;

// [유형: 실제 계약 혼합 통합]
// 사전 조건: 360·365일 기준의 마켓과 정상·조기 부도 흐름을 준비한다.
// 실행: 개시 P2와 경과 이자·조기 부도 정산을 같은 일수 기준으로 비교한다.
// 기대 결과: 마켓에 저장한 360·365 분모가 모든 계산 경로에 일관되게 적용된다.
#[test]
fn agreed_year_basis_applies_to_open_repayment_and_early_default() {
    for basis in [360u32, 365] {
        for early_default in [false, true] {
            let f = F::wasm();
            let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
            pc.set_lending_asset(
                &f.cash,
                &radius_repo_types::LendingPolicy {
                    min_debt: 10,
                    day_count_basis: basis,
                },
            );
            let mut params = f.market().config().params;
            params.year_basis_days = basis;
            params.rate_bps = 1000;
            params.cure = 10 * DAY;
            params.maturity = 1000 + 30 * DAY;
            // 기준은 요청의 필드가 아니라 ProtocolConfig에서 읽는다.
            let (market, vault) = f.create(&params);
            let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
            assert_eq!(f.market().config().params.year_basis_days, 360);
            // 새 설정을 다시 바꿔도 이미 배포한 시장의 계산 기준은 유지한다.
            pc.set_lending_asset(
                &f.cash,
                &radius_repo_types::LendingPolicy {
                    min_debt: 10,
                    day_count_basis: if basis == 360 { 365 } else { 360 },
                },
            );
            LendingClient::new(&f.e, &vault).deposit(&200000, &f.b, &f.b, &f.b);
            RepoRouterClient::new(&f.e, &f.router).open(
                &f.a,
                &market,
                &100000,
                &100000,
                &90000,
                &params.maturity,
            );
            let expected = 90000 + (270000 + basis as i128 - 1) / basis as i128;
            assert_eq!(m.amount_due(&f.a), expected);
            assert_eq!(m.config().params.year_basis_days, basis);
            if early_default {
                token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &10000);
                m.check_margin(&f.a);
                f.e.ledger().set_timestamp(1000 + 10 * DAY);
                MaturityControllerClient::new(&f.e, &f.controller)
                    .declare_default(&market, &f.a, &f.b, &f.b);
                let expected_due = 90000 + (90000 + basis as i128 - 1) / basis as i128;
                assert_eq!(m.amount_due(&f.a), expected_due);
                assert_eq!(
                    radius_lending_vault::DebtVaultClient::new(&f.e, &vault).outstanding(),
                    expected_due
                );
            } else {
                f.e.ledger().set_timestamp(1000 + 10 * DAY);
                let accrued_due = 90000 + (90000 + basis as i128 - 1) / basis as i128;
                assert_eq!(m.accrued(&f.a), accrued_due);
                let before = token::Client::new(&f.e, &f.cash).balance(&f.a);
                m.repay_accrued(&f.a, &f.a);
                assert_eq!(
                    before - token::Client::new(&f.e, &f.cash).balance(&f.a),
                    accrued_due
                );
                assert_eq!(m.amount_due(&f.a), 0);
            }
        }
    }
}

// [유형: 전체 WASM · 이자 기준 거부]
// 검증 대상: ProtocolConfig와 직접 배포한 Market 모두 360·365만 허용한다.
// 실행: 0·364·366·400·최대값으로 생성과 직접 초기화를 시도한다.
// 기대 결과: Factory 우회 여부와 관계없이 잘못된 기준은 거부된다.
#[test]
fn year_basis_rejects_unsupported_configuration() {
    let f = F::wasm();
    for basis in [0u32, 364, 366, 400, u32::MAX] {
        let mut config = f.market().config();
        config.params.year_basis_days = basis;
        assert!(
            radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
                .try_set_lending_asset(
                    &f.cash,
                    &radius_repo_types::LendingPolicy {
                        min_debt: 10,
                        day_count_basis: basis
                    }
                )
                .is_err()
        );
        let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            f.e.register(MARKET, (config,));
        }));
        assert!(rejected.is_err());
    }
}

// [유형: 전체 WASM 통합]
// 검증 대상: 실제 WASM 배치에서 개시·상환·인출을 실행하고 정상 종료 상태를 확인한다.
// 사전 조건: 실제 Router WASM과 팩토리 배포 계약을 연결한다.
// 실행: 배치 개시와 이어지는 상환·인출을 실행한다.
// 기대 결과: 허용된 호출 조합으로 거래가 종료되고 잔고·채무·할당이 맞는다.
#[test]
fn batch_open_repay_withdraw_wasm() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.batch(
        &f.a,
        &soroban_sdk::vec![
            &f.e,
            Deposit(f.m.clone(), 10000),
            Lock(f.m.clone(), 10000),
            Open(f.m.clone(), 9000, 1000 + 30 * DAY)
        ],
    );
    assert_eq!(f.market().amount_due(&f.a), 9090);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)],
    );
    assert_eq!(f.market().amount_due(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
}

// [유형: 전체 WASM 통합 · 실패·롤백]
// 검증 대상: 최종 건전성 실패와 포지션 없는 잠금은 배치의 앞선 상태 변경까지 되돌린다.
// 사전 조건: 최종 LTV 실패 배치와 포지션을 만들지 않는 잠금 배치를 준비한다.
// 실행: 각 배치를 실행한다.
// 기대 결과: 미완성 포지션이나 고립된 할당을 남기지 않고 앞선 변경도 취소한다.
#[test]
fn batch_final_failure_and_orphan_lock_roll_back() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    for actions in [
        soroban_sdk::vec![
            &f.e,
            Deposit(f.m.clone(), 10000),
            Lock(f.m.clone(), 10000),
            Open(f.m.clone(), 9900, 1000 + 30 * DAY)
        ],
        soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 10000), Lock(f.m.clone(), 10000)],
    ] {
        assert!(r.try_batch(&f.a, &actions).is_err());
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
        assert!(f.market().position(&f.a).is_none());
    }
}

// [유형: 전체 WASM 통합 · 실패·롤백]
// 검증 대상: 같은 배치의 마지막 인출이 실패하면 앞서 수행한 상환과 담보 해제도 취소한다.
// 사전 조건: 활성 포지션에서 마지막 인출이 실패하는 상환 배치를 준비한다.
// 실행: 상환·해제 뒤 잘못된 인출을 같은 배치에서 실행한다.
// 기대 결과: 마지막 실패가 앞선 상환과 담보 해제까지 되돌린다.
#[test]
fn batch_late_withdraw_failure_rolls_back_repayment() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    f.open();
    let cash_before = token::Client::new(&f.e, &f.cash).balance(&f.a);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10001)]
        )
        .is_err());
    assert_eq!(f.market().amount_due(&f.a), 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&f.a), cash_before);
}

// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 배치의 보유자 승인이 없거나 허용 개수를 벗어나면 실행하지 않는다.
// 사전 조건: 빈 배치·개수 초과 배치와 잘못된 금액의 승인 트리를 준비한다.
// 실행: 해당 입력으로 batch를 실행한다.
// 기대 결과: 길이·정확한 함수 인자·보유자 권한 검사를 통과해야만 실행된다.
#[test]
fn batch_requires_exact_holder_authorization_and_bounds() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let actions = soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 1)];
    f.e.mock_auths(&[]);
    assert!(r.try_batch(&f.a, &actions).is_err());
    // 다른 수량으로 서명한 승인 트리는 이 배치를 실행할 권한이 없다.
    r.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "batch",
            args: (
                f.a.clone(),
                soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 2)],
            )
                .into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(r.try_batch(&f.a, &actions).is_err());
    f.e.mock_all_auths();
    assert!(r.try_batch(&f.a, &Vec::new(&f.e)).is_err());
    let mut too_many = Vec::new(&f.e);
    for _ in 0..17 {
        too_many.push_back(Deposit(f.m.clone(), 1));
    }
    assert!(r.try_batch(&f.a, &too_many).is_err());
    assert!(r
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(Address::generate(&f.e))]
        )
        .is_err());
}

// [유형: 전체 WASM 통합]
// 검증 대상: 신규 개시 중지 중에도 부분 치유와 상환·퇴장은 허용하고 치유 기한을 보존한다.
// 사전 조건: 증거금 부족 포지션에서 신규 개시를 중지한다.
// 실행: 부분 보충과 종료 경로를 배치로 실행한다.
// 기대 결과: 부분 치유를 허용하며 필요한 치유 기한은 보존하고 상환·퇴장을 막지 않는다.
#[test]
fn batch_partial_cure_and_exit_remain_available_when_paused() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 100), Lock(f.m.clone(), 100)],
    );
    assert_eq!(
        f.market().position(&f.a).unwrap().cure_until,
        Some(1000 + DAY)
    );
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 9100)],
    );
    assert_eq!(f.market().amount_due(&f.a), 0);
}

// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 함수·인자·하위 호출을 정확히 포함한 보유자 승인 트리로 배치가 성공한다.
// 사전 조건: 보유자가 배치와 필요한 하위 호출 전체를 정확한 인자로 승인한다.
// 실행: 그 승인 트리만 허용한 상태에서 배치를 실행한다.
// 기대 결과: 추가 임의 권한 없이 서명한 호출 트리로 성공한다.
#[test]
fn batch_exact_auth_tree_succeeds() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let actions = soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 10)];
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "batch",
            args: (f.a.clone(), actions.clone()).into_val(&f.e),
            sub_invokes: &[MockAuthInvoke {
                contract: &f.cv,
                fn_name: "deposit",
                args: (10_i128,).into_val(&f.e),
                sub_invokes: &[MockAuthInvoke {
                    contract: &f.coll,
                    fn_name: "transfer",
                    args: (f.a.clone(), f.cv.clone(), 10_i128).into_val(&f.e),
                    sub_invokes: &[],
                }],
            }],
        },
    }])
    .batch(&f.a, &actions);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10);
}

// [유형: 전체 WASM 통합]
// 검증 대상: 배치에 명시하지 않았어도 같은 담보 볼트를 공유하는 마켓의 할당과 증거금 상태를 확인한다.
// 사전 조건: 두 마켓이 같은 담보 볼트를 공유하고 외부 회수로 둘 다 영향을 받게 한다.
// 실행: 입력에는 한 마켓만 포함한 배치를 실행한다.
// 기대 결과: 공유 볼트의 다른 할당도 추적·동기화해 필요한 증거금 확인을 빠뜨리지 않는다.
#[test]
fn batch_tracks_other_markets_sharing_the_vault() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    f.open();
    let mut params = f.market().config().params;
    params.rate_bps += 1;
    let (other, lv) = MarketFactoryClient::new(&f.e, &f.factory)
        .create_market(&radius_repo_types::MarketRequest::from(&params));
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&lv, &true);
    LendingClient::new(&f.e, &lv).deposit(&100_000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.batch(
        &f.a,
        &soroban_sdk::vec![
            &f.e,
            Deposit(other.clone(), 10000),
            Lock(other.clone(), 10000),
            Open(other.clone(), 9000, params.maturity)
        ],
    );
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &2000);
    // 입력에 M1만 있어도 공유 볼트 동기화는 M2 할당도 줄이므로 함께 확인한다.
    r.batch(&f.a, &soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 1)]);
    assert!(f.market().position(&f.a).unwrap().cure_until.is_some());
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &other)
        .position(&f.a)
        .unwrap()
        .cure_until
        .is_some());
}

// 전체 WASM 시나리오를 권한·회계·롤백·거래 흐름별로 따로 실행할 수 있게 분리한다.
#[path = "wasm_scenarios.rs"]
mod wasm_scenarios;

// [유형: ProtocolConfig 전체 WASM 배포 연동]
// Config 변경 전후 동일한 생성 요청을 실행한다. 기존 마켓 조건은 고정되고 새 마켓만 새 어댑터·LTV·최소 채무를 받는다.
#[test]
fn protocol_config_wasm_snapshots_policy_and_adapter_per_market() {
    let f = F::wasm();
    let old = f.market().config();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let adapter = f.e.register(
        FIXED_ADAPTER,
        (FixedAdapterConfig {
            factory: f.factory.clone(),
            assets: soroban_sdk::vec![&f.e, f.coll.clone(), f.cash.clone()],
        },),
    );
    pc.set_collateral(
        &f.coll,
        &radius_repo_types::CollateralProfile {
            collateral_vault_factory: f.vf.clone(),
            price_adapter: adapter.clone(),
            participants: f.registry.clone(),
        },
    );
    pc.set_borrow_ltv(&f.coll, &1, &8500);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 100,
            day_count_basis: 360,
        },
    );
    let request = radius_repo_types::MarketRequest::from(&old.params);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let (market, _) = factory.create_market(&request);
    assert_ne!(market, f.m);
    let next = radius_repo_market::RepoMarketClient::new(&f.e, &market).config();
    assert_eq!(next.params.adapter, adapter);
    assert_eq!(next.params.borrow_ltv, 8500);
    assert_eq!(next.min_debt, 100);
    assert_eq!(next.params.year_basis_days, 360);
    assert_eq!(next.protocol_policy, pc.policy());
    assert_eq!(f.market().config(), old);
    assert!(factory.try_create_market(&request).is_err());
    // 삭제와 신규 배포 차단은 기존 시장의 약정 상환을 막지 않는다.
    f.open();
    pc.remove_collateral(&f.coll);
    pc.remove_lending_asset(&f.cash);
    assert!(factory.try_create_market(&request).is_err());
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().amount_due(&f.a), 0);
}

// [유형: ProtocolConfig 정책 거부]
// 수수료 설정은 배포를 막지 않으며 공통 Registry에 연결되지 않은 프로필은 거부한다.
#[test]
fn protocol_config_allows_fee_settings_but_rejects_incompatible_profiles() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.maturity += 1;
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    pc.set_fee(&100, &Some(f.b.clone()));
    let (market, _) = factory.create_market(&request);
    assert_eq!(
        radius_repo_market::RepoMarketClient::new(&f.e, &market)
            .config()
            .protocol_policy
            .fee_bps,
        100
    );
    pc.set_fee(&0, &None);
    let mut profile = pc.collateral_profile(&f.coll).unwrap();
    profile.participants = f.adapter.clone();
    pc.set_collateral(&f.coll, &profile);
    assert!(factory.try_create_market(&request).is_err());
    profile.participants = f.registry.clone();
    profile.price_adapter = f.adapter.clone();
    pc.set_collateral(&f.coll, &profile);
    factory.create_market(&request);
}

// [유형: 최소 채무와 상태 복원]
// 개시 P2가 Config의 최소 채무보다 작으면 예치·잠금·지급이 모두 되돌아간다.
// 설정을 낮춰도 기존 마켓에는 적용되지 않으며 새 마켓에만 적용된다.
#[test]
fn protocol_config_min_debt_rejects_open_and_preserves_existing_terms() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 9000,
            day_count_basis: 360,
        },
    );
    let mut params = f.market().config().params;
    params.rate_bps = 0;
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let collateral = token::Client::new(&f.e, &f.coll);
    let before = collateral.balance(&f.a);
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &8000, &params.maturity)
        .is_err());
    assert_eq!(collateral.balance(&f.a), before);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&lv), 20000);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 1,
            day_count_basis: 360,
        },
    );
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &8000, &params.maturity)
        .is_err());
    router.open(&f.a, &market, &10000, &10000, &9000, &params.maturity);
    radius_repo_market::RepoMarketClient::new(&f.e, &market).repay(&f.a, &f.a);
}

// [유형: 단계별 정책]
// 하위 지분의 기초 담보 프로필을 읽고 깊이별 LTV를 적용한다. 깊이 제한 변경은 새 시장에만 적용된다.
#[test]
fn protocol_config_applies_base_profile_and_depth_specific_ltv() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_borrow_ltv(&f.coll, &2, &8000);
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.maturity -= DAY;
    let (market, _) = f.create(&params);
    let cfg = radius_repo_market::RepoMarketClient::new(&f.e, &market).config();
    assert_eq!(cfg.params.borrow_ltv, 8000);
    assert_eq!(cfg.params.adapter, f.adapter);
    pc.set_max_depth(&1);
    params.maturity -= 1;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
    assert_eq!(
        radius_repo_market::RepoMarketClient::new(&f.e, &market).config(),
        cfg
    );
}

// [유형: 실제 WASM TTL 유지] 거래 없이 TTL 임계값에 도달해도 유지 호출로 정책을 보존한다.
// 테스트 호스트의 원장 진행 검증이며, 공개 네트워크 아카이브 복원 검증은 아니다.
#[test]
fn protocol_config_wasm_keep_alive_preserves_policy_without_admin_auth() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let policy = pc.policy();
    let cash = pc.lending_policy(&f.cash);
    let collateral = pc.collateral_profile(&f.coll);
    f.e.mock_auths(&[]);
    for sequence in [420_000, 840_000, 1_260_000] {
        f.e.ledger().set_sequence_number(sequence);
        pc.keep_alive(&f.cash);
        pc.keep_alive(&f.coll);
        assert_eq!(pc.policy(), policy);
        assert_eq!(pc.lending_policy(&f.cash), cash);
        assert_eq!(pc.collateral_profile(&f.coll), collateral);
        for depth in 1..=3 {
            assert_eq!(pc.borrow_ltv(&f.coll, &depth), Some(9200));
        }
    }
}

// [유형: 수수료 미적용] 수수료 설정이 있어도 대출·상환은 기존 금액대로 처리하고 수령자에게 차감하지 않는다.
#[test]
fn protocol_config_fee_is_metadata_only_until_future_settlement() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_fee(&1000, &Some(f.b.clone()));
    let params = f.market().config().params;
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let cash = token::Client::new(&f.e, &f.cash);
    let recipient_before = cash.balance(&f.b);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &9000,
        &params.maturity,
    );
    let client = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    assert_eq!(client.amount_due(&f.a), 9090);
    client.repay(&f.a, &f.a);
    assert_eq!(cash.balance(&lv), 20090);
    assert_eq!(cash.balance(&f.b), recipient_before);
    assert_eq!(client.amount_due(&f.a), 0);
}
