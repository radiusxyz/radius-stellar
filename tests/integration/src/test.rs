// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
extern crate std;
use radius_collateral_vault_factory::{CollateralVaultFactory, CollateralVaultFactoryClient};
use radius_fixed_price_adapter::{FixedAdapterConfig, FixedPriceAdapter};
use radius_market_factory::{MarketFactory, MarketFactoryClient};
use radius_participant_registry::{ParticipantRegistry, ParticipantRegistryClient};
use radius_price_adapter::{
    AdapterConfig, FixedPrice, PriceAdapter, PriceAdapterClient, PriceMode,
};
use radius_repo_router::{RepoRouter, RepoRouterClient};
use radius_repo_types::{CollateralClient, LendingClient, MarketTerms};
use soroban_sdk::{
    testutils::{Address as _, Events as _, IssuerFlags, Ledger, MockAuth, MockAuthInvoke},
    token, Address, BytesN, Env, IntoVal, Vec,
};

const REGISTRY: &[u8] = include_bytes!("../../../artifacts/radius_participant_registry.wasm");
const ROUTER: &[u8] = include_bytes!("../../../artifacts/radius_repo_router.wasm");
const FIXED_ADAPTER: &[u8] = include_bytes!("../../../artifacts/radius_fixed_price_adapter.wasm");
const ADAPTER: &[u8] = include_bytes!("../../../artifacts/radius_price_adapter.wasm");
const VF: &[u8] = include_bytes!("../../../artifacts/radius_collateral_vault_factory.wasm");
const PC: &[u8] = include_bytes!("../../../artifacts/radius_protocol_config.wasm");
const MR: &[u8] = include_bytes!("../../../artifacts/radius_market_registry.wasm");
const NAV_ADAPTER: &[u8] = include_bytes!("../../../artifacts/radius_price_feed_adapter.wasm");
const MF: &[u8] = include_bytes!("../../../artifacts/radius_market_factory.wasm");
const DAY: u64 = 86400;
// Ethereum과 동일한 LV 추가 정밀도 6자리. 현금 SAC 7자리와 지분 13자리를 구분한다.
const SHARE_SCALE: i128 = 1_000_000;
const CV: &[u8] = include_bytes!("../../../artifacts/radius_collateral_vault.wasm");
const LV: &[u8] = include_bytes!("../../../artifacts/radius_lending_vault.wasm");
const MARKET: &[u8] = include_bytes!("../../../artifacts/radius_repo_market.wasm");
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
        Self::setup_with_nav(vm, use_oracle, false)
    }
    fn managed_nav() -> Self {
        Self::setup_with_nav(true, false, true)
    }
    fn setup_with_nav(vm: bool, use_oracle: bool, managed_nav: bool) -> Self {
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
        let adapter = Address::generate(&e);
        let vf = Address::generate(&e);
        let permission = if vm {
            e.register(
                include_bytes!("../../../artifacts/radius_permission_adapter.wasm").as_slice(),
                (admin.clone(),),
            )
        } else {
            e.register(
                radius_permission_adapter::PermissionAdapter,
                (admin.clone(),),
            )
        };
        if vm {
            e.register_at(
                &registry,
                REGISTRY,
                (admin.clone(), factory.clone(), permission.clone()),
            );
        } else {
            e.register_at(
                &registry,
                ParticipantRegistry,
                (admin.clone(), factory.clone(), permission.clone()),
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
        // 로컬 검증용 기간. 실제 운영 상한은 별도로 설정한다.
        policies.set_max_term(&(365 * DAY));
        policies.set_max_apr(&10000);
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
        let nav_feed = e.register(NavFeedMock, ());
        let nav_config = radius_price_feed_adapter::FeedConfig {
            collateral: coll.clone(),
            feed: nav_feed,
            feed_asset: radius_price_feed_adapter::FeedAsset::Stellar(coll.clone()),
            network_id: e.ledger().network_id(),
            decimals: 8,
            max_age: 60,
        };
        let nav_adapter = if vm {
            e.register(NAV_ADAPTER, (nav_config,))
        } else {
            e.register(radius_price_feed_adapter::PriceFeedAdapter, (nav_config,))
        };
        let nav_adapter = if managed_nav {
            e.register(
                include_bytes!("../../../artifacts/radius_nav_oracle.wasm").as_slice(),
                (admin.clone(), coll.clone(), nav_adapter, 60u64),
            )
        } else {
            nav_adapter
        };
        policies.set_nav_policy(
            &coll,
            &radius_repo_types::NavPolicy {
                adapter: nav_adapter,
                floor: 9_500_000,
            },
        );
        for d in 1..=3 {
            policies.set_borrow_ltv(&coll, &d, &9200);
        }
        let mut base = Vec::new(&e);
        base.push_back(coll.clone());
        base.push_back(cash.clone());
        let mr = if vm {
            e.register(MR, (admin.clone(), 60u64))
        } else {
            e.register(
                radius_market_registry::MarketRegistry,
                (admin.clone(), 60u64),
            )
        };
        if vm {
            e.register_at(
                &factory,
                MF,
                (
                    router.clone(),
                    registry.clone(),
                    vf.clone(),
                    pc.clone(),
                    mr.clone(),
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
                    pc.clone(),
                    mr.clone(),
                    mh,
                    lh,
                    base,
                ),
            );
        }
        radius_market_registry::MarketRegistryClient::new(&e, &mr).bootstrap_factory(&factory);
        let ca = token::StellarAssetClient::new(&e, &coll);
        let ua = token::StellarAssetClient::new(&e, &cash);
        for who in [&a, &b, &third] {
            // 로컬 테스트용 KYC 기록. 실제 공급자 API 연결을 의미하지 않는다.
            let kyc = radius_permission_adapter::PermissionAdapterClient::new(&e, &permission);
            kyc.set_approval(who, &coll, &u64::MAX);
            kyc.set_approval(who, &cash, &u64::MAX);
            ca.set_authorized(who, &true);
            ua.set_authorized(who, &true);
        }
        ca.mint(&a, &1_000_000);
        ua.mint(&b, &1_000_000);
        ua.mint(&a, &100_000);
        ua.mint(&third, &1_000_000);
        let p = MarketTerms {
            collateral_market: None,
            designated_borrower: None,
            lender: b.clone(),
            collateral: coll.clone(),
            asset: cash.clone(),
            adapter: adapter.clone(),
            maturity: 1000 + 30 * DAY,
            apr: 1200,
            year_basis_days: 360,
            borrow_ltv: 9200,
            min_first_draw_bps: 1,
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
}
// [유형: 실제 계약 혼합 통합]
// 검증 대상: 실제 팩토리로 만든 시장에서 개시·P2 상환·담보와 현금 인출을 확인한다. 만기부터 가능한 전액 상환 사례다.
// 사전 조건: 실제 팩토리로 생성한 마켓·현금 볼트·담보 볼트를 준비한다.
// 실행: 담보 10,000으로 원금 9,000을 빌린 뒤 만기에 P2를 상환하고 담보·유휴 현금을 인출한다.
// 기대 결과: P2=9,090 정산 후 채무·할당이 0이 되고 담보가 소유자에게 돌아온다.
#[test]
fn real_factories_open_repay_and_exit() {
    let f = F::new();
    f.open();
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    let c = CollateralClient::new(&f.e, &f.cv);
    assert_eq!(c.allocation(&f.m), 10000);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(c.allocation(&f.m), 0);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
    assert_eq!(
        LendingClient::new(&f.e, &f.lv).withdraw(&1000, &f.b, &f.b, &f.b),
        (1000 * 100001 * SHARE_SCALE + 100090) / 100091
    );
    assert_eq!(f.market().debtOf(&f.a), 0);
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
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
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
// [유형: 전체 WASM 통합]
// 검증 대상: 상환 완료 후 중복 상환이 거부되고 시간이 지나도 채무가 다시 생기지 않는다.
// 사전 조건: 전체 WASM 포지션을 전액 상환한다.
// 실행: 중복 상환을 시도하고 만기 이후 채무를 조회한다.
// 기대 결과: 이미 닫힌 채무에 추가 수납·채무·할당 변경이 생기지 않는다.
#[test]
fn repaid_position_rejects_repayment_and_stays_debt_free_after_maturity() {
    let f = F::wasm();
    f.open();
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    assert!(f.market().try_repay(&f.a, &f.a).is_err());
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity + DAY);
    assert!(f.market().isMatured());
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(f.market().debtOf(&f.a), 0);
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
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
    let cash = token::Client::new(&f.e, &f.cash);
    let vault = LendingClient::new(&f.e, &f.lv);
    let assets = cash.balance(&f.lv);
    let shares = vault.balance(&f.b);
    let before = cash.balance(&f.b);
    assert_eq!(assets, 100090);
    let exit = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    // 가상 자산 +1 환산으로 실제 현금과 전체 지분의 환매액 사이에 최소 단위 차이가 남는다.
    assert_eq!(exit.max_withdraw(&f.b), assets - 1);
    assert!(exit.try_withdraw(&assets, &f.b, &f.b, &f.b).is_err());
    assert_eq!(cash.balance(&f.b), before);
    assert_eq!(vault.balance(&f.b), shares);
    assert_eq!(exit.redeem(&shares, &f.b, &f.b, &f.b), assets - 1);
    assert_eq!(cash.balance(&f.b), before + assets - 1);
    assert_eq!(cash.balance(&f.lv), 1);
    assert_eq!(vault.balance(&f.b), 0);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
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
    assert_eq!(adapter.quote(&f.lv, &f.cash, &(100 * SHARE_SCALE)), 100);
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
    fn create(&self, p: &MarketTerms) -> (Address, Address) {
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
    params.apr = 1;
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
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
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
// 기대 결과: 상위 만기는 하위와 같아야 하고 4단계는 거부된다.
#[test]
fn three_depth_limit_and_maturity_order_are_enforced() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.lender = f.third.clone();
    p.borrow_ltv -= 100;
    let (m2, lv2) = f.create(&p);
    assert_eq!(MarketFactoryClient::new(&f.e, &f.factory).depth_of(&m2), 2);
    let mut invalid = p.clone();
    invalid.maturity += 2 * DAY;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&invalid))
        .is_err());
    p.collateral = lv2;
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.borrow_ltv -= 100;
    let (m3, lv3) = f.create(&p);
    assert_eq!(MarketFactoryClient::new(&f.e, &f.factory).depth_of(&m3), 3);
    p.collateral = lv3;
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.borrow_ltv -= 100;
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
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
fn frozen_collateral_still_allows_cash_repayment_and_unlock() {
    let f = F::new();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.cv, &false);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.a, &false);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_withdraw(&f.a, &f.m, &10000)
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
    params.collateral_market =
        MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
    params.lender = f.third.clone();
    params.borrow_ltv -= 100;
    params.apr = 1;
    let (market, lending_vault) = f.create(&params);
    LendingClient::new(&f.e, &lending_vault).deposit(&20000, &f.third, &f.third, &f.third);
    let share_vault = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &market,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &params.maturity,
    );
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &false);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.b, &f.b);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &share_vault);
    assert_eq!(m.debtOf(&f.b), 0);
    assert_eq!(cv.allocation(&market), 0);
    assert_eq!(cv.unencumbered(), 10000 * SHARE_SCALE);
    let shares = token::Client::new(&f.e, &f.lv);
    let owner_before = shares.balance(&f.b);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.b, &market, &(10000 * SHARE_SCALE));
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(shares.balance(&share_vault), 0);
    assert_eq!(shares.balance(&f.b), owner_before + 10000 * SHARE_SCALE);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 3단계 포지션을 실제로 열고 원담보 토큰이 최하단 볼트에만 남는지 확인한다.
