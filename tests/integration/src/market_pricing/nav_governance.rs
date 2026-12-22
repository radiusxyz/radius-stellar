//! 가격원 관리 계약과 실제 Market/LV WASM 연결 검증. 외부 피드·서명만 테스트 대역이다.
use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_nav_oracle::{Error as OracleError, NavOracleClient};
use radius_repo_market::RepoMarketClient;

// 관리자 전환은 기존 하위·상위 마켓 모두에 반영되고 불변 floor는 유지된다.
// 낮은 가격에서 예치·차입은 전체 취소되며, 승인된 정상 가격원으로 돌아오면 재개된다.
#[test]
fn wasm_source_switch_reaches_existing_markets_and_preserves_floor() {
    let f = F::managed_nav();
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let original = lv.nav_policy();
    let oracle = NavOracleClient::new(&f.e, &original.adapter);
    let initial = oracle.active_source();
    let mut terms = f.market().config().params;
    terms.collateral = f.lv.clone();
    terms.collateral_market = Some(f.m.clone());
    terms.grace_period = 0;
    terms.liquidation_ltv = 0;
    terms.lender = f.third.clone();
    terms.borrow_ltv = 9100;
    let (upper, upper_lv) = f.create(&terms);
    let upper_vault = LendingVaultClient::new(&f.e, &upper_lv);
    assert_eq!(upper_vault.nav_policy(), original);
    let feed = f.e.register(NavFeedMock, ());
    NavFeedMockClient::new(&f.e, &feed).set(&100_000_000, &1000, &false);
    let mut cfg = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &initial).config();
    cfg.feed = feed.clone();
    let source = f.e.register(NAV_ADAPTER, (cfg,));
    oracle.propose_source(&source);
    f.e.ledger().set_timestamp(1059);
    assert_eq!(
        oracle.try_approve_source(&source),
        Err(Ok(OracleError::NotReady.into()))
    );
    assert_eq!(oracle.active_source(), initial);
    f.e.ledger().set_timestamp(1060);
    oracle.approve_source(&source);
    assert_eq!(oracle.active_source(), initial);
    // 제안 시 정상이어도 승인된 가격원이 floor 아래로 내려가면 신규 진입을 거부한다.
    NavFeedMockClient::new(&f.e, &feed).set(&94_000_000, &1060, &false);
    oracle.set_active_source(&source);
    let cash = token::Client::new(&f.e, &f.cash);
    for (v, lender) in [(&f.lv, &f.b), (&upper_lv, &f.third)] {
        let c = LendingVaultClient::new(&f.e, v);
        let before = (
            cash.balance(lender),
            cash.balance(v),
            c.total_supply(),
            c.balance(lender),
        );
        assert!(c.try_deposit(&100, lender, lender, lender).is_err());
        assert_eq!(
            (
                cash.balance(lender),
                cash.balance(v),
                c.total_supply(),
                c.balance(lender)
            ),
            before
        );
        assert_eq!(c.nav_policy(), original);
    }
    let before = token::Client::new(&f.e, &f.coll).balance(&f.a);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &terms.maturity)
        .is_err());
    assert_eq!(f.market().position(&f.a), None);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), before);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    oracle.set_active_source(&initial);
    f.open();
    upper_vault.deposit(&20000, &f.third, &f.third, &f.third);
    f.share_vault(&f.b, &f.lv);
    oracle.set_active_source(&source);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(
            &f.b,
            &upper,
            &(10000 * SHARE_SCALE),
            &(10000 * SHARE_SCALE),
            &8000,
            &terms.maturity
        )
        .is_err());
    assert_eq!(RepoMarketClient::new(&f.e, &upper).position(&f.b), None);
    oracle.set_active_source(&initial);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &upper,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &terms.maturity,
    );
    // 가격원 장애라도 만기 전액 상환에는 NAV 조회를 요구하지 않는다.
    oracle.set_active_source(&source);
    NavFeedMockClient::new(&f.e, &feed).set(&0, &1060, &true);
    f.e.ledger().set_timestamp(terms.maturity);
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(lv.nav_policy(), original);
    assert_eq!(upper_vault.nav_policy(), original);
}

// 실제 WASM 관리 API는 무서명·잘못된 서명자를 거부하고, 현재 소유자만 변경할 수 있다.
#[test]
fn wasm_source_management_auth_and_ownership() {
    let f = F::managed_nav();
    let policy = LendingVaultClient::new(&f.e, &f.lv).nav_policy();
    let c = NavOracleClient::new(&f.e, &policy.adapter);
    let initial = c.active_source();
    let next = Address::generate(&f.e);
    f.e.mock_auths(&[]);
    assert!(c.try_set_active_source(&initial).is_err());
    assert!(c.try_transfer_ownership(&Some(next.clone())).is_err());
    assert_eq!(c.owner(), f.admin);
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &policy.adapter,
            fn_name: "transfer_ownership",
            args: (Some(next.clone()),).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.transfer_ownership(&Some(next.clone()));
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &policy.adapter,
            fn_name: "accept_ownership",
            args: ().into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(c.try_accept_ownership().is_err());
    assert_eq!(c.owner(), f.admin);
    f.e.mock_auths(&[MockAuth {
        address: &next,
        invoke: &MockAuthInvoke {
            contract: &policy.adapter,
            fn_name: "accept_ownership",
            args: ().into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    c.accept_ownership();
    assert_eq!(c.owner(), next);
    assert_eq!(c.pending_owner(), None);
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &MockAuthInvoke {
            contract: &policy.adapter,
            fn_name: "set_active_source",
            args: (initial.clone(),).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(c.try_set_active_source(&initial).is_err());
    f.e.mock_all_auths();
    assert_eq!(
        c.try_renounce_ownership(),
        Err(Ok(OracleError::RenounceDisabled.into()))
    );
}
