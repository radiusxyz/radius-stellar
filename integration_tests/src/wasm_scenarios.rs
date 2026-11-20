//! [유형: 전체 WASM 통합] 공용 계약과 Factory가 배포하는 계약을 모두 실제 WASM으로 실행한다.
//! SAC는 SDK의 내장 테스트 자산이며, 서명과 시간은 로컬 테스트 원장에서 구성한다.
//! 따라서 공개 Testnet 거래·실제 지갑 서명·발행자 승인을 검증한 결과는 아니다.
//! 실행: cargo test --manifest-path integration_tests/Cargo.toml --locked --offline wasm_scenarios

use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::LendingVaultClient;
use radius_repo_types::Position;

// 실패 전후 비교 대상은 업무 상태다. 호출별 인증 기록·실행 비용·TTL 자체의 동일성 검사는 아니다.
#[derive(Debug, PartialEq, Eq)]
// 실패 전후 비교할 현금·담보·지분 잔고, 회계 합계, 포지션이다. TTL·실행 비용은 이 스냅샷에 포함하지 않는다.
struct Snapshot {
    balances: [i128; 10],
    vault: [i128; 7],
    position: Option<Position>,
}
// 검증에 필요한 업무 상태를 실제 계약에서 읽는다. 실패 호출 전·후에 수집해 부분 반영 여부를 비교한다.
fn snapshot(f: &F) -> Snapshot {
    let cash = token::Client::new(&f.e, &f.cash);
    let collateral = token::Client::new(&f.e, &f.coll);
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    Snapshot {
        balances: [
            cash.balance(&f.a),
            cash.balance(&f.b),
            cash.balance(&f.third),
            cash.balance(&f.lv),
            collateral.balance(&f.a),
            collateral.balance(&f.b),
            collateral.balance(&f.third),
            collateral.balance(&f.cv),
            lv.balance(&f.b),
            lv.total_supply(),
        ],
        vault: [
            cv.recorded_total(),
            cv.unencumbered(),
            cv.allocation(&f.m),
            lv.outstanding(),
            cv.total_supply(),
            cv.free_shares(),
            cv.allocated_shares(&f.m),
        ],
        position: f.market().position(&f.a),
    }
}

mod rollback {
    use super::*;

    // [유형: 전체 WASM·실패 지점별 롤백]
    // 검증 대상: 자격·만기·예치·잠금·지급·최종 검사 실패를 각각 유도한다.
    // 사전 조건: 모든 기본 계약을 WASM으로 연결하고 실패 지점마다 새 환경을 만든다.
    // 실행: 자격·만기·예치·잠금·현금 지급·최종 LTV 중 하나를 실패시킨다.
    // 기대 결과: 현금·담보·지분·총채권·포지션·할당이 호출 전과 같아야 한다. TTL·실행 비용의 동일성 검사는 아니다.
    #[test]
    fn each_open_stage_restores_balances_shares_debt_and_allocation() {
        for stage in 0..6 {
            let f = F::wasm();
            let (deposit, collateral, principal, maturity) = match stage {
                0 => {
                    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.a, &false);
                    (10000, 10000, 9000, 1000 + 30 * DAY)
                }
                1 => (10000, 10000, 9000, 1001 + 30 * DAY),
                2 => (1_000_001, 10000, 9000, 1000 + 30 * DAY),
                3 => (10000, 20000, 9000, 1000 + 30 * DAY),
                4 => (300000, 300000, 200000, 1000 + 30 * DAY),
                _ => (10000, 10000, 9999, 1000 + 30 * DAY),
            };
            let before = snapshot(&f);
            let result = RepoRouterClient::new(&f.e, &f.router).try_open(
                &f.a,
                &f.m,
                &deposit,
                &collateral,
                &principal,
                &maturity,
            );
            assert!(result.is_err(), "실패 지점 {}에서 개시가 성공함", stage);
            // 자격·만기·최종 검사는 기대한 프로토콜 오류인지도 확인한다.
            if stage == 0 {
                assert_eq!(result, Err(Ok(radius_repo_types::Error::Ineligible.into())));
            }
            if stage == 1 {
                assert_eq!(result, Err(Ok(radius_repo_types::Error::Maturity.into())));
            }
            if stage == 5 {
                assert_eq!(
                    result,
                    Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
                );
            }
            assert_eq!(
                snapshot(&f),
                before,
                "실패 지점 {}에서 업무 상태가 남음",
                stage
            );
        }
    }
}

