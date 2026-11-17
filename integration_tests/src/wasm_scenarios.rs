//! [유형: 전체 WASM 통합] 공용 계약과 Factory가 배포하는 계약을 모두 실제 WASM으로 실행한다.
//! SAC는 SDK의 내장 테스트 자산이며, 서명과 시간은 로컬 테스트 원장에서 구성한다.
//! 따라서 공개 Testnet 거래·실제 지갑 서명·발행자 승인을 검증한 결과는 아니다.
//! 실행: cargo test --manifest-path integration_tests/Cargo.toml --locked --offline wasm_scenarios

use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::DebtVaultClient;
use radius_repo_types::Position;

// 실패 전후 비교 대상은 업무 상태다. 호출별 인증 기록·실행 비용·TTL 자체의 동일성 검사는 아니다.
#[derive(Debug, PartialEq, Eq)]
// 실패 전후 비교할 현금·담보·지분 잔고, 회계 합계, 포지션이다. TTL·실행 비용은 이 스냅샷에 포함하지 않는다.
struct Snapshot {
    balances: [i128; 10],
    vault: [i128; 4],
    position: Option<Position>,
}
// 검증에 필요한 업무 상태를 실제 계약에서 읽는다. 실패 호출 전·후에 수집해 부분 반영 여부를 비교한다.
fn snapshot(f: &F) -> Snapshot {
    let cash = token::Client::new(&f.e, &f.cash);
    let collateral = token::Client::new(&f.e, &f.coll);
    let lv = DebtVaultClient::new(&f.e, &f.lv);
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

    // [유형: 전체 WASM·청산 롤백]
    // 검증 대상: 수령자는 승인되어 있으나 송신 담보 볼트가 동결된 경우를 만든다.
    // 사전 조건: 전체 WASM 포지션을 부도 처리한 뒤 담보 볼트만 동결한다.
    // 실행: 수령자는 승인된 상태에서 청산금 수납 후 담보 전송을 실패시킨다.
    // 기대 결과: 현금 정산·채권·할당 변경은 취소되지만 이전 별도 거래의 부도 선언은 유지된다.
    #[test]
    fn failed_seizure_restores_prior_cash_settlement_and_position() {
        let f = F::wasm();
        f.open();
        f.default();
        token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.cv, &false);
        let before = snapshot(&f);
        assert!(f
            .market()
            .try_liquidate(&f.a, &f.b, &f.b, &9090, &f.b)
            .is_err());
        assert_eq!(snapshot(&f), before);
        // 기존 부도 선언은 별도 확정 호출이므로 청산 실패 후에도 남는다.
        assert!(f.market().position(&f.a).unwrap().default_at.is_some());
    }
}

mod authority {
    use super::*;

    // [유형: 전체 WASM·권한 거부]
    // 검증 대상: 승인 대역을 비운 상태에서 개시·생성·부도 기록을 직접 시도한다.
    // 사전 조건: 전체 WASM의 정상 조건에서 모든 참여자 승인 대역을 비운다.
    // 실행: 개시·새 마켓 생성·직접 부도 기록을 시도한다.
    // 기대 결과: 무권한 요청이 모두 거부되고 업무 상태는 바뀌지 않는다.
    #[test]
    fn unsigned_open_factory_creation_and_direct_default_are_rejected() {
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
        assert!(f.market().try_mark_default(&f.a, &f.b).is_err());
        assert_eq!(snapshot(&f), before);
    }
}

mod accounting {
    use super::*;