// 사전 조건: 기초 SAC와 두 단계의 LV 지분 담보 볼트를 준비한다.
// 실행: 동일 만기와 단계별 감소 LTV로 세 포지션을 실제 개시한다.
// 기대 결과: 위 단계에는 지분만 이동하고 원담보는 최하단 볼트에 유지된다.
#[test]
fn three_actual_open_positions_keep_original_tokens_at_the_bottom() {
    let f = F::new();
    f.open();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.lender = f.third.clone();
    p.borrow_ltv -= 100;
    p.apr = 1;
    let (m2, lv2) = f.create(&p);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
    let bcv = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &m2,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &p.maturity,
    );
    let d = Address::generate(&f.e);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&d, &true);
    let u = token::StellarAssetClient::new(&f.e, &f.cash);
    u.set_authorized(&d, &true);
    let permission = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &permission);
    kyc.set_approval(&d, &f.coll, &u64::MAX);
    kyc.set_approval(&d, &f.cash, &u64::MAX);
    u.mint(&d, &100000);
    p.collateral = lv2.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.lender = d.clone();
    p.borrow_ltv -= 100;
    let (m3, lv3) = f.create(&p);
    LendingClient::new(&f.e, &lv3).deposit(&20000, &d, &d, &d);
    let ccv = f.share_vault(&f.third, &lv2);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.third,
        &m3,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &7000,
        &p.maturity,
    );
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&bcv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&ccv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m2).debtOf(&f.b) > 0);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m3).debtOf(&f.third) > 0);
}
// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 시장 생성·볼트 배포·지급 등 권한이 필요한 호출을 승인 없이 실행하면 거부되는지 검사한다.
// 사전 조건: 시장·볼트·지급 API를 호출할 환경에서 승인 대역을 제거한다.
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
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
    f.e.ledger().set_timestamp(1000 + 30 * DAY);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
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

// [기부 격리·반올림] 직접 전송한 현금은 지분 가격과 역환산 수량을 바꾸지 않는다.
#[test]
fn fixed_share_conversion_ignores_direct_cash_donations() {
    let f = F::wasm();
    let adapter = radius_fixed_price_adapter::FixedPriceAdapterClient::new(&f.e, &f.adapter);
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let before = (
        lv.total_assets(),
        lv.available_cash(),
        adapter.quote(&f.lv, &f.cash, &(100 * SHARE_SCALE)),
    );
    token::Client::new(&f.e, &f.cash).transfer(&f.b, &f.lv, &900000);
    assert_eq!(
        (
            lv.total_assets(),
            lv.available_cash(),
            adapter.quote(&f.lv, &f.cash, &(100 * SHARE_SCALE))
        ),
        before
    );
    assert_eq!(adapter.quote(&f.lv, &f.cash, &1), 0);
    for value in [0, 1, 10, 100, 12345] {
        let shares = adapter.amount_for_value(&f.lv, &f.cash, &value);
        assert_eq!(shares, value * SHARE_SCALE);
        assert!(adapter.quote(&f.lv, &f.cash, &shares) <= value);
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
    for shares in [0, 1, SHARE_SCALE, 123 * SHARE_SCALE, 999 * SHARE_SCALE] {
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
    assert_eq!(c.quote(&f.lv, &f.cash, &(100 * SHARE_SCALE)), 100);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &OracleAsset::Stellar(f.cash.clone()),
        &Some(PriceData {
            price: 50_000_000,
            timestamp: 1000,
        }),
    );
    assert_eq!(c.quote(&f.coll, &f.cash, &100), 400);
    f.open();
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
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
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)],
    );
    assert_eq!(f.market().debtOf(&f.a), 0);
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
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10001)]
        )
        .is_err());
    // 실패한 배치의 Repaid·PositionClosed는 성공 이벤트 목록에 남지 않는다.
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(f.market().debtOf(&f.a), 9090);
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

// 전체 WASM 시나리오를 권한·회계·롤백·거래 흐름별로 따로 실행할 수 있게 분리한다.
#[path = "wasm_scenarios.rs"]
mod wasm_scenarios;

// [유형: ProtocolConfig 전체 WASM 배포 연동]
// 기존 조건은 고정된다. 새 요청은 변경된 LTV 상한을 준수하고 새 어댑터·최소 채무를 받는다.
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
    let mut request = radius_repo_types::MarketRequest::from(&old.params);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    assert!(factory.try_create_market(&request).is_err());
    request.borrow_ltv = 8500;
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
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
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
    params.apr = 1;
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
    f.e.ledger().set_timestamp(
        f.e.ledger().timestamp().max(
            radius_repo_market::RepoMarketClient::new(&f.e, &market)
                .config()
                .params
                .maturity,
        ),
    );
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
    params.borrow_ltv = 8000;
    params.collateral_market =
        MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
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

// [수수료 적용] 납부자는 원금+이자 전액을 내고, 이자 수수료만 수령자에게 전송한다.
#[test]
fn protocol_config_fee_is_paid_from_interest() {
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
    assert_eq!(client.debtOf(&f.a), 9000);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(client.config().params.maturity),
    );
    client.repay(&f.a, &f.a);
    assert_eq!(cash.balance(&lv), 20081);
    assert_eq!(cash.balance(&f.b), recipient_before + 9);
    assert_eq!(client.debtOf(&f.a), 0);
}

// 지정 차입자만 개시할 수 있고 거부된 시도의 예치·잠금·현금 상태는 원상복구된다.
#[test]
fn designated_borrower_is_enforced_and_rejection_is_atomic() {
    let f = F::wasm();
    let mut params = f.market().config().params;
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.third, &true);
    params.designated_borrower = Some(f.third.clone());
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let before = token::Client::new(&f.e, &f.coll).balance(&f.a);
    let router = RepoRouterClient::new(&f.e, &f.router);
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &9000, &params.maturity)
        .is_err());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), before);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&lv), 20000);
    // 별도 마켓에서 지정한 실제 보유자는 정상 개시한다.
    params.designated_borrower = Some(f.a.clone());
    let (allowed, vault) = f.create(&params);
    LendingClient::new(&f.e, &vault).deposit(&20000, &f.b, &f.b, &f.b);
    router.open(&f.a, &allowed, &10000, &10000, &9000, &params.maturity);
    f.e.ledger().set_timestamp(
        f.e.ledger().timestamp().max(
            radius_repo_market::RepoMarketClient::new(&f.e, &allowed)
                .config()
                .params
                .maturity,
        ),
    );
    radius_repo_market::RepoMarketClient::new(&f.e, &allowed).repay(&f.a, &f.a);
}

