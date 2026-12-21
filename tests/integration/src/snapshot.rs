//! 거래 실패 전후의 잔액, 지분, 담보 할당과 채무를 비교함

use super::*;
use radius_collateral_vault::CollateralVaultClient;
use radius_lending_vault::LendingVaultClient;
use radius_repo_types::Position;

// 실패 전후 비교 대상은 업무 상태다. 호출별 인증 기록·실행 비용·TTL 자체의 동일성 검사는 아니다.
#[derive(Debug, PartialEq, Eq)]
// 실패 전후 비교할 현금·담보·지분 잔고, 회계 합계, 포지션이다. TTL·실행 비용은 이 스냅샷에 포함하지 않는다.
pub(super) struct Snapshot {
    balances: [i128; 10],
    vault: [i128; 7],
    position: Option<Position>,
}
// 검증에 필요한 업무 상태를 실제 계약에서 읽는다. 실패 호출 전·후에 수집해 부분 반영 여부를 비교한다.
pub(super) fn snapshot(f: &F) -> Snapshot {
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
