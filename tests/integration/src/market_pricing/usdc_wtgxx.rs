//! USDC–WTGXX 파일럿. 두 로컬 SAC로 지갑 잔액과 승인 조건을 재현함.
//! 실제 WisdomTree 승인, 지갑 서명 및 Testnet 거래는 이 테스트에 포함하지 않음.
use super::*;
use radius_repo_types::{Error, LendingPolicy};

#[test]
fn usdc_wtgxx_pilot_from_funding_to_redemption() {
    const UNIT: i128 = 10_000_000;
    const DEPOSIT: i128 = 10 * UNIT;
    const DRAW: i128 = 8 * UNIT;
    const DUE: i128 = 80_800_000; // 8 USDC + 연 12% × 30/360일 이자

    let f = F::wasm();
    let cash = token::Client::new(&f.e, &f.cash);
    let coll = token::Client::new(&f.e, &f.coll);
    let circle = token::StellarAssetClient::new(&f.e, &f.cash);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    assert_eq!((cash.decimals(), coll.decimals()), (7, 7));
    // 공용 테스트 환경의 초기 잔액을 포함해 alice 20/20, bob 40 USDC로 맞춤
    circle.mint(&f.a, &(20 * UNIT - cash.balance(&f.a)));
    circle.mint(&f.b, &(40 * UNIT - cash.balance(&f.b)));
    issuer.mint(&f.a, &(20 * UNIT - coll.balance(&f.a)));
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(
        &f.e,
        &registry.permission_adapter(),
    );
    kyc.revoke(&f.a, &f.coll);
    kyc.revoke(&f.b, &f.coll);
    issuer.set_authorized(&f.cv, &false);
    issuer.set_authorized(&f.b, &false);
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config).set_lending_asset(
        &f.cash,
        &LendingPolicy {
            min_debt: UNIT / 10,
            day_count_basis: 360,
        },
    );

    // 차입자 미지정 마켓에서 대여자는 현금 보유 승인만으로 공급함
    let terms = f.market().config().params;
    assert_eq!(terms.maturity - f.e.ledger().timestamp(), 30 * DAY);
    assert_eq!(terms.apr, 1200);
    let (market, lv) = f.create(&terms);
    let lender = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    let shares = lender.deposit(&DEPOSIT, &f.b, &f.b, &f.b);
    assert_eq!(cash.balance(&f.b), 30 * UNIT);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let vault = CollateralClient::new(&f.e, &f.cv);
    let blocked = || {
        assert!(router
            .try_open(&f.a, &market, &DEPOSIT, &DEPOSIT, &DRAW, &terms.maturity)
            .is_err());
        assert!(m.position(&f.a).is_none());
        assert_eq!(vault.allocation(&market), 0);
        assert_eq!((coll.balance(&f.a), coll.balance(&f.cv)), (20 * UNIT, 0));
        assert_eq!(
            (cash.balance(&f.a), cash.balance(&lv)),
            (20 * UNIT, DEPOSIT)
        );
    };
    // 두 승인 조건을 하나씩 충족하지 못할 때도 거래 전체가 원복됨
    issuer.set_authorized(&f.cv, &true);
    blocked();
    kyc.set_approval(&f.a, &f.coll, &u64::MAX);
    issuer.set_authorized(&f.cv, &false);
    blocked();
    issuer.set_authorized(&f.cv, &true);
    router.open(&f.a, &market, &DEPOSIT, &DEPOSIT, &DRAW, &terms.maturity);
    assert_eq!(vault.allocation(&market), DEPOSIT);
    assert_eq!(m.position(&f.a).unwrap().due, DUE);
    assert_eq!(cash.balance(&f.a), 28 * UNIT);
    f.e.ledger().set_timestamp(terms.maturity - 1);
    assert_eq!(m.try_repay(&f.a, &f.a), Err(Ok(Error::NotMatured.into())));
    f.e.ledger().set_timestamp(terms.maturity);
    assert_eq!(m.repay(&f.a, &f.a), DUE);
    assert_eq!((m.debtOf(&f.a), vault.allocation(&market)), (0, 0));
    router.withdraw(&f.a, &market, &DEPOSIT);
    assert_eq!((coll.balance(&f.a), coll.balance(&f.cv)), (20 * UNIT, 0));
    assert_eq!(cash.balance(&f.a), 20 * UNIT + DRAW - DUE);

    // 가상 지분에 따른 환매 내림 후 최소 단위 하나가 남음
    assert_eq!(
        lender.redeem(&shares, &f.b, &f.b, &f.b),
        DEPOSIT + DUE - DRAW - 1
    );
    assert_eq!((lender.total_supply(), cash.balance(&lv)), (0, 1));
    assert_eq!(cash.balance(&f.b), 40 * UNIT + DUE - DRAW - 1);
}
