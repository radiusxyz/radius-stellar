//! Vault Connector 04·05 | 실제 WASM과 로컬 SAC에서 두 대여자의 담보 손실을 검증함
use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_repo_market::RepoMarketClient;

#[test]
fn clawback_protects_both_markets_until_free_is_exhausted() {
    // A와 B는 같은 보유자의 볼트를 공유하고 대여자는 서로 다름
    let f = F::wasm();
    let a = f.market();
    let mut terms = a.config().params;
    terms.lender = f.third.clone();
    let (market_b, lv_b) = f.create(&terms);
    let b = RepoMarketClient::new(&f.e, &market_b);
    LendingClient::new(&f.e, &lv_b).deposit(&1_000, &f.third, &f.third, &f.third);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let router = RepoRouterClient::new(&f.e, &f.router);
    router.open(&f.a, &f.m, &300, &100, &80, &terms.maturity);
    router.open(&f.a, &market_b, &0, &150, &120, &terms.maturity);
    let due_a = a.position(&f.a).unwrap().due;
    let due_b = b.position(&f.a).unwrap().due;
    assert_eq!((due_a, due_b), (81, 122));

    // 누적 회수 40, 50, 80을 한 볼트에서 재현함. 마지막 30만 A 12, B 18로 배분함
    for (loss, free, locked_a, locked_b, within_limit) in [
        (40, 10, 100, 150, true),
        (10, 0, 100, 150, true),
        (30, 0, 88, 132, false),
    ] {
        issuer.clawback(&f.cv, &loss);
        // 별도 동기화 전에도 실제 잔고로 차입 한도 92%를 검사함. 청산 검사는 아님
        assert_eq!(a.check_position(&f.a), within_limit);
        assert_eq!(b.check_position(&f.a), within_limit);
        assert_eq!(cv.sync_balance(), (0, loss));
        assert_eq!(cv.sync_balance(), (0, 0));
        assert_eq!(cv.unencumbered(), free);
        assert_eq!(cv.allocation(&f.m), locked_a);
        assert_eq!(cv.allocation(&market_b), locked_b);
        assert_eq!(cv.recorded_total(), free + locked_a + locked_b);
        assert_eq!(cv.total_assets(), cv.recorded_total());
        assert_eq!(a.position(&f.a).unwrap().due, due_a);
        assert_eq!(b.position(&f.a).unwrap().due, due_b);
    }

    // 만기에 A만 갚으면 손실 반영 후 남은 A 담보 88이 해제되고 B는 그대로 유지됨
    f.e.ledger().set_timestamp(terms.maturity);
    assert_eq!(a.repay(&f.a, &f.a), due_a);
    assert_eq!(cv.unencumbered(), 88);
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(cv.allocation(&market_b), 132);
    assert_eq!(b.position(&f.a).unwrap().due, due_b);
}

// 서로 다른 LLTV를 고정한 두 마켓을 한 번에 평가함. P2는 동일한 현금 단위로 비교함
#[test]
fn sync_and_assess_splits_only_excess_and_flags_only_b() {
    let f = F::wasm();
    let mut terms = f.market().config().params;
    terms.lender = f.third.clone();
    terms.liquidation_ltv = 9_230;
    let (b, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&1_000, &f.third, &f.third, &f.third);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    router.open(&f.a, &f.m, &300, &100, &80, &terms.maturity);
    router.open(&f.a, &b, &0, &150, &120, &terms.maturity);
    issuer.clawback(&f.cv, &80);
    f.e.mock_auths(&[]);
    let result = router.sync_and_assess(&f.a, &f.coll);
    assert_eq!(
        (result.shortfall, result.free_loss, result.allocation_loss),
        (80, 50, 30)
    );
    assert_eq!(result.markets.len(), 2);
    for (id, due, amount, ltv, limit, hit) in [
        (&f.m, 81, 88, 9205, 9500, false),
        (&b, 122, 132, 9243, 9230, true),
    ] {
        let risk = result.markets.get(id.clone()).unwrap().unwrap();
        assert_eq!(risk.due, due);
        assert_eq!(risk.collateral_value, amount);
        assert_eq!(risk.ltv_bps.unwrap().to_u128(), Some(ltv));
        assert_eq!(risk.lltv_bps, limit);
        assert_eq!(risk.liquidatable, hit);
        assert_eq!(cv.allocation(id), amount);
        let market = RepoMarketClient::new(&f.e, id);
        assert_eq!(market.position(&f.a).unwrap().due, due);
        assert!(!market.check_position(&f.a));
    }
    assert_eq!(cv.recorded_total(), 220);
    assert_eq!(cv.total_assets(), 220);
    let again = router.sync_and_assess(&f.a, &f.coll);
    assert_eq!(again.shortfall, 0);
    assert!(again.markets.is_empty());
    assert_eq!(router.assess_vault(&f.a, &f.coll), result.markets);
}

// 잔여 손실이 없으면 평가를 생략함. LLTV 동률·초과·전액 회수·상환 후 상태를 검증함
#[test]
fn free_only_loss_equality_excess_and_zero_collateral() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let maturity = f.market().config().params.maturity;
    // 원금 94 + 이자 1 = P2 95. 100까지 하락하면 LLTV 95%와 정확히 일치함
    router.open(&f.a, &f.m, &120, &110, &94, &maturity);
    for loss in [6, 4] {
        issuer.clawback(&f.cv, &loss);
        let report = router.sync_and_assess(&f.a, &f.coll);
        assert_eq!((report.free_loss, report.allocation_loss), (loss, 0));
        assert!(report.markets.is_empty());
    }
    for (loss, remaining, hit) in [(10, 100, false), (1, 99, true), (99, 0, true)] {
        issuer.clawback(&f.cv, &loss);
        let report = router.sync_and_assess(&f.a, &f.coll);
        let risk = report.markets.get(f.m.clone()).unwrap().unwrap();
        assert_eq!(risk.collateral_value, remaining);
        assert_eq!(risk.liquidatable, hit);
        assert_eq!(risk.ltv_bps.is_none(), remaining == 0);
    }
    f.e.ledger().set_timestamp(maturity);
    assert_eq!(f.market().repay(&f.a, &f.a), 95);
    assert!(!f.market().liquidation_status(&f.a).liquidatable);
    assert!(router.assess_vault(&f.a, &f.coll).is_empty());
}

// 가격 조회 실패는 미평가로 남김. 장부 반영을 취소하거나 정상으로 판정하면 안 됨
#[test]
fn unavailable_price_preserves_sync_and_can_be_retried() {
    let f = F::oracle();
    f.open();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let feed = MockFeedClient::new(&f.e, &feed_of(&f));
    let asset = radius_price_adapter::OracleAsset::Stellar(f.coll.clone());
    feed.set(&asset, &None);
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1_000);
    let report = router.sync_and_assess(&f.a, &f.coll);
    assert_eq!(report.markets.get(f.m.clone()), Some(None));
    assert_eq!(
        CollateralVaultClient::new(&f.e, &f.cv).recorded_total(),
        9_000
    );
    feed.set(
        &asset,
        &Some(radius_price_adapter::PriceData {
            price: 100_000_000,
            timestamp: 1000,
        }),
    );
    assert!(
        router
            .assess_vault(&f.a, &f.coll)
            .get(f.m.clone())
            .unwrap()
            .unwrap()
            .liquidatable
    );
}