// 하위 마켓 입력이 기초 담보 또는 LV 지분의 실제 출처와 일치해야 한다.
#[test]
fn collateral_market_must_match_registered_share_provenance() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.collateral_market = Some(f.m.clone());
    assert!(factory.try_create_market(&request).is_err()); // 기초 SAC에는 하위 마켓 없음
    request.collateral = f.lv.clone();
    request.collateral_market = None;
    assert!(factory.try_create_market(&request).is_err());
    request.collateral_market = Some(f.router.clone());
    assert!(factory.try_create_market(&request).is_err());
    request.collateral_market = Some(f.m.clone());
    request.borrow_ltv = 9100;
    // 지분 담보의 사전 검사는 기초 SAC로 전달되어 Factory 재진입 없이 성공한다.
    request.designated_borrower = Some(f.a.clone());
    let (market, _) = factory.create_market(&request);
    assert_eq!(
        radius_repo_market::RepoMarketClient::new(&f.e, &market)
            .config()
            .params
            .collateral_market,
        Some(f.m.clone())
    );
}

// [전체 WASM: 만기 경계·상환] 만기 직전에는 상환 불가, 만기부터 제3자가 전액 상환하고 담보를 인출한다.
#[test]
fn maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled() {
    for delay in [0u64, 1, DAY] {
        let f = F::wasm();
        let mut terms = f.market().config().params;
        terms.apr = 1000; // 기본 시장과 다른 조건으로 별도 주소 생성
        let (market, lv) = f.create(&terms);
        LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
        let router = RepoRouterClient::new(&f.e, &f.router);
        router.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
        let open_cost = f.e.cost_estimate().resources();
        let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
        let due = m.position(&f.a).unwrap().due;
        let cash = token::Client::new(&f.e, &f.cash);
        let payer_before = cash.balance(&f.third);
        let borrower_before = cash.balance(&f.a);
        f.e.ledger().set_timestamp(terms.maturity - 1);
        assert!(!m.isMatured());
        assert_eq!(
            m.try_repay(&f.a, &f.third),
            Err(Ok(radius_repo_types::Error::NotMatured.into()))
        );
        assert_eq!(cash.balance(&f.third), payer_before);
        assert_eq!(m.position(&f.a).unwrap().due, due);

        f.e.ledger().set_timestamp(terms.maturity);
        assert!(m.isMatured());
        assert_eq!(m.debtOf(&f.a), due);
        f.e.ledger().set_timestamp(terms.maturity + delay);
        assert!(m.isMatured());
        assert_eq!(m.debtOf(&f.a), due); // 만기 이후 추가 이자를 붙이지 않는다.
        let before = (
            cash.balance(&lv),
            token::Client::new(&f.e, &f.coll).balance(&f.cv),
            m.position(&f.a),
        );
        assert_eq!(
            m.try_liquidate(&f.a, &f.b, &f.b, &due, &f.b),
            Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
        );
        assert_eq!(
            m.try_settle_exhausted(&f.a),
            Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
        );
        assert_eq!(
            m.try_liquidation_threshold(&f.a),
            Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
        );
        assert_eq!(
            (
                cash.balance(&lv),
                token::Client::new(&f.e, &f.coll).balance(&f.cv),
                m.position(&f.a)
            ),
            before
        );
        // 별도 만기 처리 계약이나 부도 선언 없이 제3자 지급으로 상환·담보 해제를 완료한다.
        m.repay(&f.a, &f.third);
        let repay_cost = f.e.cost_estimate().resources();
        assert_eq!(cash.balance(&f.third), payer_before - due);
        assert_eq!(cash.balance(&f.a), borrower_before);
        assert_eq!(m.debtOf(&f.a), 0);
        assert!(m.position(&f.a).is_none());
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
        router.withdraw(&f.a, &market, &10000);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
        std::println!("ALL_WASM_OPEN {:?}", open_cost);
        std::println!("ALL_WASM_REPAY {:?}", repay_cost);
    }
}

// [전체 WASM: 추가 차입 경계] 만기 직전 추가 차입은 허용하고 정확한 만기부터 거부하며 채무는 만기에 고정된다.
#[test]
fn additional_draw_closes_at_maturity_and_interest_stops_accruing() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let maturity = m.config().params.maturity;
    f.e.ledger().set_timestamp(maturity - 1);
    assert!(!m.isMatured());
    router.open(&f.a, &f.m, &0, &0, &1, &maturity);
    let position = m.position(&f.a).unwrap();
    assert_eq!(position.principal, 9001);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = (cash.balance(&f.a), cash.balance(&f.lv));
    for timestamp in [maturity, maturity + 1, maturity + 365 * DAY] {
        f.e.ledger().set_timestamp(timestamp);
        assert!(m.isMatured());
        assert_eq!(
            router.try_open(&f.a, &f.m, &0, &0, &1, &maturity),
            Err(Ok(radius_repo_types::Error::Maturity.into()))
        );
        assert_eq!(m.position(&f.a), Some(position.clone()));
        assert_eq!(m.debtOf(&f.a), position.due);
        assert_eq!((cash.balance(&f.a), cash.balance(&f.lv)), before);
    }
    m.repay(&f.a, &f.third);
    assert_eq!(m.debtOf(&f.a), 0);
    assert!(m.position(&f.a).is_none());
}

// [전체 WASM: 일수 기준] Config에서 읽은 360/365는 정책 변경 뒤에도 개시·만기 상환에 동일하게 적용한다.
#[test]
fn configured_day_basis_applies_to_open_and_maturity_repayment() {
    for basis in [360u32, 365] {
        let f = F::wasm();
        let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
        pc.set_lending_asset(
            &f.cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: basis,
            },
        );
        let mut terms = f.market().config().params;
        terms.apr = 1000;
        let (market, lv) = f.create(&terms);
        pc.set_lending_asset(
            &f.cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: if basis == 360 { 365 } else { 360 },
            },
        );
        LendingClient::new(&f.e, &lv).deposit(&200000, &f.b, &f.b, &f.b);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &market,
            &100000,
            &100000,
            &90000,
            &terms.maturity,
        );
        let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
        assert_eq!(m.config().params.year_basis_days, basis);
        assert_eq!(
            m.position(&f.a).unwrap().due,
            90000 + (270000 + basis as i128 - 1) / basis as i128
        );
        f.e.ledger().set_timestamp(1000 + 10 * DAY);
        let expected = m.position(&f.a).unwrap().due;
        let before = token::Client::new(&f.e, &f.cash).balance(&f.a);
        f.e.ledger().set_timestamp(m.config().params.maturity);
        m.repay(&f.a, &f.a);
        assert_eq!(
            before - token::Client::new(&f.e, &f.cash).balance(&f.a),
            expected
        );
    }
}

// [전체 WASM: 미래 청산 정책] 담보 부족은 진단만 하며 청산이나 채무 감액을 일으키지 않는다.
#[test]
fn collateral_deficit_preserves_debt_and_allows_full_maturity_repayment() {
    let f = F::wasm();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &2000);
    f.market().check_margin(&f.a);
    assert!(!f.market().check_position(&f.a));
    assert!(!f.market().isMatured());
    assert_eq!(
        f.market().try_liquidate(&f.a, &f.b, &f.b, &9090, &f.b),
        Err(Ok(radius_repo_types::Error::LiquidationNotSupported.into()))
    );
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert!(f.market().isMatured());
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
}

// [전체 WASM: 만기 조회] 포지션이 없어도 저장된 만기와 현재 원장 시각만으로 만기 여부를 판정한다.
#[test]
fn market_maturity_view_matches_terms_without_a_position() {
    let f = F::wasm();
    let market = f.market();
    let maturity = market.config().params.maturity;
    for (timestamp, expected) in [
        (maturity - 1, false),
        (maturity, true),
        (maturity + 1, true),
    ] {
        f.e.ledger().set_timestamp(timestamp);
        assert_eq!(market.isMatured(), expected);
        assert!(market.position(&f.a).is_none());
        assert_eq!(market.debtOf(&f.a), 0);
    }
}

// [전체 WASM] 지정 차입자는 생성 시 승인되어야 하며, 생성 후 철회해도 개시 시 재검사한다.
#[test]
fn designated_borrower_preflight_and_live_revocation() {
    let f = F::wasm();
    let mut params = f.market().config().params;
    params.designated_borrower = Some(f.a.clone());
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    sac.set_authorized(&f.a, &false);
    assert_eq!(
        factory.try_create_market(&radius_repo_types::MarketRequest::from(&params)),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            radius_repo_types::Error::Ineligible as u32
        )))
    );
    // 거부된 요청도 승인을 받은 뒤에는 정상 생성된다.
    sac.set_authorized(&f.a, &true);
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    // 예치를 먼저 완료해 토큰 전송이 아닌 Market의 자격 검사에서 철회를 확인한다.
    CollateralClient::new(&f.e, &f.cv).deposit(&10000);
    sac.set_authorized(&f.a, &false);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let before = token::Client::new(&f.e, &f.cash).balance(&lv);
    assert!(router
        .try_open(&f.a, &market, &0, &10000, &9000, &params.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&lv), before);
    // 미지정 생성은 차입자 사전 검사를 생략한다.
    params.designated_borrower = None;
    params.apr += 1;
    f.create(&params);
}