    // [유형: 전체 WASM·회계 정상 흐름]
    // 검증 대상: P1 지급 후 현금+P2 채권이 총자산이며 지분은 임의로 늘지 않는다.
    // 사전 조건: 현금 100,000이 공급된 전체 WASM 환경을 준비한다.
    // 실행: P1=9,000 개시 후 P2=9,090을 상환하고 담보를 인출한다.
    // 기대 결과: 현금+채권 총자산 100,090이 일치하며 지분 공급이 임의 증가하지 않고 채무·할당이 정산된다.
    #[test]
    fn open_and_repay_reconcile_cash_receivables_shares_and_collateral() {
        let f = F::wasm();
        let cash = token::Client::new(&f.e, &f.cash);
        let lv = DebtVaultClient::new(&f.e, &f.lv);
        let cv = CollateralVaultClient::new(&f.e, &f.cv);
        let lender_shares = lv.balance(&f.b);
        let borrower_cash = cash.balance(&f.a);
        f.open();
        assert_eq!(cash.balance(&f.a), borrower_cash + 9000);
        assert_eq!(cash.balance(&f.lv), 91000);
        assert_eq!(lv.outstanding(), 9090);
        assert_eq!(lv.total_assets(), 100090);
        assert_eq!(lv.balance(&f.b), lender_shares);
        assert_eq!(cv.recorded_total(), cv.unencumbered() + cv.allocation(&f.m));
        f.market().repay(&f.a, &f.a);
        assert_eq!(cash.balance(&f.a), borrower_cash - 90);
        assert_eq!(cash.balance(&f.lv), 100090);
        assert_eq!(lv.outstanding(), 0);
        assert_eq!(lv.total_assets(), 100090);
        assert_eq!(lv.balance(&f.b), lender_shares);
        assert_eq!(cv.allocation(&f.m), 0);
        assert_eq!(cv.unencumbered(), 10000);
        cv.withdraw(&10000);
        assert_eq!(cv.recorded_total(), 0);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
    }

    // [유형: 전체 WASM·부분 청산 회계]
    // 검증 대상: 청구권자의 무할인 부분 청산은 잔여 채무·할당을 유지한다.
    // 사전 조건: 전체 WASM 포지션의 채무 9,090과 담보 10,000을 부도 처리한다.
    // 실행: 청구권자가 1,000을 무할인 부분 청산한 뒤 잔여 채무를 상환한다.
    // 기대 결과: 채무 8,090·할당 9,000을 유지하다 상환 후 남은 할당만 해제하고 총자산은 중복 계상하지 않는다.
    #[test]
    fn partial_liquidation_keeps_remaining_debt_and_repayment_releases_only_remainder() {
        let f = F::wasm();
        f.open();
        f.default();
        let lv = DebtVaultClient::new(&f.e, &f.lv);
        let cv = CollateralVaultClient::new(&f.e, &f.cv);
        let assets = lv.total_assets();
        f.market().liquidate(&f.a, &f.b, &f.b, &1000, &f.b);
        assert_eq!(f.market().amount_due(&f.a), 8090);
        assert_eq!(lv.outstanding(), 8090);
        assert_eq!(cv.allocation(&f.m), 9000);
        assert_eq!(cv.unencumbered(), 0);
        assert_eq!(lv.total_assets(), assets);
        f.market().repay(&f.a, &f.a);
        assert_eq!(lv.outstanding(), 0);
        assert_eq!(cv.allocation(&f.m), 0);
        assert_eq!(cv.unencumbered(), 9000);
        assert_eq!(lv.total_assets(), assets);
    }
}

mod scenarios {
    use super::*;

