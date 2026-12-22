//! 실제 프로토콜 WASM으로 Ethereum의 현재 순채권 평가·NAV 진입 게이트·지분 정밀도를 검증한다.
//! 서명과 외부 NAV 피드만 SDK 대역을 사용하며, 공개 네트워크 검증은 아니다.
use super::*;
use radius_fixed_price_adapter::FixedPriceAdapterClient;
use radius_lending_vault::LendingVaultClient;
use radius_repo_market::RepoMarketClient;
use radius_repo_types::Error;

fn nav_config(f: &F) -> radius_price_feed_adapter::FeedConfig {
    let policy = LendingVaultClient::new(&f.e, &f.lv).nav_policy();
    radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &policy.adapter).config()
}

// [실제 WASM 최신성 상한] 72시간 설정과 정확한 경계는 허용하고, 1초 초과 관측은 거부한다.
#[test]
fn wasm_nav_max_age_upper_boundary() {
    let f = F::wasm();
    let mut config = nav_config(&f);
    config.max_age = 259200;
    NavFeedMockClient::new(&f.e, &config.feed).set(&100_000_000, &1000, &false);
    let address = f.e.register(NAV_ADAPTER, (config.clone(),));
    let c = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &address);
    assert_eq!(c.config(), config);
    f.e.ledger().set_timestamp(260200);
    assert_eq!(c.get_price(), 10_000_000);
    f.e.ledger().set_timestamp(260201);
    assert_eq!(
        c.try_get_price(),
        Err(Ok(radius_price_feed_adapter::Error::StalePrice.into()))
    );
}

// [실제 WASM 배포 거부] 최소값보다 짧은 59초는 생성자에서 InvalidConfig로 거부한다.
#[test]
#[should_panic(expected = "Error(Contract, #1)")]
fn wasm_nav_max_age_below_minimum_is_rejected() {
    let f = F::wasm();
    let mut config = nav_config(&f);
    config.max_age = 59;
    f.e.register(NAV_ADAPTER, (config,));
}

// [실제 WASM 배포 거부] 최대값보다 긴 72시간 1초도 생성자에서 거부한다.
#[test]
#[should_panic(expected = "Error(Contract, #1)")]
fn wasm_nav_max_age_above_maximum_is_rejected() {
    let f = F::wasm();
    let mut config = nav_config(&f);
    config.max_age = 259201;
    f.e.register(NAV_ADAPTER, (config,));
}

// [현재 순채권·기부 분리] 원금 9,000의 30일 이자 90에서 수수료 10%를 제외하고 지분을 평가한다.
// 중간에는 이자 45·수수료 4만 반영하며, 직접 기부 50,000은 가격과 환매 가능액을 바꾸지 않는다.
#[test]
fn wasm_lending_value_accrues_net_interest_and_excludes_donations_through_redemption() {
    let f = F::wasm();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.b.clone()));
    let terms = f.market().config().params;
    let (market, vault) = f.create(&terms);
    let m = RepoMarketClient::new(&f.e, &market);
    let lv = LendingVaultClient::new(&f.e, &vault);
    let cash = token::Client::new(&f.e, &f.cash);
    let adapter = FixedPriceAdapterClient::new(&f.e, &f.adapter);
    let shares = lv.deposit(&20000, &f.b, &f.b, &f.b);
    assert_eq!(shares, 20000 * SHARE_SCALE);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &9000,
        &terms.maturity,
    );
    assert_eq!(lv.terms().apr, 1200);
    assert_eq!(lv.terms().year_basis_days, 360);
    assert_eq!(lv.terms().fee_bps, 1000);
    assert_eq!(
        (lv.totalBorrows(), lv.accruedFees(), lv.total_assets()),
        (9000, 0, 20000)
    );
    assert_eq!(lv.outstanding(), 9090); // P2 정산 증빙은 현재 발생 채무와 별도로 유지한다.
    assert_eq!(adapter.quote(&vault, &f.cash, &shares), 20000);

    f.e.ledger().set_timestamp(1000 + 15 * DAY);
    assert_eq!(
        (lv.totalBorrows(), lv.accruedFees(), lv.total_assets()),
        (9045, 4, 20041)
    );
    // ERC-4626 가상 자산 1·가상 지분 10^6을 포함한 독립 정수 기대값이다.
    let expected_claim = shares * (20041 + 1) / (shares + SHARE_SCALE);
    assert_eq!(adapter.quote(&vault, &f.cash, &shares), expected_claim);
    let limits = (
        lv.available_cash(),
        lv.total_assets(),
        lv.convert_to_assets(&shares),
        lv.max_withdraw(&f.b),
        lv.max_redeem(&f.b),
        lv.max_deposit(&f.b),
        lv.max_mint(&f.b),
    );
    let actual_before = cash.balance(&vault);
    cash.transfer(&f.b, &vault, &50000);
    assert_eq!(cash.balance(&vault), actual_before + 50000);
    assert_eq!(
        (
            lv.available_cash(),
            lv.total_assets(),
            lv.convert_to_assets(&shares),
            lv.max_withdraw(&f.b),
            lv.max_redeem(&f.b),
            lv.max_deposit(&f.b),
            lv.max_mint(&f.b)
        ),
        limits
    );

    f.e.ledger().set_timestamp(terms.maturity);
    assert_eq!(
        (lv.totalBorrows(), lv.accruedFees(), lv.total_assets()),
        (9090, 9, 20081)
    );
    let lender_before = cash.balance(&f.b);
    let payer_before = cash.balance(&f.third);
    assert_eq!(m.repay(&f.a, &f.third), 9090);
    assert_eq!(cash.balance(&f.third), payer_before - 9090);
    assert_eq!(cash.balance(&f.b), lender_before + 9);
    assert_eq!(
        (lv.totalBorrows(), lv.accruedFees(), lv.outstanding()),
        (0, 0, 0)
    );
    assert_eq!(lv.position_due(&f.a), 0);
    assert_eq!(m.debtOf(&f.a), 0);
    assert!(m.position(&f.a).is_none());
    assert_eq!(lv.available_cash(), 20081);
    assert_eq!(lv.total_assets(), 20081);
    assert_eq!(cash.balance(&vault), 50000 + 20081);

    let expected_redeem = shares * (20081 + 1) / (shares + SHARE_SCALE);
    let preview = lv.preview_redeem(&shares);
    assert_eq!(preview, expected_redeem);
    assert_eq!(lv.max_redeem(&f.b), shares);
    assert_eq!(lv.redeem(&shares, &f.b, &f.b, &f.b), preview);
    assert_eq!(cash.balance(&f.b), lender_before + 9 + preview);
    assert_eq!(lv.balance(&f.b), 0);
    assert_eq!(lv.total_supply(), 0);
    assert_eq!(lv.available_cash(), 20081 - preview);
    // 회계상 반올림 잔액과 기부금을 구분한다. 기부금은 환매자가 가져가지 않는다.
    assert_eq!(cash.balance(&vault), 50000 + lv.available_cash());
}

