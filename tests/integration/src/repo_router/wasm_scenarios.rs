//! [유형: 전체 WASM 통합] 공용 계약과 Factory가 배포하는 계약을 모두 실제 WASM으로 실행한다.
//! SAC는 SDK의 내장 테스트 자산이며, 서명과 시간은 로컬 테스트 원장에서 구성한다.
//! 따라서 공개 Testnet 거래·실제 지갑 서명·발행자 승인을 검증한 결과는 아니다.
//! 실행 명령은 make test-wasm

use super::*;
use crate::test::snapshot::snapshot;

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