    // [유형: 전체 WASM·3단계 재담보]
    // 검증 대상: 위 단계에는 하위 LV 지분만 존재하고 WTGXX는 최하단에 유지된다.
    // 사전 조건: 기초 마켓과 두 단계의 지분 담보·대여 현금을 모두 WASM으로 준비한다.
    // 실행: 세 포지션을 개시한 뒤 4단계 마켓을 생성하려 한다.
    // 기대 결과: 원담보 10,000은 최하단에 유지되고 실제 깊이 3을 확인하며 4단계는 Depth 오류다.
    #[test]
    fn three_level_chain_keeps_base_tokens_at_bottom_and_rejects_fourth_level() {
        let f = F::wasm();
        f.open();
        let mut params = f.market().config().params;
        params.collateral = f.lv.clone();
        params.lender = f.third.clone();
        params.maturity -= DAY;
        params.rate_bps = 0;
        let (m2, lv2) = f.create(&params);
        LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
        let cv2 = f.share_vault(&f.b, &f.lv);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.b,
            &m2,
            &10000,
            &10000,
            &8000,
            &params.maturity,
        );
        let d = Address::generate(&f.e);
        token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&d, &true);
        let cash = token::StellarAssetClient::new(&f.e, &f.cash);
        cash.set_authorized(&d, &true);
        cash.mint(&d, &100000);
        params.collateral = lv2.clone();
        params.lender = d.clone();
        params.maturity -= DAY;
        let (m3, lv3) = f.create(&params);
        LendingClient::new(&f.e, &lv3).deposit(&20000, &d, &d, &d);
        let cv3 = f.share_vault(&f.third, &lv2);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.third,
            &m3,
            &10000,
            &10000,
            &7000,
            &params.maturity,
        );
        let token = token::Client::new(&f.e, &f.coll);
        assert_eq!(token.balance(&f.cv), 10000);
        assert_eq!(token.balance(&cv2), 0);
        assert_eq!(token.balance(&cv3), 0);
        let factory = MarketFactoryClient::new(&f.e, &f.factory);
        assert_eq!(factory.depth_of(&m3), 3);
        params.collateral = lv3;
        params.maturity -= DAY;
        assert_eq!(
            factory.try_create_market(&radius_repo_types::MarketRequest::from(&params)),
            Err(Ok(radius_repo_types::Error::Depth.into()))
        );
    }

    // [유형: 전체 WASM·승계]
    // 검증 대상: 중간 보유자가 부도나면 위 대여자가 LV 지분과 아래 마켓 청구권을 받는다.
    // 사전 조건: 아래 마켓 LV1 지분을 중간 보유자가 상위 거래의 담보로 잠근다.
    // 실행: 중간 부도·청산 후 승계자가 아래 거래의 만기 부도를 선언한다.
    // 기대 결과: 지분·청구권자가 이전되지만 아래 포지션과 원담보는 그대로이며 새 청구권자의 선언이 성공한다.
    #[test]
    fn step_in_transfers_claim_without_changing_lower_position_or_base_collateral() {
        let f = F::wasm();
        f.open();
        let mut params = f.market().config().params;
        params.collateral = f.lv.clone();
        params.lender = f.third.clone();
        params.maturity -= DAY;
        params.rate_bps = 0;
        let (m2, lv2) = f.create(&params);
        LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
        let cv2 = f.share_vault(&f.b, &f.lv);
        RepoRouterClient::new(&f.e, &f.router).open(
            &f.b,
            &m2,
            &10000,
            &10000,
            &8000,
            &params.maturity,
        );
        let lower_before = f.market().position(&f.a);
        f.e.ledger().set_timestamp(params.maturity);
        MaturityControllerClient::new(&f.e, &f.controller)
            .declare_default(&m2, &f.b, &f.third, &f.third);
        radius_repo_market::RepoMarketClient::new(&f.e, &m2)
            .liquidate(&f.b, &f.third, &f.third, &8000, &f.third);
        assert!(LendingClient::new(&f.e, &f.lv).balance(&f.third) > 0);
        assert!(f.market().is_claimant(&f.third));
        assert_eq!(f.market().position(&f.a), lower_before);
        assert_eq!(CollateralClient::new(&f.e, &cv2).allocation(&m2), 0);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
        f.e.ledger().set_timestamp(1000 + 30 * DAY);
        MaturityControllerClient::new(&f.e, &f.controller)
            .declare_default(&f.m, &f.a, &f.third, &f.third);
        assert!(f.market().position(&f.a).unwrap().default_at.is_some());
    }

    // [유형: 전체 WASM·회수 후 치유]
    // 검증 대상: 회수로 부족해진 담보를 pause 중 보충하고 치유 표시를 해제한다.
    // 사전 조건: 전체 WASM 포지션에서 담보 1,000을 회수해 치유 기한을 시작한다.
    // 실행: 신규 개시를 중지한 뒤 동일 수량을 추가 예치·잠금한다.
    // 기대 결과: 치유 표시가 해제되고 할당 10,000과 정상 LTV를 회복한다.
    #[test]
    fn clawback_margin_can_be_cured_while_new_openings_are_paused() {
        let f = F::wasm();
        f.open();
        token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
        f.market().check_margin(&f.a);
        assert!(f.market().position(&f.a).unwrap().cure_until.is_some());
        ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
        RepoRouterClient::new(&f.e, &f.router).top_up(&f.a, &f.m, &1000, &1000);
        assert!(f.market().position(&f.a).unwrap().cure_until.is_none());
        assert!(f.market().check_position(&f.a));
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
    }
}