// [모든 단계의 차입 NAV] 현금 공급 후 가격이 나빠져도 첫 차입·추가 차입을 막는다.
// 예치·잠금까지 수행한 실패 호출의 토큰·포지션·지분을 복원하고, 출구와 담보 보충은 유지한다.
#[test]
fn wasm_nav_gates_first_and_additional_draws_but_preserves_health_and_exits() {
    let f = F::wasm();
    f.open();
    let lower = f.market();
    let lower_lv = LendingVaultClient::new(&f.e, &f.lv);
    let policy = lower_lv.nav_policy();
    let feed = radius_price_feed_adapter::PriceFeedAdapterClient::new(&f.e, &policy.adapter)
        .config()
        .feed;
    let oracle = NavFeedMockClient::new(&f.e, &feed);
    let mut terms = lower.config().params;
    terms.collateral = f.lv.clone();
    terms.collateral_market = Some(f.m.clone());
    terms.grace_period = 0;
    terms.liquidation_ltv = 0;
    terms.lender = f.third.clone();
    terms.borrow_ltv = 9100;
    let (market, vault) = f.create(&terms);
    let upper = RepoMarketClient::new(&f.e, &market);
    let upper_lv = LendingVaultClient::new(&f.e, &vault);
    upper_lv.deposit(&20000, &f.third, &f.third, &f.third);
    assert_eq!(upper_lv.nav_policy(), policy);
    let share_vault = f.share_vault(&f.b, &f.lv);
    let base_cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv);
    let share_cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &share_vault);
    let cash = token::Client::new(&f.e, &f.cash);
    let collateral = token::Client::new(&f.e, &f.coll);
    let share_token = token::Client::new(&f.e, &f.lv);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let snapshot = || {
        (
            (
                cash.balance(&f.a),
                cash.balance(&f.b),
                cash.balance(&f.third),
                cash.balance(&f.lv),
                cash.balance(&vault),
            ),
            (lower.position(&f.a), upper.position(&f.b)),
            (
                collateral.balance(&f.a),
                collateral.balance(&f.cv),
                base_cv.allocation(&f.m),
                base_cv.unencumbered(),
            ),
            (
                share_token.balance(&f.b),
                share_token.balance(&share_vault),
                share_cv.allocation(&market),
                share_cv.unencumbered(),
            ),
            (
                lower_lv.total_supply(),
                upper_lv.total_supply(),
                lower_lv.available_cash(),
                upper_lv.available_cash(),
            ),
        )
    };
    for (price, timestamp, missing) in [
        (100_000_000, 939, false),  // 최대 경과 60초를 1초 초과
        (100_000_000, 1001, false), // 미래 관측 시각
        (100_000_000, 1000, true),  // 피드 데이터 없음
        (0, 1000, false),
        (-1, 1000, false),
        (94_999_990, 1000, false), // USD 0.95 하한 미달
    ] {
        oracle.set(&price, &timestamp, &missing);
        assert!(!lower.navAboveFloor());
        assert!(!upper.navAboveFloor());
        let before = snapshot();
        assert_eq!(
            router.try_open(
                &f.b,
                &market,
                &(10000 * SHARE_SCALE),
                &(10000 * SHARE_SCALE),
                &8000,
                &terms.maturity
            ),
            Err(Ok(Error::NavUnavailable.into()))
        );
        assert_eq!(snapshot(), before);
        assert_eq!(upper.borrower(), None);
        assert_eq!(
            router.try_open(&f.a, &f.m, &10, &10, &1, &terms.maturity),
            Err(Ok(Error::NavUnavailable.into()))
        );
        assert_eq!(snapshot(), before);
    }
    // floor와 관측 경과 60초의 정확한 경계는 둘 다 포함한다.
    oracle.set(&95_000_000, &940, &false);
    assert!(lower.navAboveFloor());
    assert!(upper.navAboveFloor());
    router.open(
        &f.b,
        &market,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &terms.maturity,
    );
    router.open(&f.a, &f.m, &10, &10, &1, &terms.maturity);
    assert_eq!(lower.position(&f.a).unwrap().principal, 9001);
    assert_eq!(upper.position(&f.b).unwrap().principal, 8000);

    oracle.set(&0, &1000, &true);
    let adapter = FixedPriceAdapterClient::new(&f.e, &f.adapter);
    assert_eq!(adapter.quote(&f.coll, &f.cash, &100), 100);
    assert!(adapter.quote(&f.lv, &f.cash, &(10000 * SHARE_SCALE)) > 0);
    assert!(lower.check_account_status(&f.a));
    assert!(upper.check_account_status(&f.b));
    router.top_up(&f.a, &f.m, &200, &100);
    router.withdraw(&f.a, &f.m, &100);
    router.top_up(&f.b, &market, &(200 * SHARE_SCALE), &(100 * SHARE_SCALE));
    router.withdraw(&f.b, &market, &(100 * SHARE_SCALE));
    f.e.ledger().set_timestamp(terms.maturity);
    upper.repay(&f.b, &f.third);
    lower.repay(&f.a, &f.third);
    let free_base = base_cv.unencumbered();
    let free_shares = share_cv.unencumbered();
    router.withdraw(&f.a, &f.m, &free_base);
    router.withdraw(&f.b, &market, &free_shares);
    assert_eq!(collateral.balance(&f.cv), 0);
    assert_eq!(share_token.balance(&share_vault), 0);
    assert_eq!(lower.debtOf(&f.a), 0);
    assert_eq!(upper.debtOf(&f.b), 0);
}

