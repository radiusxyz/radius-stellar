//! Vault Connector 06·07·08 | 실제 프로토콜 WASM, 로컬 발행자와 테스트 SAC
use super::*;
use radius_collateral_vault::CollateralVaultClient;

// 06. 10개 마켓의 담보를 같은 볼트에 잠그고 열한 번째 개설 실패와 평가 누락 여부를 검사함
#[test]
fn ten_active_markets_are_assessed_and_an_eleventh_cannot_lock() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let mut terms = f.market().config().params;
    cv.deposit(&1_100);
    for i in 0..11 {
        let market = if i == 0 {
            f.m.clone()
        } else {
            terms.apr += 1;
            let (id, lv) = f.create(&terms);
            LendingClient::new(&f.e, &lv).deposit(&1_000, &f.b, &f.b, &f.b);
            id
        };
        if i == 10 {
            assert!(router
                .try_open(&f.a, &market, &0, &100, &80, &terms.maturity)
                .is_err());
            assert_eq!(cv.allocation(&market), 0);
            assert!(radius_repo_market::RepoMarketClient::new(&f.e, &market)
                .position(&f.a)
                .is_none());
        } else {
            router.open(&f.a, &market, &0, &100, &80, &terms.maturity);
        }
    }
    assert_eq!(cv.allocations().len(), 10);
    assert_eq!(cv.unencumbered(), 100);
    assert_eq!(cv.total_assets(), 1_100);
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &200);
    let report = router.sync_and_assess(&f.a, &f.coll);
    assert_eq!((report.free_loss, report.allocation_loss), (100, 100));
    assert_eq!(report.markets.len(), 10);
    for a in cv.allocations() {
        assert_eq!(a.amount, 90);
        let status = report.markets.get(a.market).unwrap().unwrap();
        assert_eq!(status.collateral_value, 90);
        assert!(!status.liquidatable);
    }
}

// 07. SDK로 호출자만 A 마켓으로 설정함. 실제 청산 거래를 만들지 않고 볼트의 압류 권한을 검증함
#[test]
fn vault_seize_requires_own_market_and_honors_exact_limit() {
    let f = F::wasm();
    let mut terms = f.market().config().params;
    terms.lender = f.third.clone();
    let (b, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&1_000, &f.third, &f.third, &f.third);
    let router = RepoRouterClient::new(&f.e, &f.router);
    router.open(&f.a, &f.m, &300, &100, &80, &terms.maturity);
    router.open(&f.a, &b, &0, &150, &120, &terms.maturity);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let sac = token::Client::new(&f.e, &f.coll);
    let before = sac.balance(&f.b);
    f.e.mock_auths(&[]);
    assert!(cv.try_seize(&f.m, &f.b, &1).is_err());
    f.e.as_contract(&f.m, || {
        assert!(cv.try_seize(&b, &f.b, &1).is_err());
        assert!(cv.try_seize(&f.m, &f.b, &101).is_err());
        cv.seize(&f.m, &f.b, &100);
        assert!(cv.try_seize(&f.m, &f.b, &1).is_err());
    });
    assert_eq!(sac.balance(&f.b), before + 100);
    assert_eq!(cv.total_assets(), 200);
    assert_eq!(cv.unencumbered(), 50);
    assert_eq!(cv.allocations().len(), 1);
    assert_eq!(cv.allocation(&b), 150);
}

// 08. 동결 중 만기 상환과 잠금 해제는 허용하되 SAC 전송은 복원 후에만 가능함
#[test]
fn vault_freeze_blocks_withdrawal_but_not_repayment() {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let mut terms = f.market().config().params;
    terms.lender = f.third.clone();
    let (b, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&1_000, &f.third, &f.third, &f.third);
    router.open(&f.a, &f.m, &300, &100, &80, &terms.maturity);
    router.open(&f.a, &b, &0, &150, &120, &terms.maturity);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let sac = token::Client::new(&f.e, &f.coll);
    let before = sac.balance(&f.a);
    issuer.set_authorized(&f.cv, &false);
    assert!(issuer.authorized(&f.a));
    f.e.ledger().set_timestamp(terms.maturity);
    f.market().repay(&f.a, &f.a);
    assert!(router.try_withdraw(&f.a, &f.m, &150).is_err());
    assert_eq!(cv.unencumbered(), 150);
    assert_eq!(cv.total_assets(), 300);
    assert_eq!(sac.balance(&f.a), before);
    issuer.set_authorized(&f.cv, &true);
    router.withdraw(&f.a, &f.m, &150);
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(cv.allocation(&b), 150);
    assert_eq!(cv.total_assets(), 150);
    assert_eq!(sac.balance(&f.a), before + 150);
}
