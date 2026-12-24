//! 같은 담보와 채무에서 NAV 하한과 담보 평가 방식만 바꿔 비교함
use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_nav_oracle::NavOracleClient;
use radius_price_adapter::{OracleAsset, PriceData};
use radius_repo_market::RepoMarketClient;

const UNIT: i128 = 10_000_000;
const DUE: i128 = 80_011_109;

// Testnet 모의 마켓 A의 원금 8, 담보 10, 연 5%, 개설 시 남은 86,382초를 재현함
fn compare(f: &F, dynamic: bool, set_nav: impl Fn(i128)) {
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    let coll = token::StellarAssetClient::new(&f.e, &f.coll);
    cash.mint(&f.b, &(10 * UNIT));
    cash.mint(&f.third, &(10 * UNIT));
    coll.mint(&f.a, &(10 * UNIT));
    let mut terms = f.market().config().params;
    terms.maturity = f.e.ledger().timestamp() + 86_382;
    terms.apr = 500;
    let (market, vault) = f.create(&terms);
    let m = RepoMarketClient::new(&f.e, &market);
    let lv = LendingVaultClient::new(&f.e, &vault);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let mut req = request(f, &f.third);
    req.max_cash = DUE;
    let set = |price| {
        set_nav(price);
        if dynamic {
            // 테스트용 두 피드에 같은 USD 관측값을 입력함. 현금은 1 USD로 유지함
            MockFeedClient::new(&f.e, &feed_of(f)).set(
                &OracleAsset::Stellar(f.coll.clone()),
                &Some(PriceData {
                    price: price * 10,
                    timestamp: f.e.ledger().timestamp(),
                }),
            );
        }
    };
    set(UNIT);
    lv.deposit(&(10 * UNIT), &f.b, &f.b, &f.b);
    // 유동성이 공급된 뒤 하한을 밑돌면 최초 차입도 거절하고 담보 예치를 원복함
    set(9_000_000);
    let balance = token::Client::new(&f.e, &f.coll).balance(&f.a);
    assert_eq!(
        router.try_open(
            &f.a,
            &market,
            &(10 * UNIT),
            &(10 * UNIT),
            &(8 * UNIT),
            &terms.maturity,
        ),
        Err(Ok(Error::NavUnavailable.into()))
    );
    assert!(m.position(&f.a).is_none());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), balance);
    set(UNIT);
    router.open(
        &f.a,
        &market,
        &(10 * UNIT),
        &(10 * UNIT),
        &(8 * UNIT),
        &terms.maturity,
    );
    for price in [UNIT, 9_500_000, 9_000_000, 8_300_000] {
        set(price);
        assert_eq!(m.navAboveFloor(), price >= 9_500_000);
        assert_eq!(lv.max_deposit(&f.b) > 0, price >= 9_500_000);
        let status = m.liquidation_status(&f.a);
        assert_eq!(status.due, DUE);
        assert_eq!(
            status.collateral_value,
            10 * if dynamic { price } else { UNIT }
        );
        assert_eq!(status.liquidatable, dynamic && price == 8_300_000);
        if !status.liquidatable {
            assert_eq!(
                router.try_preview_liquidation(&market, &req),
                Err(Ok(Error::NotLiquidatable.into()))
            );
        }
        if price < 9_500_000 {
            assert!(lv.try_deposit(&10, &f.b, &f.b, &f.b).is_err());
            assert_eq!(
                router.try_open(&f.a, &market, &0, &0, &1, &terms.maturity),
                Err(Ok(Error::NavUnavailable.into()))
            );
            assert_eq!(m.liquidation_status(&f.a), status);
        }
    }
    // 가격 변경만으로 정산되지는 않음. 동적 평가에서 청산을 별도로 실행함
    assert_eq!(m.position(&f.a).unwrap().due, DUE);
    if dynamic {
        let quote = router.preview_liquidation(&market, &req);
        assert_eq!(quote.trigger, Trigger::Margin);
        assert_eq!((quote.cash, quote.seized), (DUE, 98_366_251));
        assert_eq!(router.liquidate(&market, &req), quote);
        assert!(m.position(&f.a).is_none());
    }
    set(UNIT);
    assert!(m.navAboveFloor());
    lv.deposit(&10, &f.b, &f.b, &f.b);
}