// [전체 WASM] 외부 KYC 기록은 생성·개시에 적용되지만 기존 채무 상환을 막지 않는다.
#[test]
fn kyc_preflight_revocation_and_repayment_exit() {
    let f = F::wasm();
    let id = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &id);
    let mut params = f.market().config().params;
    params.designated_borrower = Some(f.a.clone());
    kyc.revoke(&f.a, &f.coll);
    assert!(!kyc.is_address_whitelisted(&f.a, &f.coll));
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &params.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    kyc.set_approval(&f.a, &f.coll, &(f.e.ledger().timestamp() + 100));
    assert!(kyc.is_address_whitelisted(&f.a, &f.coll));
    f.create(&params);
    f.open();
    kyc.revoke(&f.a, &f.coll);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [전체 WASM] max_term 경계는 생성 시각 기준이며 설정 변경이 기존 만기를 바꾸지 않는다.
#[test]
fn max_term_creation_boundary_and_snapshot() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let old = f.market().config();
    pc.set_max_term(&100);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut req = radius_repo_types::MarketRequest::from(&old.params);
    let now = f.e.ledger().timestamp();
    req.maturity = now;
    assert!(factory.try_create_market(&req).is_err());
    req.maturity = now + 101;
    assert!(factory.try_create_market(&req).is_err());
    req.maturity = now + 100;
    let (m, lv) = factory.create_market(&req);
    let market = radius_repo_market::RepoMarketClient::new(&f.e, &m);
    assert_eq!(market.config().protocol_policy.max_term, 100);
    assert_eq!(
        radius_lending_vault::LendingVaultClient::new(&f.e, &lv).maturity(),
        now + 100
    );
    pc.set_max_term(&50);
    assert!(factory.try_create_market(&req).is_err());
    assert_eq!(market.config().params.maturity, now + 100);
    assert_eq!(f.market().config(), old);
}

// [전체 WASM] 만기 직전 예치는 허용하고 정확한 만기부터 deposit/mint를 거절한다. 환매는 유지한다.
#[test]
fn lending_deposit_maturity_boundary_preserves_exit() {
    let f = F::wasm();
    let c = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let maturity = f.market().config().params.maturity;
    f.e.ledger().set_timestamp(maturity - 1);
    assert!(!f.market().isMatured());
    c.deposit(&10, &f.b, &f.b, &f.b);
    c.mint(&10, &f.b, &f.b, &f.b);
    f.e.ledger().set_timestamp(maturity);
    assert!(f.market().isMatured());
    let before = (c.balance(&f.b), c.total_assets());
    assert_eq!(c.max_deposit(&f.b), 0);
    assert_eq!(c.max_mint(&f.b), 0);
    assert_eq!(
        c.try_deposit(&10, &f.b, &f.b, &f.b),
        Err(Ok(radius_lending_vault::Error::Matured.into()))
    );
    assert_eq!(
        c.try_mint(&10, &f.b, &f.b, &f.b),
        Err(Ok(radius_lending_vault::Error::Matured.into()))
    );
    assert_eq!((c.balance(&f.b), c.total_assets()), before);
    c.redeem(&10, &f.b, &f.b, &f.b);
    c.withdraw(&10, &f.b, &f.b, &f.b);
}

// [전체 WASM] 실패한 첫 개시는 차입자를 고정하지 않으며, 성공 뒤 상환해도 다른 차입자로 바뀌지 않는다.
#[test]
fn first_successful_borrower_is_sticky_and_failed_open_rolls_back() {
    let f = F::wasm();
    let m = f.market();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let maturity = m.config().params.maturity;
    assert_eq!(m.borrower(), None);
    assert!(router
        .try_open(&f.a, &f.m, &100, &100, &9000, &maturity)
        .is_err());
    assert_eq!(m.borrower(), None);
    assert_eq!(m.position(&f.a), None);
    // 다른 참여자의 실제 담보 볼트를 준비한다.
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let cv = vf.vault_address(&f.third, &f.coll);
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    sac.set_authorized(&cv, &true);
    vf.deploy(&f.third, &f.coll);
    sac.mint(&f.third, &10000);
    router.open(&f.third, &f.m, &10000, &10000, &9000, &maturity);
    assert_eq!(m.borrower(), Some(f.third.clone()));
    assert!(router
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.third, &f.third);
    assert_eq!(m.borrower(), Some(f.third.clone()));
    assert!(router
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
}

// [유형: 실제 WASM 생성 정책] 선택 LTV는 상한 이하, 첫 차입 비율은 1~10,000만 허용한다.
#[test]
fn selected_ltv_and_first_draw_creation_boundaries() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    for ltv in [0, 9201, 10001] {
        request.borrow_ltv = ltv;
        assert!(factory.try_create_market(&request).is_err());
    }
    request.borrow_ltv = 8000;
    for bps in [0, 10001] {
        request.min_first_draw_bps = bps;
        assert!(factory.try_create_market(&request).is_err());
    }
    for (ltv, bps) in [(8000, 1), (9200, 10000)] {
        request.borrow_ltv = ltv;
        request.min_first_draw_bps = bps;
        let (m, _) = factory.create_market(&request);
        let terms = radius_repo_market::RepoMarketClient::new(&f.e, &m)
            .config()
            .params;
        assert_eq!(terms.borrow_ltv, ltv);
        assert_eq!(terms.min_first_draw_bps, bps);
    }
}

// [유형: 실제 WASM 첫 차입] 현금 101의 50%는 올림한 51. 실패 시 담보·차입자 고정도 취소된다.
#[test]
fn first_draw_rounds_up_and_uses_cash_before_payout() {
    let f = F::wasm();
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.min_first_draw_bps = 5000;
    let (m, lv) = MarketFactoryClient::new(&f.e, &f.factory).create_market(&request);
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&lv, &true);
    let lending = LendingClient::new(&f.e, &lv);
    lending.deposit(&101, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let market = radius_repo_market::RepoMarketClient::new(&f.e, &m);
    assert!(router
        .try_open(&f.a, &m, &100, &100, &50, &request.maturity)
        .is_err());
    assert_eq!(market.borrower(), None);
    assert_eq!(market.position(&f.a), None);
    assert_eq!(lending.available_cash(), 101);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&m), 0);
    router.open(&f.a, &m, &100, &100, &51, &request.maturity);
    assert_eq!(market.borrower(), Some(f.a.clone()));
    assert_eq!(market.position(&f.a).unwrap().principal, 51);
    assert_eq!(lending.available_cash(), 50);
}

// [유형: 실제 WASM 생성 정책] APR 양수·상한·동일 지정 차입자 거부와 기존 조건 보존을 확인한다.
#[test]
fn creation_apr_limit_and_distinct_designated_borrower() {
    let f = F::wasm();
    let old = f.market().config();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&old.params);
    pc.set_max_apr(&600);
    for apr in [0, 601] {
        request.apr = apr;
        assert!(factory.try_create_market(&request).is_err());
    }
    request.apr = 600;
    request.designated_borrower = Some(f.b.clone());
    assert!(factory.try_create_market(&request).is_err());
    for borrower in [None, Some(f.a.clone())] {
        request.designated_borrower = borrower;
        let (m, _) = factory.create_market(&request);
        let config = radius_repo_market::RepoMarketClient::new(&f.e, &m).config();
        assert_eq!(config.params.apr, 600);
        assert_eq!(config.protocol_policy.max_apr, 600);
    }
    request.apr = 1;
    factory.create_market(&request);
    assert_eq!(f.market().config(), old);
}