mod authority {
    use super::*;

    // [유형: 전체 WASM·권한 거부]
    // 검증 대상: 승인 대역을 비운 상태에서 개시·생성을 직접 시도한다.
    // 사전 조건: 전체 WASM의 정상 조건에서 모든 참여자 승인 대역을 비운다.
    // 실행: 개시·새 마켓 생성을 시도한다.
    // 기대 결과: 무권한 요청이 모두 거부되고 업무 상태는 바뀌지 않는다.
    #[test]
    fn unsigned_open_and_factory_creation_are_rejected() {
        let f = F::wasm();
        let mut params = f.market().config().params;
        params.maturity += 1;
        f.e.mock_auths(&[]);
        let before = snapshot(&f);
        assert!(RepoRouterClient::new(&f.e, &f.router)
            .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
            .is_err());
        assert!(MarketFactoryClient::new(&f.e, &f.factory)
            .try_create_market(&radius_repo_types::MarketRequest::from(&params))
            .is_err());
        assert_eq!(snapshot(&f), before);
    }
}

mod accounting {
    use super::*;

    // [유형: 전체 WASM·회계 정상 흐름]
    // 검증 대상: P1 지급 직후 미래 이자를 자산에 넣지 않고 만기까지 순발생 채무를 인식한다.
    // 사전 조건: 현금 100,000이 공급된 전체 WASM 환경을 준비한다.
    // 실행: P1=9,000 개시 후 P2=9,090을 상환하고 담보를 인출한다.
    // 기대 결과: 개시 직후 100,000, 만기 상환 후 100,090의 총자산이 일치하며 지분 공급이 임의 증가하지 않고 채무·할당이 정산된다.
    #[test]
    fn open_and_repay_reconcile_cash_receivables_shares_and_collateral() {
        let f = F::wasm();
        let cash = token::Client::new(&f.e, &f.cash);
        let lv = LendingVaultClient::new(&f.e, &f.lv);
        let cv = CollateralVaultClient::new(&f.e, &f.cv);
        let lender_shares = lv.balance(&f.b);
        let borrower_cash = cash.balance(&f.a);
        f.open();
        assert_eq!(cv.total_supply(), 10_000_000_000);
        assert_eq!(cv.balance(&f.a), cv.total_supply());
        assert_eq!(cv.allocated_shares(&f.m), cv.total_supply());
        assert_eq!(cash.balance(&f.a), borrower_cash + 9000);
        assert_eq!(cash.balance(&f.lv), 91000);
        assert_eq!(lv.outstanding(), 9090);
        assert_eq!(lv.total_assets(), 100000);
        assert_eq!(lv.balance(&f.b), lender_shares);
        assert_eq!(cv.recorded_total(), cv.unencumbered() + cv.allocation(&f.m));
        f.e.ledger().set_timestamp(
            f.e.ledger()
                .timestamp()
                .max(f.market().config().params.maturity),
        );
        f.market().repay(&f.a, &f.a);
        assert_eq!(cash.balance(&f.a), borrower_cash - 90);
        assert_eq!(cash.balance(&f.lv), 100090);
        assert_eq!(lv.outstanding(), 0);
        assert_eq!(lv.total_assets(), 100090);
        assert_eq!(lv.balance(&f.b), lender_shares);
        assert_eq!(cv.allocation(&f.m), 0);
        assert_eq!(cv.unencumbered(), 10000);
        RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10000);
        assert_eq!(cv.recorded_total(), 0);
        assert_eq!(cv.total_supply(), 0);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
    }
}

mod scenarios {
    use super::*;

    // [유형: 전체 WASM·3단계 재담보]
    // 검증 대상: 위 단계에는 하위 LV 지분만 존재하고 WTGXX는 최하단에 유지된다.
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

// 전체 WASM: 상환 후 CV 지분 전액 환매는 Router 최종 검사를 거치며 실제 담보와 지분 공급을 정리함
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
    // 독립 회수 거래 후 미건전 상태에서 자유 지분 환매를 시도하면 소각·자산 전송이 모두 취소됨
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &3000);
    let before = snapshot(&f);
    assert!(r.try_redeem(&f.a, &f.m, &1_000_000).is_err());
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
