//! WASM으로 대여자와 차입자의 역할별 참여 자격 및 지분 수령 정책을 검증함
use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_permission_adapter::PermissionAdapterClient;
use radius_repo_types::Error;

// 담보와 현금에 별도 승인 기록이 없는 대여자가 생성·예치·mint·환매까지 수행함
#[test]
fn cash_sac_alone_allows_lending_but_not_receiving_collateral() {
    let f = F::wasm();
    let id = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let kyc = PermissionAdapterClient::new(&f.e, &id);
    kyc.revoke(&f.b, &f.coll);
    assert!(!kyc.is_address_whitelisted(&f.b, &f.cash));
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &false);
    let mut params = f.market().config().params;
    params.apr = 100;
    let (market, vault) = f.create(&params);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    assert!(factory.can_receive(&vault, &f.b));
    assert!(!factory.can_receive(&f.coll, &f.b));
    let lv = LendingVaultClient::new(&f.e, &vault);
    let initial = token::Client::new(&f.e, &f.cash).balance(&f.b);
    let shares = lv.deposit(&10000, &f.b, &f.b, &f.b);
    assert_eq!(lv.mint(&shares, &f.b, &f.b, &f.b), 10000);
    assert!(lv.try_deposit(&1, &f.third, &f.third, &f.third).is_err());
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &10000,
        &10000,
        &8000,
        &params.maturity,
    );
    f.e.ledger().set_timestamp(params.maturity);
    let paid = radius_repo_market::RepoMarketClient::new(&f.e, &market).repay(&f.a, &f.a);
    let received = lv.redeem(&(2 * shares), &f.b, &f.b, &f.b);
    assert!(received > 20000 && received <= 20000 + paid - 8000);
    assert_eq!(
        token::Client::new(&f.e, &f.cash).balance(&f.b),
        initial - 20000 + received
    );
}

// 담보 SAC와 KYC가 유효해도 현금 SAC 철회 시 자기 마켓의 지분 수령·입금은 불가함
#[test]
fn revoked_cash_cannot_fall_through_to_collateral_eligibility() {
    let f = F::wasm();
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let sac = token::StellarAssetClient::new(&f.e, &f.cash);
    let shares = lv.balance(&f.b);
    sac.set_authorized(&f.b, &false);
    assert!(factory.can_receive(&f.coll, &f.b));
    assert!(!factory.can_receive(&f.lv, &f.b));
    assert_eq!((lv.max_deposit(&f.b), lv.max_mint(&f.b)), (0, 0));
    assert!(lv.try_deposit(&1, &f.b, &f.b, &f.b).is_err());
    assert!(lv.try_mint(&SHARE_SCALE, &f.b, &f.b, &f.b).is_err());
    assert_eq!(lv.balance(&f.b), shares);
    sac.set_authorized(&f.b, &true);
    assert!(factory.can_receive(&f.lv, &f.b));
    assert!(lv.max_deposit(&f.b) > 0 && lv.max_mint(&f.b) > 0);
    lv.deposit(&1, &f.b, &f.b, &f.b);
}

// 하위 대여자도 상위 마켓의 차입자가 되면 기초 담보 승인과 KYC/KYB를 모두 재검사함
#[test]
fn lender_borrowing_against_shares_requires_live_base_approval() {
    let f = F::wasm();
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let id = registry.permission_adapter();
    let kyc = PermissionAdapterClient::new(&f.e, &id);
    let mut p = f.market().config().params;
    p.lender = f.third.clone();
    p.collateral = f.lv.clone();
    p.collateral_market = Some(f.m.clone());
    p.grace_period = 0;
    p.liquidation_ltv = 0;
    p.borrow_ltv -= 100;
    let (m, lv) = f.create(&p);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.third, &f.third, &f.third);
    let cv = f.share_vault(&f.b, &f.lv);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let amount = 10000 * SHARE_SCALE;
    kyc.revoke(&f.b, &f.coll);
    registry.can_lend(&f.b, &f.cash);
    assert_eq!(
        registry.try_can_borrow(&f.b, &f.lv),
        Err(Ok(Error::Ineligible))
    );
    assert!(router
        .try_open(&f.b, &m, &amount, &amount, &8000, &p.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &cv).allocation(&m), 0);
    kyc.set_approval(&f.b, &f.coll, &u64::MAX);
    router.open(&f.b, &m, &amount, &amount, &8000, &p.maturity);
    kyc.revoke(&f.b, &f.coll);
    assert!(router
        .try_open(&f.b, &m, &0, &0, &100, &p.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &cv).allocation(&m), amount);
    kyc.set_approval(&f.b, &f.coll, &u64::MAX);
    router.open(&f.b, &m, &0, &0, &100, &p.maturity);
}