// [유형: 실제 WASM Registry] 배포된 계약에서 읽은 출처·LV·만기·단계를 기록하고 중복을 거부한다.
#[test]
fn market_registry_records_and_revocation_preserves_existing_exit() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let record = registry.record(&f.m).unwrap();
    assert_eq!(record.factory, f.factory);
    assert_eq!(record.info.lending_vault, f.lv);
    assert_eq!(record.info.maturity, f.market().config().params.maturity);
    assert_eq!(record.info.depth, 1);
    assert_eq!(record.collateral_market, None);
    assert_eq!(factory.market_info(&f.m), Some(record.info.clone()));
    assert_eq!(registry.market_count(), 1);
    assert_eq!(
        registry.markets_slice(&0, &100),
        soroban_sdk::vec![&f.e, f.m.clone()]
    );
    assert!(registry.try_register(&f.factory, &f.m).is_err());
    f.open();
    registry.revoke_factory(&f.factory);
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.apr = 1100;
    assert!(factory.try_create_market(&request).is_err());
    assert!(registry.try_register(&f.factory, &f.m).is_err());
    assert_eq!(registry.market_count(), 1);
    assert_eq!(registry.record(&f.m), Some(record));
    // Factory 취소는 기존 채무의 상환·담보 반환·현금 환매를 막지 않는다.
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
    LendingClient::new(&f.e, &f.lv).withdraw(&100000, &f.b, &f.b, &f.b);
    registry.propose_factory(&f.factory);
    assert!(registry.try_accept_factory(&f.factory).is_err());
    f.e.ledger().set_timestamp(f.e.ledger().timestamp() + 60);
    registry.accept_factory(&f.factory);
    request.maturity = f.e.ledger().timestamp() + 30 * DAY;
    let (next, _) = factory.create_market(&request);
    assert!(registry.is_market(&next));
    assert_eq!(registry.market_count(), 2);
}

// [유형: 실제 WASM Registry] 하위 마켓의 공식 LV만 연결하며 호출 Factory 인증을 강제한다.
#[test]
fn market_registry_lower_provenance_and_factory_auth() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.collateral_market = Some(f.m.clone());
    params.borrow_ltv = 9100;
    let (upper, lv) = f.create(&params);
    let record = registry.record(&upper).unwrap();
    assert_eq!(record.info.depth, 2);
    assert_eq!(record.collateral_market, Some(f.m.clone()));
    assert_eq!(registry.share_market(&lv), Some(upper.clone()));
    assert_eq!(registry.market_at(&1), Some(upper));
    f.e.mock_auths(&[]);
    assert!(registry
        .try_register(&f.factory, &Address::generate(&f.e))
        .is_err());
    assert_eq!(registry.market_count(), 2);
}

// [유형: 등록 무결성] 승인된 Factory도 다른 Factory 출처·잘못된 LV 연결을 등록할 수 없다.
#[test]
fn market_registry_rejects_forged_factory_and_vault_links() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let mut config = f.market().config();
    config.market_factory = f.router.clone();
    let wrong_factory = f.e.register(MARKET, (config.clone(),));
    assert!(registry.try_register(&f.factory, &wrong_factory).is_err());
    config.market_factory = f.factory.clone();
    // 기존 LV는 원래 마켓을 가리키므로 새 마켓과의 연결 검사는 실패해야 한다.
    let wrong_vault = f.e.register(MARKET, (config,));
    assert!(registry.try_register(&f.factory, &wrong_vault).is_err());
    assert!(!registry.is_market(&wrong_factory));
    assert!(!registry.is_market(&wrong_vault));
    assert_eq!(registry.market_count(), 1);
}

// [유형: 재담보 생성 정책] 만기 일치·동일 대여 자산·엄격히 낮은 LTV를 각각 검사한다.
#[test]
fn rehypothecation_requires_equal_terms_and_strictly_lower_ltv() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let registry_address = factory.market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    let original = f.market().config().params;
    let mut req = radius_repo_types::MarketRequest::from(&original);
    req.collateral = f.lv.clone();
    req.collateral_market = Some(f.m.clone());
    req.borrow_ltv = 9100;
    for maturity in [original.maturity - 1, original.maturity + 1] {
        req.maturity = maturity;
        assert_eq!(
            factory.try_create_market(&req),
            Err(Ok(radius_repo_types::Error::Maturity.into()))
        );
    }
    req.maturity = original.maturity;
    for ltv in [9200, 9201] {
        req.borrow_ltv = ltv;
        assert!(factory.try_create_market(&req).is_err());
    }
    req.borrow_ltv = 9100;
    // 다른 SAC도 유효한 대여 자산으로 등록해 자산 미등록 오류와 구분한다.
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config).set_lending_asset(
        &f.coll,
        &radius_repo_types::LendingPolicy {
            min_debt: 10,
            day_count_basis: 360,
        },
    );
    req.asset = f.coll.clone();
    assert_eq!(
        factory.try_create_market(&req),
        Err(Ok(radius_repo_types::Error::InvalidConfig.into()))
    );
    assert_eq!(registry.market_count(), 1);
    req.asset = f.cash.clone();
    let (m, _) = factory.create_market(&req);
    let cfg = radius_repo_market::RepoMarketClient::new(&f.e, &m).config();
    assert_eq!(cfg.params.borrow_ltv, 9100);
    assert_eq!(cfg.params.maturity, original.maturity);
    assert_eq!(cfg.router, f.router);
    assert_eq!(registry.market_count(), 2);
}

// [유형: Registry 방어] Factory 검사를 우회해도 Router·자산·만기·LTV 불일치를 등록하지 못한다.
#[test]
fn registry_rechecks_lower_market_terms() {
    let f = F::wasm();
    let registry_address = MarketFactoryClient::new(&f.e, &f.factory).market_registry();
    let registry = radius_market_registry::MarketRegistryClient::new(&f.e, &registry_address);
    for case in 0..9 {
        let mut config = f.market().config();
        config.depth = 2;
        config.params.collateral = f.lv.clone();
        config.params.collateral_market = Some(f.m.clone());
        config.params.borrow_ltv = 9100;
        match case {
            0 => config.router = Address::generate(&f.e),
            1 => config.params.asset = f.coll.clone(),
            2 => config.params.maturity -= 1,
            3 => config.params.maturity += 1,
            4 => config.params.borrow_ltv = 9200,
            5 => config.params.borrow_ltv = 9201,
            _ => {}
        }
        let market = Address::generate(&f.e);
        let lv = Address::generate(&f.e);
        config.lending_vault = lv.clone();
        f.e.register_at(&market, MARKET, (config.clone(),));
        let mut lending_terms = radius_repo_types::LendingTerms {
            apr: config.params.apr,
            year_basis_days: config.params.year_basis_days,
            fee_bps: config.protocol_policy.fee_bps,
        };
        // 배포 연결은 같아도 지분 평가 조건이 다른 볼트는 등록하면 안 된다.
        match case {
            6 => lending_terms.apr += 1,
            7 => lending_terms.year_basis_days = 365,
            8 => lending_terms.fee_bps = 1000,
            _ => {}
        }
        f.e.register_at(
            &lv,
            LV,
            (
                config.params.lender.clone(),
                config.params.asset.clone(),
                market.clone(),
                f.factory.clone(),
                config.params.maturity,
                radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv).nav_policy(),
                lending_terms,
            ),
        );
        assert_eq!(
            registry.try_register(&f.factory, &market),
            Err(Ok(radius_market_registry::Error::InvalidConfig.into()))
        );
        assert_eq!(registry.record(&market), None);
        assert_eq!(registry.share_market(&lv), None);
        assert_eq!(registry.market_count(), 1);
    }
}

// 외부 피드 대역은 테스트에서만 현재 시각을 제공한다. 실제 어댑터에는 가격 쓰기 API가 없다.
#[soroban_sdk::contract]
struct NavFeedMock;
#[soroban_sdk::contractimpl]
impl NavFeedMock {
    pub fn base(e: Env) -> radius_price_feed_adapter::FeedAsset {
        radius_price_feed_adapter::FeedAsset::Other(soroban_sdk::Symbol::new(&e, "USD"))
    }
    pub fn decimals(_e: Env) -> u32 {
        8
    }
    pub fn lastprice(
        e: Env,
        _asset: radius_price_feed_adapter::FeedAsset,
    ) -> Option<radius_price_feed_adapter::PriceData> {
        if e.storage()
            .instance()
            .get::<_, bool>(&"missing")
            .unwrap_or(false)
        {
            return None;
        }
        Some(radius_price_feed_adapter::PriceData {
            price: e.storage().instance().get(&"price").unwrap_or(100_000_000),
            timestamp: e
                .storage()
                .instance()
                .get(&"time")
                .unwrap_or(e.ledger().timestamp()),
        })
    }
    pub fn set(e: Env, price: i128, time: u64, missing: bool) {
        e.storage().instance().set(&"price", &price);
        e.storage().instance().set(&"time", &time);
        e.storage().instance().set(&"missing", &missing);
    }
}

