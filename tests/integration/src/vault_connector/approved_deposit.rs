//! Vault Connector 01·03·08을 로컬 SAC와 프로토콜 WASM으로 검증함
//! 금액은 토큰 최소 단위이며 f.a는 보유자, f.cv는 이 보유자와 담보 자산에 배정된 볼트임

use super::*;
use radius_collateral_vault::CollateralVaultClient;

// 01·03 | 발행자가 승인한 한 볼트에서 A와 B가 서로 다른 할당을 사용함
#[test]
fn approved_vault_deposits_300_and_releases_only_market_a() {
    // 준비 1. F::wasm에서 보유자와 배포 예정 주소를 각각 승인한 뒤 Factory로 볼트를 배포함
    let f = F::wasm();
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let sac = token::Client::new(&f.e, &f.coll);
    let factory = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    assert!(issuer.authorized(&f.a));
    assert!(issuer.authorized(&f.cv));
    assert_eq!(cv.owner(), f.a);
    assert_eq!(cv.asset(), f.coll);
    assert_eq!(factory.compute_address(&f.a, &f.coll), f.cv);
    assert_eq!(factory.vault_of(&f.a, &f.coll), Some(f.cv.clone()));
    assert!(factory.try_deploy(&f.a, &f.coll).is_err());

    // 준비 2. 기본 마켓 A의 대여자는 f.b임. 같은 담보를 쓰는 B에 별도 대여자가 현금을 공급함
    let mut terms = f.market().config().params;
    terms.lender = f.third.clone();
    let (market_b, lv_b) = f.create(&terms);
    LendingClient::new(&f.e, &lv_b).deposit(&1_000, &f.third, &f.third, &f.third);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let before = sac.balance(&f.a);
    assert_eq!(sac.balance(&f.cv), 0);

    // 실행 1. 300을 한 번만 이체함. 이후 잠금과 해제는 볼트 내부의 할당만 변경해야 함
    cv.deposit(&300);
    let check = |free, a, b| {
        assert_eq!(sac.balance(&f.a), before - 300);
        assert_eq!(sac.balance(&f.cv), 300);
        assert_eq!(cv.recorded_total(), 300);
        assert_eq!(cv.unencumbered(), free);
        assert_eq!(cv.allocation(&f.m), a);
        assert_eq!(cv.allocation(&market_b), b);
        std::println!("SAC=300  free={free}  A={a}  B={b}");
    };
    check(300, 0, 0);

    // 실행 2. 추가 예치량은 0임. A는 100을 잠그고 80을, B는 150을 잠그고 120을 차입함
    router.open(&f.a, &f.m, &0, &100, &80, &terms.maturity);
    check(200, 100, 0);
    router.open(&f.a, &market_b, &0, &150, &120, &terms.maturity);
    check(50, 100, 150);
    assert_eq!(cv.allocations().len(), 2);

    // 기대 결과. 만기에 A만 갚으면 100이 자유 담보로 돌아오고 B의 150은 계속 잠겨 있음
    f.e.ledger().set_timestamp(terms.maturity);
    f.market().repay(&f.a, &f.a);
    check(150, 0, 150);
    assert_eq!(cv.allocations().len(), 1);
}

// 08 | 보유자의 승인을 유지하고 볼트 승인만 철회·복원하여 입금 방향을 검증함
#[test]
fn revoked_vault_rejects_deposit_until_restored() {
    let f = F::wasm();
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let sac = token::Client::new(&f.e, &f.coll);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let before = sac.balance(&f.a);

    // 철회 중에는 300 입금이 거절되고 양쪽 잔액·장부·발행 지분 모두 그대로임
    issuer.set_authorized(&f.cv, &false);
    assert!(issuer.authorized(&f.a));
    assert!(!issuer.authorized(&f.cv));
    assert!(cv.try_deposit(&300).is_err());
    assert_eq!(sac.balance(&f.a), before);
    assert_eq!(sac.balance(&f.cv), 0);
    assert_eq!(cv.recorded_total(), 0);
    assert_eq!(cv.total_supply(), 0);

    // 같은 볼트의 승인을 복원한 후 동일한 금액을 다시 예치하면 한 번만 반영됨
    issuer.set_authorized(&f.cv, &true);
    assert!(issuer.authorized(&f.cv));
    cv.deposit(&300);
    assert_eq!(sac.balance(&f.a), before - 300);
    assert_eq!(sac.balance(&f.cv), 300);
    assert_eq!(cv.recorded_total(), 300);
    assert_eq!(cv.unencumbered(), 300);
}