fn run_shock(dynamic: bool) {
    let f = F::setup_with_nav(true, dynamic, true);
    let policy = LendingVaultClient::new(&f.e, &f.lv).nav_policy();
    let source = NavOracleClient::new(&f.e, &policy.adapter).active_source();
    let feed = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &source)
        .config()
        .feed;
    let nav = NavFeedMockClient::new(&f.e, &feed);
    compare(&f, dynamic, |p| {
        nav.set(&(p * 10), &f.e.ledger().timestamp(), &false)
    });
}

#[test]
fn fixed_quote_blocks_entry_without_repricing() {
    run_shock(false);
    // 기본 통합 빌드에 포함되지 않는 Standalone용 WASM이 지정되면 같은 검사를 한 번 더 수행함
    if let Some(path) = std::env::var_os("LOCAL_NAV_TEST_WASM") {
        standalone_local_nav_wasm_set_price(&std::fs::read(path).expect("read LocalNav WASM"));
    }
}

#[test]
fn dynamic_quote_reprices_and_allows_margin_settlement() {
    run_shock(true);
}

fn standalone_local_nav_wasm_set_price(wasm: &[u8]) {
    let f = F::managed_nav();
    let policy = LendingVaultClient::new(&f.e, &f.lv).nav_policy();
    let oracle = NavOracleClient::new(&f.e, &policy.adapter);
    let source = f.e.register(wasm, (f.admin.clone(), f.coll.clone()));
    oracle.propose_source(&source);
    f.e.ledger().set_timestamp(f.e.ledger().timestamp() + 60);
    oracle.approve_source(&source);
    oracle.set_active_source(&source);
    compare(&f, false, |price| {
        f.e.invoke_contract::<()>(
            &source,
            &soroban_sdk::Symbol::new(&f.e, "set_price"),
            (price,).into_val(&f.e),
        );
        assert_eq!(oracle.get_price(), price);
    });
}

// 두 가격원이 독립적인 경우 NAV 장애와 실제 환산 가격 장애를 구분함
#[test]
fn missing_nav_and_missing_valuation_have_different_effects() {
    let f = F::oracle();
    f.open();
    let m = f.market();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let req = request(&f, &f.third);
    let policy = LendingVaultClient::new(&f.e, &f.lv).nav_policy();
    let nav = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &policy.adapter)
        .config()
        .feed;
    NavFeedMockClient::new(&f.e, &nav).set(&0, &1000, &true);
    assert!(!m.navAboveFloor());
    assert_eq!(
        router.try_open(&f.a, &f.m, &0, &0, &1, &m.config().params.maturity),
        Err(Ok(Error::NavUnavailable.into()))
    );
    let feed = MockFeedClient::new(&f.e, &feed_of(&f));
    let key = OracleAsset::Stellar(f.coll.clone());
    feed.set(
        &key,
        &Some(PriceData {
            price: 83_000_000,
            timestamp: 1000,
        }),
    );
    assert_eq!(
        router.preview_liquidation(&f.m, &req).trigger,
        Trigger::Margin
    );
    // 현재 조합에서는 담보 가격까지 사라지면 청산에 필요한 수량을 계산할 수 없음
    feed.set(&key, &None);
    assert!(router.try_preview_liquidation(&f.m, &req).is_err());
    assert!(router.try_liquidate(&f.m, &req).is_err());
    assert_eq!(m.position(&f.a).unwrap().due, 9090);
    router.top_up(&f.a, &f.m, &100, &100);
    f.e.ledger().set_timestamp(m.config().params.maturity);
    assert_eq!(m.repay(&f.a, &f.a), 9090);
    router.withdraw(&f.a, &f.m, &10_100);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
}
