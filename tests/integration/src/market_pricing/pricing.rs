//! 가격 환산, 오라클·NAV 정책 및 이자 계산의 경계값을 검증함

use super::*;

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
    params.grace_period = 0;
    params.liquidation_ltv = 0;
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
    params.grace_period = 0;
    params.liquidation_ltv = 0;
    params.borrow_ltv = 9100;
    let (_, upper) = f.create(&params);
    assert_eq!(
        radius_lending_vault::LendingVaultClient::new(&f.e, &upper).nav_policy(),
        old
    );
    params.collateral = f.coll.clone();
    params.collateral_market = None;
    params.grace_period = DAY;
    params.liquidation_ltv = 9500;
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

#[test]
fn margin_uses_unrounded_price_ratio() {
    use radius_price_adapter::{OracleAsset, PriceData};
    let f = F::oracle();
    f.open();
    let feed = MockFeedClient::new(&f.e, &feed_of(&f));
    for (price, below) in [(95_685_000, false), (95_684_000, true)] {
        feed.set(
            &OracleAsset::Stellar(f.coll.clone()),
            &Some(PriceData {
                price,
                timestamp: f.e.ledger().timestamp(),
            }),
        );
        let status = f.market().liquidation_status(&f.a);
        assert_eq!(status.due, 9090);
        assert_eq!(status.collateral_value, 9568);
        assert_eq!(status.liquidatable, below);
        let health = f.market().position_health(&f.a);
        assert_eq!(health.status, status);
        assert_eq!(health.borrow_ltv, 9200);
        assert!(!health.below_borrow_limit);
        let tenths = price / 1000;
        assert_eq!(
            health.borrow_health_bps.unwrap().to_u128(),
            Some((tenths * 9200 / 90900) as u128)
        );
        assert_eq!(
            health.liquidation_health_bps.unwrap().to_u128(),
            Some((tenths * 9500 / 90900) as u128)
        );
    }
}

// 지분 발행량 100,000, 하위 현금 91,000. 채권 9,000 중 담보로 회수 가능한 부분만 평가함
#[test]
fn pledged_shares_limit_receivables_to_lower_collateral() {
    let f = F::wasm();
    f.open();
    let mut terms = f.market().config().params;
    terms.collateral = f.lv.clone();
    terms.collateral_market = Some(f.m.clone());
    terms.grace_period = 0;
    terms.liquidation_ltv = 0;
    terms.lender = f.third.clone();
    terms.borrow_ltv = 9100;
    let (market, vault) = f.create(&terms);
    LendingClient::new(&f.e, &vault).deposit(&20000, &f.third, &f.third, &f.third);
    f.share_vault(&f.b, &f.lv);
    let shares = 10000 * SHARE_SCALE;
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &market,
        &shares,
        &shares,
        &8900,
        &terms.maturity,
    );
    let upper = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let initial = upper.liquidation_status(&f.b);
    assert_eq!(initial.collateral_value, 10000);
    assert!(!initial.liquidatable);
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &9000);
    let after = upper.liquidation_status(&f.b);
    assert_eq!(after.collateral_value, 9200);
    assert!(after.liquidatable);
    assert!(!upper.check_position(&f.b));
    assert_eq!(after.due, initial.due);
}
