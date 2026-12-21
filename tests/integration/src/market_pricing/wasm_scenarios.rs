//! [유형: 전체 WASM 통합] 공용 계약과 Factory가 배포하는 계약을 모두 실제 WASM으로 실행한다.
//! SAC는 SDK의 내장 테스트 자산이며, 서명과 시간은 로컬 테스트 원장에서 구성한다.
//! 따라서 공개 Testnet 거래·실제 지갑 서명·발행자 승인을 검증한 결과는 아니다.
//! 실행 명령은 make test-wasm

use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::LendingVaultClient;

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
