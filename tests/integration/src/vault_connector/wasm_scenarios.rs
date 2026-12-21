//! [유형: 전체 WASM 통합] 공용 계약과 Factory가 배포하는 계약을 모두 실제 WASM으로 실행한다.
//! SAC는 SDK의 내장 테스트 자산이며, 서명과 시간은 로컬 테스트 원장에서 구성한다.
//! 따라서 공개 Testnet 거래·실제 지갑 서명·발행자 승인을 검증한 결과는 아니다.
//! 실행 명령은 make test-wasm

use super::*;
use crate::test::snapshot::snapshot;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::LendingVaultClient;

mod scenarios {
    use super::*;

    // [유형: 전체 WASM·3단계 재담보]
    // 검증 대상: 위 단계는 하위 대여 볼트 지분만 보유하고 WTGXX 역할의 테스트 SAC는 최하단에 유지됨
    // 사전 조건: 기초 마켓과 두 단계의 지분 담보·대여 현금을 모두 WASM으로 준비한다.
    // 실행: 세 포지션을 개시한 뒤 4단계 마켓을 생성하려 한다.
    // 기대 결과: 원담보는 최하단에 유지되고 4단계는 거부되며, 만기 종료 후 모든 채무·할당·지분은 0이다.
    #[test]
    fn three_level_chain_keeps_base_tokens_at_bottom_and_fully_unwinds() {
        let f = F::wasm();
        f.open();
        let mut params = f.market().config().params;
        params.collateral = f.lv.clone();
        params.collateral_market =
            MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
        params.lender = f.third.clone();
        params.borrow_ltv -= 100;
        params.apr = 1;
        let (m2, lv2) = f.create(&params);
        LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
        let cv2 = f.share_vault(&f.b, &f.lv);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.b,
            &m2,
            &(10000 * SHARE_SCALE),
            &(10000 * SHARE_SCALE),
            &8000,
            &params.maturity,
        );
        let d = Address::generate(&f.e);
        token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&d, &true);
        let cash = token::StellarAssetClient::new(&f.e, &f.cash);
        cash.set_authorized(&d, &true);
        // 새 대여자도 현금 자산의 KYC 기록을 별도로 준비한다.
        let permission = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
        let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &permission);
        kyc.set_approval(&d, &f.cash, &u64::MAX);
        kyc.set_approval(&d, &f.coll, &u64::MAX);
        cash.mint(&d, &100000);
        params.collateral = lv2.clone();
        params.collateral_market =
            MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
        params.lender = d.clone();
        params.borrow_ltv -= 100;
        let (m3, lv3) = f.create(&params);
        LendingClient::new(&f.e, &lv3).deposit(&20000, &d, &d, &d);
        let cv3 = f.share_vault(&f.third, &lv2);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.third,
            &m3,
            &(10000 * SHARE_SCALE),
            &(10000 * SHARE_SCALE),
            &7000,
            &params.maturity,
        );
        let token = token::Client::new(&f.e, &f.coll);
        assert_eq!(token.balance(&f.cv), 10000);
        assert_eq!(token.balance(&cv2), 0);
        assert_eq!(token.balance(&cv3), 0);
        let factory = MarketFactoryClient::new(&f.e, &f.factory);
        assert_eq!(factory.depth_of(&m3), 3);
        params.collateral = lv3.clone();
        params.collateral_market =
            MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
        params.borrow_ltv -= 100;
        assert_eq!(
            factory.try_create_market(&radius_repo_types::MarketRequest::from(&params)),
            Err(Ok(radius_repo_types::Error::Depth.into()))
        );
        // [전체 종료] 만기에서 기초 채무부터 상환하고, 다음 단계의 담보 지분을 해제한다.
        // 각 환매 전 현금·총자산으로 예상 반환액과 최종 반올림 잔액까지 대조한다.
        f.e.ledger().set_timestamp(params.maturity);
        let cash_token = token::Client::new(&f.e, &f.cash);
        let entries = [
            (&f.m, &f.lv, &f.cv, &f.a, &f.b, 10000),
            (&m2, &lv2, &cv2, &f.b, &f.third, 10000 * SHARE_SCALE),
            (&m3, &lv3, &cv3, &f.third, &d, 10000 * SHARE_SCALE),
        ];
        for (market, vault, collateral_vault, borrower, lender, locked) in entries {
            let m = radius_repo_market::RepoMarketClient::new(&f.e, market);
            let lv = LendingVaultClient::new(&f.e, vault);
            let cv = CollateralVaultClient::new(&f.e, collateral_vault);
            let due = m.debtOf(borrower);
            assert!(due > 0);
            assert_eq!(lv.outstanding(), due);
            assert_eq!(cv.allocation(market), locked);
            let paid_before = cash_token.balance(borrower);
            let received_before = cash_token.balance(vault);
            m.repay(borrower, borrower);
            assert_eq!(cash_token.balance(borrower), paid_before - due);
            assert_eq!(cash_token.balance(vault), received_before + due);
            assert_eq!(m.debtOf(borrower), 0);
            assert_eq!(m.position(borrower), None);
            assert_eq!(lv.outstanding(), 0);
            assert_eq!(lv.totalBorrows(), 0);
            assert_eq!(cv.allocation(market), 0);
            assert_eq!(cv.unencumbered(), locked);
            RepoRouterClient::new(&f.e, &f.router).withdraw(borrower, market, &locked);
            assert_eq!(cv.recorded_total(), 0);
            assert_eq!(cv.unencumbered(), 0);
            assert_eq!(
                token::Client::new(&f.e, &m.config().params.collateral).balance(collateral_vault),
                0
            );
            // 상위 CV에 맡긴 지분은 해당 상위 대출 상환 후에만 돌아오므로 환매는 아래에서 따로 진행한다.
            assert!(lv.balance(lender) <= lv.total_supply());
        }
        assert_eq!(token.balance(&f.a), 1_000_000);
        for (vault, lender, deposited) in [
            (&f.lv, &f.b, 100000),
            (&lv2, &f.third, 20000),
            (&lv3, &d, 20000),
        ] {
            let lv = LendingVaultClient::new(&f.e, vault);
            let shares = lv.balance(lender);
            assert_eq!(shares, deposited * SHARE_SCALE);
            assert_eq!(lv.total_supply(), shares);
            let before_assets = lv.total_assets();
            let expected = lv.preview_redeem(&shares);
            let before_cash = cash_token.balance(lender);
            let received = lv.redeem(&shares, lender, lender, lender);
            assert_eq!(received, expected);
            assert_eq!(cash_token.balance(lender), before_cash + received);
            assert_eq!(lv.balance(lender), 0);
            assert_eq!(lv.total_supply(), 0);
            assert_eq!(lv.total_assets(), before_assets - received);
            assert_eq!(cash_token.balance(vault), before_assets - received);
            assert!(
                before_assets - received <= 1,
                "가상 지분에 따른 반올림 잔액만 허용"
            );
        }
    }
}

