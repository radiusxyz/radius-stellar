//! RepoRouter 05·07 · 개설 중지와 자격 철회가 만기 상환 및 담보 반환에 미치는 영향
use super::*;
use crate::test::snapshot::snapshot;
use radius_collateral_vault::CollateralVaultClient;
use radius_permission_adapter::PermissionAdapterClient;
use radius_repo_router::BatchAction;

// 담보를 받을 수 없을 때 상환과 인출을 한 배치로 묶으면 상환까지 되돌아감
// 상환만 먼저 실행하면 잠금은 해제되고 실제 전송은 발행자 승인 복원 후 재시도할 수 있음
fn frozen_exit(freeze_holder: bool, freeze_vault: bool, paused: bool) {
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    let collateral = token::Client::new(&f.e, &f.coll);
    let cash = token::Client::new(&f.e, &f.cash);
    let initial = collateral.balance(&f.a);
    f.open();
    let market = f.market();
    let due = market.position(&f.a).unwrap().due;
    let cash_before = cash.balance(&f.a);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    registry.pause_openings(&paused);
    if freeze_holder {
        sac.set_authorized(&f.a, &false);
    }
    if freeze_vault {
        sac.set_authorized(&f.cv, &false);
    }
    assert_eq!(sac.authorized(&f.a), !freeze_holder);
    assert_eq!(sac.authorized(&f.cv), !freeze_vault);
    f.e.ledger().set_timestamp(market.config().params.maturity);
    let repay = BatchAction::Repay(f.m.clone());
    let exit = soroban_sdk::vec![
        &f.e,
        repay.clone(),
        BatchAction::Withdraw(f.m.clone(), 10_000)
    ];
    let open = snapshot(&f);
    assert!(router.try_batch(&f.a, &exit).is_err());
    assert_eq!(snapshot(&f), open);

    router.batch(&f.a, &soroban_sdk::vec![&f.e, repay]);
    assert_eq!(cash.balance(&f.a), cash_before - due);
    assert!(market.position(&f.a).is_none());
    assert_eq!(market.debtOf(&f.a), 0);
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(cv.unencumbered(), 10_000);
    assert_eq!(collateral.balance(&f.cv), 10_000);
    let shares = cv.free_shares();
    assert!(shares > 0);
    let released = snapshot(&f);
    assert!(router.try_withdraw(&f.a, &f.m, &10_000).is_err());
    assert_eq!(snapshot(&f), released);
    assert!(router.try_redeem(&f.a, &f.m, &shares).is_err());
    assert_eq!(snapshot(&f), released);

    // 양쪽 동결 시 수령자만 복원해서는 볼트가 토큰을 보낼 수 없음
    if freeze_holder {
        sac.set_authorized(&f.a, &true);
        if freeze_vault {
            assert!(router.try_withdraw(&f.a, &f.m, &10_000).is_err());
            assert_eq!(snapshot(&f), released);
        }
    }
    if freeze_vault {
        sac.set_authorized(&f.cv, &true);
    }
    assert_eq!(registry.openings_paused(), paused);
    router.withdraw(&f.a, &f.m, &10_000);
    assert_eq!(collateral.balance(&f.a), initial);
    assert_eq!(collateral.balance(&f.cv), 0);
    assert_eq!(
        (cv.free_shares(), cv.total_supply(), cv.recorded_total()),
        (0, 0, 0)
    );
    assert!(router.try_withdraw(&f.a, &f.m, &1).is_err());
    assert_eq!(cash.balance(&f.a), cash_before - due);
}

#[test]
fn holder_only_freeze_preserves_released_collateral_until_reauthorized() {
    frozen_exit(true, false, false);
}

#[test]
fn vault_only_freeze_preserves_released_collateral_until_reauthorized() {
    frozen_exit(false, true, false);
}

#[test]
fn both_freezes_require_both_restorations_even_during_openings_pause() {
    frozen_exit(true, true, true);
}

// KYC/KYB 기록 철회는 SAC 동결과 구분함. 중지와 철회가 겹쳐도 실제 전송 승인이 있으면 한 배치로 종료함
#[test]
fn revoked_kyc_allows_atomic_repayment_and_withdrawal_with_live_sac() {
    for paused in [false, true] {
        let f = F::wasm();
        let router = RepoRouterClient::new(&f.e, &f.router);
        let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
        let id = registry.permission_adapter();
        let kyc = PermissionAdapterClient::new(&f.e, &id);
        let collateral = token::Client::new(&f.e, &f.coll);
        let initial = collateral.balance(&f.a);
        f.open();
        kyc.revoke(&f.a, &f.coll);
        registry.pause_openings(&paused);
        assert!(!registry.is_eligible(&f.a, &f.coll));
        let maturity = f.market().config().params.maturity;
        let before = snapshot(&f);
        assert!(router.try_open(&f.a, &f.m, &0, &0, &1, &maturity).is_err());
        assert_eq!(snapshot(&f), before);
        f.e.ledger().set_timestamp(maturity);
        let actions = soroban_sdk::vec![
            &f.e,
            BatchAction::Repay(f.m.clone()),
            BatchAction::Withdraw(f.m.clone(), 10_000)
        ];
        router.batch(&f.a, &actions);
        assert_eq!(f.market().debtOf(&f.a), 0);
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
        assert_eq!(collateral.balance(&f.a), initial);
        assert_eq!(collateral.balance(&f.cv), 0);
        assert!(!kyc.is_address_whitelisted(&f.a, &f.coll));
    }
}

// #70 · 마켓·포지션 누락을 구분하고 보충 중 잠금에 실패하면 직전 예치도 취소함
#[test]
fn rejected_top_ups_preserve_cash_collateral_allocations_and_debt() {
    use radius_repo_types::Error;
    let f = F::wasm();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let before = snapshot(&f);
    assert_eq!(
        router.try_top_up(&f.a, &f.coll, &100, &100),
        Err(Ok(Error::UnknownMarket.into()))
    );
    assert_eq!(
        router.try_top_up(&f.a, &f.m, &100, &100),
        Err(Ok(Error::NoPosition.into()))
    );
    assert_eq!(snapshot(&f), before);
    f.open();
    let opened = snapshot(&f);
    assert!(router.try_top_up(&f.a, &f.m, &100, &101).is_err());
    assert_eq!(snapshot(&f), opened);
    let actions = soroban_sdk::vec![
        &f.e,
        BatchAction::Deposit(f.m.clone(), 100),
        BatchAction::Lock(f.m.clone(), 101)
    ];
    assert!(router.try_batch(&f.a, &actions).is_err());
    assert_eq!(snapshot(&f), opened);
    router.top_up(&f.a, &f.m, &100, &100);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10_100);
}