// [지분 13자리·산술 경계] 중간 곱이 i128을 넘어도 최종 금액이 들어가면 성공하고 최종 초과만 거부한다.
#[test]
fn wasm_share_precision_handles_large_quotes_and_conservative_inverse_rounding() {
    let f = F::wasm();
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let adapter = FixedPriceAdapterClient::new(&f.e, &f.adapter);
    assert_eq!(token::Client::new(&f.e, &f.cash).decimals(), 7);
    assert_eq!(token::Client::new(&f.e, &f.lv).decimals(), 13);
    assert_eq!(lv.total_supply(), 100000 * SHARE_SCALE);
    for shares in [
        0,
        1,
        SHARE_SCALE - 1,
        SHARE_SCALE,
        SHARE_SCALE + 1,
        i128::MAX,
    ] {
        assert_eq!(adapter.quote(&f.lv, &f.cash, &shares), shares / SHARE_SCALE);
    }
    assert_eq!(
        adapter.try_amount_for_value(&f.lv, &f.cash, &i128::MAX),
        Err(Ok(radius_lending_vault::Error::Overflow.into()))
    );
    // 실제 이자가 발생해 1:1이 아닌 지분 비율에서도 역환산은 지급 가치를 넘지 않는다.
    f.open();
    f.e.ledger().set_timestamp(1000 + 15 * DAY);
    assert_eq!(lv.total_assets(), 100045);
    assert_eq!(adapter.quote(&f.lv, &f.cash, &1), 0);
    for value in [0, 1, 2, 17, 100, 999] {
        let shares = adapter.amount_for_value(&f.lv, &f.cash, &value);
        assert!(adapter.quote(&f.lv, &f.cash, &shares) <= value);
        assert_eq!(
            shares,
            value * (100000 * SHARE_SCALE + SHARE_SCALE) / (100045 + 1)
        );
    }
}