// [유형: 실제 WASM NAV 연동] 피드 최신성·하한을 모든 단계에 적용하고 출구는 차단하지 않는다.
#[test]
fn onchain_nav_feed_gates_all_rungs_and_preserves_repayment() {
    let f = F::wasm();
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let policy = lv.nav_policy();
    let adapter = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &policy.adapter);
    let feed = adapter.config().feed;
    let oracle = NavFeedMockClient::new(&f.e, &feed);
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.collateral_market = Some(f.m.clone());
    params.borrow_ltv = 9100;
    let (_, upper_lv) = f.create(&params);
    let upper = radius_lending_vault::LendingVaultClient::new(&f.e, &upper_lv);
    assert_eq!(upper.nav_policy(), policy);
    for (price, time, missing) in [
        (94_999_990, 1000, false),
        (100_000_000, 939, false),
        (100_000_000, 1001, false),
        (100_000_000, 1000, true),
    ] {
        oracle.set(&price, &time, &missing);
        for vault in [&lv, &upper] {
            let before = vault.total_supply();
            assert_eq!(vault.max_deposit(&f.b), 0);
            assert_eq!(vault.max_mint(&f.b), 0);
            assert!(vault.try_deposit(&10, &f.b, &f.b, &f.b).is_err());
            assert!(vault.try_mint(&10, &f.b, &f.b, &f.b).is_err());
            assert_eq!(vault.total_supply(), before);
        }
    }
    // floor와 최신성 경계는 포함하며, 외부 feed 대역을 통해 실제 어댑터가 조회한다.
    oracle.set(&95_000_000, &940, &false);
    upper.deposit(&100, &f.b, &f.b, &f.b);
    f.open();
    oracle.set(&0, &1000, &true);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    lv.withdraw(&1000, &f.b, &f.b, &f.b);
    upper.withdraw(&100, &f.b, &f.b, &f.b);
    assert_eq!(f.market().debtOf(&f.a), 0);
}

// [유형: NAV 정책 고정] 상위 단계는 최하단 정책을 상속하며 새 기초 시장만 변경된 정책을 받는다.
#[test]
fn nav_policy_snapshot_and_missing_configuration() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let old = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv).nav_policy();
    let mut changed = old.clone();
    changed.floor = 11_000_000;
    pc.set_nav_policy(&f.coll, &changed);
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.collateral_market = Some(f.m.clone());
    params.borrow_ltv = 9100;
    let (_, upper) = f.create(&params);
    assert_eq!(
        radius_lending_vault::LendingVaultClient::new(&f.e, &upper).nav_policy(),
        old
    );
    params.collateral = f.coll.clone();
    params.collateral_market = None;
    let (_, next) = f.create(&params);
    let next = radius_lending_vault::LendingVaultClient::new(&f.e, &next);
    assert_eq!(next.nav_policy(), changed);
    assert_eq!(next.max_deposit(&f.b), 0);
    let profile = pc.collateral_profile(&f.coll).unwrap();
    pc.remove_collateral(&f.coll);
    pc.set_collateral(&f.coll, &profile);
    pc.set_borrow_ltv(&f.coll, &1, &9200);
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
}

// [원금 하한] P2가 최소 채무에 도달해도 첫 지급 원금이 부족하면 전체 거래를 취소한다.
#[test]
fn first_draw_min_debt_uses_principal_not_interest() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 20,
            day_count_basis: 360,
        },
    );
    let params = f.market().config().params;
    let (market, lv) = f.create(&params);
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&lv, &true);
    LendingClient::new(&f.e, &lv).deposit(&100, &f.b, &f.b, &f.b);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let r = RepoRouterClient::new(&f.e, &f.router);
    // 현금 비율 하한은 1이며 P2=20. min_debt만이 원금 19를 거부하는 조건이다.
    assert!(r
        .try_open(&f.a, &market, &100, &100, &19, &params.maturity)
        .is_err());
    assert_eq!(m.position(&f.a), None);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    r.open(&f.a, &market, &100, &100, &20, &params.maturity);
    assert_eq!(m.debtOf(&f.a), 20);
    assert_eq!(m.position(&f.a).unwrap().due, 21);
}

// [추가 차입] 서로 다른 실행 시각의 가중합으로 한 번만 올림하며 최소 차입 기준은 재적용하지 않는다.
#[test]
fn additional_draw_weights_interest_and_reconciles_vault() {
    use radius_repo_router::BatchAction;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let m = f.market();
    let maturity = m.config().params.maturity;
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    r.open(&f.a, &f.m, &10000, &10000, &1000, &maturity);
    f.e.ledger().set_timestamp(1000 + 15 * DAY);
    // 최소 원금 10보다 작은 추가 차입도 허용하며 추가 담보 없이 기존 배정분을 사용한다.
    r.open(&f.a, &f.m, &0, &0, &9, &maturity);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, BatchAction::Open(f.m.clone(), 1, maturity)],
    );
    assert_eq!(m.position(&f.a).unwrap().principal, 1010);
    // 1000의 30일 이자 10 + 10의 15일 이자 0.05 → 전체 이자 올림 11.
    assert_eq!(m.debtOf(&f.a), 1015);
    assert_eq!(m.position(&f.a).unwrap().due, 1021);
    assert_eq!(lv.position_due(&f.a), 1021);
    assert_eq!(lv.available_cash(), 100000 - 1010);
    f.e.ledger().set_timestamp(m.config().params.maturity);
    m.repay(&f.a, &f.a);
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(lv.position_due(&f.a), 0);
    assert_eq!(lv.available_cash(), 100011);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [추가 차입 실패] 최종 LTV 초과·만기 도달은 기존 채무와 현금을 그대로 보존한다.
#[test]
fn additional_draw_failure_restores_existing_position() {
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let m = f.market();
    let maturity = m.config().params.maturity;
    r.open(&f.a, &f.m, &10000, &10000, &1000, &maturity);
    let before = m.position(&f.a);
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let cash = lv.available_cash();
    assert!(r.try_open(&f.a, &f.m, &0, &0, &9000, &maturity).is_err());
    assert_eq!(m.position(&f.a), before);
    assert_eq!(lv.position_due(&f.a), 1010);
    assert_eq!(lv.available_cash(), cash);
    // 별도 거래의 발행자 회수 후 추가 잠금 없는 차입도 실제 담보 부족을 검출한다.
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &9900);
    assert!(r.try_open(&f.a, &f.m, &0, &0, &1, &maturity).is_err());
    assert_eq!(m.position(&f.a), before);
    assert_eq!(lv.available_cash(), cash);
    f.e.ledger().set_timestamp(maturity);
    assert!(r.try_open(&f.a, &f.m, &0, &0, &1, &maturity).is_err());
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.a, &f.a);
    assert_eq!(lv.available_cash(), 100010);
}

// [본인 상환 승인] 다른 계정의 승인만으로는 차입자의 자금을 사용할 수 없다.
#[test]
fn repay_account_requires_own_authorization_and_uses_own_cash() {
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    let lender_before = cash.balance(&f.b);
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.a.clone()).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(f.market().try_repay(&f.a, &f.a).is_err());
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(cash.balance(&f.a), before);
    // 본인 승인 트리에 내부 정산·현금 전송까지 포함해야 성공한다.
    let transfer = MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (f.a.clone(), f.lv.clone(), 9090i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let settlement = MockAuthInvoke {
        contract: &f.lv,
        fn_name: "settle",
        args: (f.a.clone(), f.a.clone(), 9090i128, 0i128).into_val(&f.e),
        sub_invokes: &[transfer],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.a.clone()).into_val(&f.e),
            sub_invokes: &[settlement],
        },
    }]);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(cash.balance(&f.a), before - 9090);
    assert_eq!(cash.balance(&f.b), lender_before);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [대리 상환] 차입자 승인 없이 납부자 승인만으로 상환하며, 차입자 잔액은 그대로 둔다.
#[test]
fn third_party_repayment_requires_only_payer_authorization() {
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    let lender_before = cash.balance(&f.b);
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.b.clone()).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(f.market().try_repay(&f.a, &f.b).is_err());
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(cash.balance(&f.a), before);
    // 차입자가 자격을 잃고 신규 진입이 중지되어도 대리 상환은 가능하다.
    f.e.mock_all_auths();
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.a, &false);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.a, &false);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    // 납부자 승인 트리에 정산과 현금 전송을 포함한다. 차입자의 승인은 없다.
    let transfer = MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (f.b.clone(), f.lv.clone(), 9090i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let settlement = MockAuthInvoke {
        contract: &f.lv,
        fn_name: "settle",
        args: (f.a.clone(), f.b.clone(), 9090i128, 0i128).into_val(&f.e),
        sub_invokes: &[transfer],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.b.clone()).into_val(&f.e),
            sub_invokes: &[settlement],
        },
    }]);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.b);
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(cash.balance(&f.b), lender_before - 9090);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [만기 전액 상환] 만기 직전 거부, 만기 경계 전액 수납, 담보 해제와 중복 상환 거부를 확인한다.
#[test]
fn mature_full_repayment_unlocks_collateral() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let maturity = m.config().params.maturity;
    f.e.ledger().set_timestamp(maturity - 1);
    assert_eq!(
        m.try_repay(&f.a, &f.a),
        Err(Ok(radius_repo_types::Error::NotMatured.into()))
    );
    assert_eq!(m.debtOf(&f.a), 9090);
    assert_eq!(cv.allocation(&f.m), 10000);
    f.e.ledger().set_timestamp(maturity);
    let assets = lv.total_assets();
    let shares = lv.total_supply();
    assert_eq!(m.repay(&f.a, &f.a), 9090);
    assert!(m.position(&f.a).is_none());
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(lv.position_due(&f.a), 0);
    assert_eq!(lv.total_assets(), assets);
    assert_eq!(lv.total_supply(), shares);
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(
        radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv).unencumbered(),
        10000
    );
    assert!(m.try_repay(&f.a, &f.a).is_err());
}