// 준비. 11,000을 예치해 10,000을 잠근 뒤 발행자가 볼트에서 3,000을 회수함
// 실행. 자유 담보 소진 후 10을 다시 예치해 환매를 시도하고 만기 전액 상환 후 남은 지분을 모두 환매함
// 기대 결과. 최초 환매는 상태 변화 없이 거절되고 상환 후에는 환산액이 보유자에게 돌아가며 지분 공급량은 0이 됨
#[test]
fn cv_share_redemption_after_repayment_and_final_health_rollback() {
    let f = F::wasm();
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(
        &f.a,
        &f.m,
        &11000,
        &10000,
        &9000,
        &f.market().config().params.maturity,
    );
    assert_eq!(cv.free_shares(), 1_000_000_000);
    // 자유 지분이 부족해 조기에 실패하지 않도록 추가 예치한 뒤 최종 건전성 검사 실패를 검증함
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &3000);
    assert_eq!(cv.free_shares(), 0);
    assert_eq!(cv.allocation(&f.m), 8000);
    cv.deposit(&10);
    assert!(cv.free_shares() >= 2_000_000);
    assert!(cv.convert_to_assets(&2_000_000) > 0);
    assert!(!f.market().check_position(&f.a));
    let before = snapshot(&f);
    assert_eq!(
        r.try_redeem(&f.a, &f.m, &2_000_000),
        Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
    );
    assert_eq!(snapshot(&f), before);
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    f.market().repay(&f.a, &f.a);
    assert_eq!(cv.allocated_shares(&f.m), 0);
    let remaining = cv.total_supply();
    let claim = cv.convert_to_assets(&remaining);
    let before_cash = token::Client::new(&f.e, &f.coll).balance(&f.a);
    r.redeem(&f.a, &f.m, &remaining);
    assert_eq!(cv.total_supply(), 0);
    assert_eq!(
        token::Client::new(&f.e, &f.coll).balance(&f.a),
        before_cash + claim
    );
}