// [전액 상환 실패] 현금 전송 실패 시 기존 원금·가중합·채무·담보 배정은 변하지 않는다.
#[test]
fn full_repayment_transfer_failure_rolls_back() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    f.e.ledger().set_timestamp(m.config().params.maturity);
    let position = m.position(&f.a);
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let cash = lv.available_cash();
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.a, &false);
    assert!(m.try_repay(&f.a, &f.a).is_err());
    assert_eq!(m.position(&f.a), position);
    assert_eq!(lv.position_due(&f.a), 9090);
    assert_eq!(lv.available_cash(), cash);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}

// [대리 상환 잔액 부족] 납부자 승인이 있어도 전액 송금에 실패하면 채무·담보는 유지된다.
#[test]
fn third_party_repayment_insufficient_funds_preserves_position() {
    let f = F::wasm();
    f.open();
    let payer = Address::generate(&f.e);
    let m = f.market();
    f.e.ledger().set_timestamp(m.config().params.maturity);
    let before = m.position(&f.a);
    let cash = token::Client::new(&f.e, &f.cash);
    let vault_cash = cash.balance(&f.lv);
    assert!(m.try_repay(&f.a, &payer).is_err());
    assert_eq!(m.position(&f.a), before);
    assert_eq!(cash.balance(&f.lv), vault_cash);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
}

// [출금 우회 차단] 소유자 서명만으로 CV에 직접 출금하면 Router 승인이 없어 실패한다.
#[test]
fn direct_cv_withdraw_cannot_bypass_router_health_check() {
    let f = F::wasm();
    let cv = CollateralClient::new(&f.e, &f.cv);
    cv.deposit(&100);
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.cv,
            fn_name: "withdraw",
            args: (10i128,).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(cv.try_withdraw(&10).is_err());
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 100);
    // Router의 계약 권한은 실제 호출로 충족하고, 소유자는 출금 트리만 승인한다.
    let inner = MockAuthInvoke {
        contract: &f.cv,
        fn_name: "withdraw",
        args: (10i128,).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "withdraw",
            args: (f.a.clone(), f.m.clone(), 10i128).into_val(&f.e),
            sub_invokes: &[inner],
        },
    }]);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 90);
}

// [최종 건강성] 자유 담보가 있어도 기존 채무가 담보 부족이면 출금 전체를 취소한다.
// 보충만 하는 거래는 여전히 부족하더라도 성공하고, 보충+출금은 강제 검사한다.
#[test]
fn unhealthy_withdraw_rolls_back_but_partial_top_up_succeeds() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralClient::new(&f.e, &f.cv);
    cv.deposit(&1000);
    // 기존 채무가 건전하면 자유 담보 출금은 허용한다.
    r.withdraw(&f.a, &f.m, &10);
    assert!(f.market().check_account_status(&f.a));
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &Some(radius_price_adapter::PriceData {
            price: 50_000_000,
            timestamp: 1000,
        }),
    );
    assert!(!f.market().check_account_status(&f.a));
    let before = token::Client::new(&f.e, &f.coll).balance(&f.a);
    assert_eq!(
        r.try_withdraw(&f.a, &f.m, &10),
        Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
    );
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), before);
    r.top_up(&f.a, &f.m, &100, &100);
    assert_eq!(cv.allocation(&f.m), 10100);
    assert!(!f.market().check_account_status(&f.a));
    let actions = soroban_sdk::vec![
        &f.e,
        Deposit(f.m.clone(), 100),
        Lock(f.m.clone(), 100),
        Withdraw(f.m.clone(), 10)
    ];
    assert!(r.try_batch(&f.a, &actions).is_err());
    assert_eq!(cv.allocation(&f.m), 10100);
}

// [가격 장애 예외] 가격이 없어도 담보 보충·전액 상환은 가능하고, 채무 소멸 후 출금도 가능하다.
#[test]
fn missing_price_allows_cures_and_debt_free_exit_but_blocks_live_withdraw() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &None,
    );
    r.top_up(&f.a, &f.m, &100, &100);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 100), Lock(f.m.clone(), 50)],
    );
    assert!(r.try_withdraw(&f.a, &f.m, &1).is_err());
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10200)],
    );
    assert!(f.market().check_account_status(&f.a));
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
}

// [공유 CV 검사] 요청에서 빠진 M2도 검사한다. M1 상환+출금 실패 시 M1 상환까지 복구한다.
// 상환만 요청하면 M2 가격 장애가 있어도 M1은 닫을 수 있다.
#[test]
fn omitted_shared_market_blocks_exit_and_rolls_back_repayment() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    f.open();
    let mut terms = f.market().config().params;
    terms.apr = 900;
    let (m2, lv2) = f.create(&terms);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(&f.a, &m2, &10000, &10000, &9000, &terms.maturity);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &None,
    );
    f.e.ledger().set_timestamp(terms.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    assert!(r
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)]
        )
        .is_err());
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
    r.batch(&f.a, &soroban_sdk::vec![&f.e, Repay(f.m.clone())]);
    assert!(f.market().position(&f.a).is_none());
    assert!(r.try_withdraw(&f.a, &f.m, &1).is_err());
    radius_repo_market::RepoMarketClient::new(&f.e, &m2).repay(&f.a, &f.a);
    r.withdraw(&f.a, &f.m, &20000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
}

// [상환 종료 이벤트] 실제 WASM 대리 상환에서 수납·해제 후 Repaid → PositionClosed 순서와 필드를 검증한다.
#[test]
fn full_repayment_emits_repaid_then_position_closed_once() {
    use soroban_sdk::events::Event;
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    let before = f.e.events().all().filter_by_contract(&f.m).events().len();
    assert_eq!(f.market().repay(&f.a, &f.b), 9090);
    let events = f.e.events().all().filter_by_contract(&f.m);
    let expected = [
        radius_repo_market::Repaid {
            holder: f.a.clone(),
            payer: f.b.clone(),
            amount: 9090,
        }
        .to_xdr(&f.e, &f.m),
        radius_repo_market::PositionClosed {
            account: f.a.clone(),
        }
        .to_xdr(&f.e, &f.m),
    ];
    assert_eq!(&events.events()[before..], &expected);
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    // 종료는 출금이 아니다. 담보 토큰은 CV 안에 그대로 남는다.
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    let committed = f.e.events().all();
    assert!(f.market().try_repay(&f.a, &f.b).is_err());
    assert_eq!(f.e.events().all(), committed);
}

// [현재 채무 조회] ACT/360·365의 현재 발생액, 만기 상한, 미차입·상환 후 0을 확인한다.
#[test]
fn debt_query_tracks_elapsed_interest_and_stops_at_maturity() {
    for basis in [360u32, 365] {
        let f = F::wasm();
        let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
        pc.set_lending_asset(
            &f.cash,
            &radius_repo_types::LendingPolicy {
                min_debt: 10,
                day_count_basis: basis,
            },
        );
        let terms = f.market().config().params;
        let (market, lv) = f.create(&terms);
        let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
        assert_eq!(m.debtOf(&f.a), 0);
        LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &market,
            &10000,
            &10000,
            &9000,
            &terms.maturity,
        );
        assert_eq!(m.debtOf(&f.a), 9000);
        let maturity_due = m.position(&f.a).unwrap().due;
        for days in [1u64, 15, 30, 100] {
            f.e.ledger().set_timestamp(1000 + days * DAY);
            let n = 9000i128 * 1200 * days.min(30) as i128;
            let d = 10000 * basis as i128;
            let expected = 9000 + (n + d - 1) / d;
            assert_eq!(m.debtOf(&f.a), expected);
            // 건전성 담보 기준과 LV 장부는 현재 발생액이 아니라 만기 약정액을 유지한다.
            assert_eq!(m.position(&f.a).unwrap().due, maturity_due);
            assert_eq!(
                radius_lending_vault::LendingVaultClient::new(&f.e, &lv).position_due(&f.a),
                maturity_due
            );
            if days < 30 {
                assert!(m.try_repay(&f.a, &f.a).is_err());
            }
        }
        assert_eq!(m.repay(&f.a, &f.a), maturity_due);
        assert_eq!(m.debtOf(&f.a), 0);
    }
}

// [수수료 정산] 이자에만 bps를 적용해 내림하며, 생성 당시 수령자·요율을 유지한다.
#[test]
fn maturity_fee_is_floored_paid_immediately_and_snapshotted() {
    use soroban_sdk::events::Event;
    for bps in [0u32, 1, 1000, 10000] {
        let f = F::wasm();
        let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
        pc.set_fee(&bps, &Some(f.third.clone()));
        let terms = f.market().config().params;
        let (market, lv) = f.create(&terms);
        let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
        LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.a,
            &market,
            &10000,
            &10000,
            &9000,
            &terms.maturity,
        );
        pc.set_fee(&5000, &Some(f.b.clone()));
        f.e.ledger().set_timestamp(terms.maturity);
        let cash = token::Client::new(&f.e, &f.cash);
        let payer_before = cash.balance(&f.a);
        let recipient_before = cash.balance(&f.third);
        let fee = 90i128 * bps as i128 / 10000;
        assert_eq!(m.repay(&f.a, &f.a), 9090);
        let events = f.e.events().all().filter_by_contract(&market);
        if fee > 0 {
            assert_eq!(
                events.events().last().unwrap(),
                &radius_repo_market::FeePaid {
                    recipient: f.third.clone(),
                    amount: fee
                }
                .to_xdr(&f.e, &market)
            );
            assert_eq!(events.events().len(), 3);
        } else {
            assert_eq!(events.events().len(), 2);
        }
        assert_eq!(cash.balance(&f.a), payer_before - 9090);
        assert_eq!(cash.balance(&f.third), recipient_before + fee);
        assert_eq!(cash.balance(&lv), 20090 - fee);
        assert_eq!(
            radius_lending_vault::LendingVaultClient::new(&f.e, &lv).position_due(&f.a),
            0
        );
        assert!(m.position(&f.a).is_none());
    }
}

// [수수료 보류] 수령자 전송이 실패해도 상환은 완료하고, 수수료는 LV에 따로 보류했다가 나중에 전송한다.
#[test]
fn fee_transfer_failure_defers_fee_without_blocking_repay() {
    use soroban_sdk::events::Event;
    let f = F::wasm();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let terms = f.market().config().params;
    let (market, lv) = f.create(&terms);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &9000,
        &terms.maturity,
    );
    f.e.ledger().set_timestamp(terms.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let sac = token::StellarAssetClient::new(&f.e, &f.cash);
    let (payer_before, lv_before, third_before) = (
        cash.balance(&f.a),
        cash.balance(&lv),
        cash.balance(&f.third),
    );
    sac.set_authorized(&f.third, &false);
    // 수령자가 동결돼도 상환·포지션 종료·담보 해제는 완료된다.
    assert_eq!(m.repay(&f.a, &f.a), 9090);
    assert_eq!(
        f.e.events()
            .all()
            .filter_by_contract(&market)
            .events()
            .last()
            .unwrap(),
        &radius_repo_market::FeeDeferred {
            recipient: f.third.clone(),
            amount: 9
        }
        .to_xdr(&f.e, &market)
    );
    assert!(m.position(&f.a).is_none());
    assert_eq!(v.position_due(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(cash.balance(&f.a), payer_before - 9090);
    // 수수료는 실제로 LV에 남지만 대여자 현금 장부에서는 빠져 있다.
    assert_eq!(cash.balance(&lv), lv_before + 9090);
    assert_eq!(cash.balance(&f.third), third_before);
    assert_eq!(v.deferred_fees(), 9);
    assert_eq!(v.available_cash(), lv_before + 9090 - 9);
    assert_eq!(v.total_assets(), lv_before + 9090 - 9);
    // 수령자가 계속 동결이면 수집은 실패하고 보류액은 유지된다.
    assert!(m.try_collect_fees().is_err());
    assert_eq!(v.deferred_fees(), 9);
    // 승인이 복구되면 누구나 수집을 호출해 고정 수령자에게 보낼 수 있다.
    sac.set_authorized(&f.third, &true);
    assert_eq!(m.collect_fees(), 9);
    assert_eq!(cash.balance(&f.third), third_before + 9);
    assert_eq!(cash.balance(&lv), lv_before + 9090 - 9);
    assert_eq!(v.deferred_fees(), 0);
    assert_eq!(m.collect_fees(), 0);
    // 대여자 출금 한도는 보류 수수료를 제외한 현금 기준이며, 가상 지분 때문에 최소 단위 1 이내로 내림된다.
    let lender_max = v.max_withdraw(&f.b);
    assert!(lender_max <= v.available_cash() && lender_max >= v.available_cash() - 1);
}

// [후속 실패 원자성] 상환 뒤 같은 배치의 출금이 실패하면 수수료·상환·종료 이벤트까지 취소한다.
#[test]
fn later_batch_failure_restores_fee_and_repayment() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let terms = f.market().config().params;
    let (market, lv) = f.create(&terms);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(&f.a, &market, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger().set_timestamp(terms.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = (
        cash.balance(&f.a),
        cash.balance(&lv),
        cash.balance(&f.third),
    );
    assert!(r
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(market.clone()), Withdraw(market.clone(), 10001)]
        )
        .is_err());
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(
        (
            cash.balance(&f.a),
            cash.balance(&lv),
            cash.balance(&f.third)
        ),
        before
    );
    assert_eq!(m.position(&f.a).unwrap().due, 9090);
    assert_eq!(
        CollateralClient::new(&f.e, &f.cv).allocation(&market),
        10000
    );
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    assert_eq!(v.position_due(&f.a), 9090);
    assert_eq!(v.deferred_fees(), 0);
    // Market 승인 없이는 수수료 지급·보류 수수료 수령을 호출할 수 없다.
    f.e.mock_auths(&[]);
    assert!(v.try_pay_fee(&f.third, &9).is_err());
    assert!(v.try_claim_deferred_fee(&f.third).is_err());
    assert_eq!(
        (
            cash.balance(&f.a),
            cash.balance(&lv),
            cash.balance(&f.third)
        ),
        before
    );
}

// 담보 가격만 변경한다. 가격 단위는 이 테스트 피드의 소수점 8자리다.
fn set_boundary_collateral_price(f: &F, price: i128) {
    MockFeedClient::new(&f.e, &feed_of(f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &Some(radius_price_adapter::PriceData {
            price,
            timestamp: f.e.ledger().timestamp(),
        }),
    );
}

// [출금 경계] 채무=인정액 및 초과는 전송까지 취소하고, 소수 단위만큼 여유가 있으면 출금한다.
#[test]
fn withdrawal_strict_ltv_boundary_and_fractional_headroom() {
    let f = F::oracle();
    set_boundary_collateral_price(&f, 101_000_000);
    let mut terms = f.market().config().params;
    terms.borrow_ltv = 9090;
    let (market, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv);
    r.open(&f.a, &market, &11000, &10000, &9000, &terms.maturity);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    assert_eq!(m.position(&f.a).unwrap().due, 9090);
    let token = token::Client::new(&f.e, &f.coll);
    let before = (token.balance(&f.a), token.balance(&f.cv), cv.unencumbered());
    for price in [100_000_000, 99_990_000] {
        set_boundary_collateral_price(&f, price);
        assert!(!m.check_account_status(&f.a));
        assert_eq!(
            r.try_withdraw(&f.a, &market, &10),
            Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
        );
        assert!(f.e.events().all().events().is_empty());
        assert_eq!(
            (token.balance(&f.a), token.balance(&f.cv), cv.unencumbered()),
            before
        );
        assert_eq!(cv.allocation(&market), 10000);
    }
    // 담보 가치 10001 × 90.9% = 9090.909 > 채무 9090.
    set_boundary_collateral_price(&f, 100_010_000);
    assert!(m.check_account_status(&f.a));
    r.withdraw(&f.a, &market, &10);
    assert_eq!(token.balance(&f.a), before.0 + 10);
    assert_eq!(cv.unencumbered(), before.2 - 10);
}

// [배치 경계 롤백] 다른 마켓의 동률 판정 실패가 앞선 상환·잠금 해제·출금·이벤트도 취소한다.
#[test]
fn equality_in_shared_market_rolls_back_repay_and_withdraw() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    set_boundary_collateral_price(&f, 101_000_000);
    f.open();
    let mut terms = f.market().config().params;
    terms.borrow_ltv = 9090;
    let (other, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(&f.a, &other, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger().set_timestamp(terms.maturity);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.cash.clone()),
        &Some(radius_price_adapter::PriceData {
            price: 100_000_000,
            timestamp: terms.maturity,
        }),
    );
    set_boundary_collateral_price(&f, 100_000_000);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv);
    let cash = token::Client::new(&f.e, &f.cash);
    let coll = token::Client::new(&f.e, &f.coll);
    let before = (
        cash.balance(&f.a),
        cash.balance(&f.lv),
        coll.balance(&f.a),
        coll.balance(&f.cv),
    );
    assert_eq!(
        r.try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)]
        ),
        Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
    );
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(
        (
            cash.balance(&f.a),
            cash.balance(&f.lv),
            coll.balance(&f.a),
            coll.balance(&f.cv)
        ),
        before
    );
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(cv.allocation(&other), 10000);
    assert_eq!(cv.unencumbered(), 0);
    // 동률을 벗어나면 같은 배치가 성공한다.
    set_boundary_collateral_price(&f, 100_010_000);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)],
    );
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(cv.allocation(&other), 10000);
}

#[path = "pricing_parity.rs"]
mod pricing_parity;

#[path = "redeem_acceptance.rs"]
mod redeem_acceptance;

#[path = "nav_governance.rs"]
mod nav_governance;

#[path = "registry_nav.rs"]
mod registry_nav;
