//! 포지션 개설, 추가 차입 및 실패 시 상태 복원을 검증함

use super::*;

// [유형: 실제 계약 혼합 통합 · 실패·롤백]
// 검증 대상: 최종 담보 검사 실패 시 담보·현금·포지션이 함께 롤백되는지 확인한다.
// 사전 조건: 담보와 대출 현금이 준비되어 있지만 최종 LTV를 통과하지 못하는 개시 조건을 만든다.
// 실행: 예치·잠금·현금 지급 이후 최종 검사에서 거부되도록 개시한다.
// 기대 결과: 같은 거래의 담보·현금·포지션 변경이 모두 취소된다.
#[test]
fn final_check_failure_reverts_collateral_cash_and_position() {
    let f = F::new();
    let r = RepoRouterClient::new(&f.e, &f.router);
    assert!(r
        .try_open(&f.a, &f.m, &1000, &1000, &9000, &(1000 + 30 * DAY))
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&f.a), 100_000);
    assert!(f.market().position(&f.a).is_none());
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 서명한 만기와 시장 만기의 일치 및 현금 자산 동결의 적용을 확인한다.
// 사전 조건: 서명한 만기·마켓 만기와 현금 SAC 승인 상태를 바꿀 수 있는 환경을 준비한다.
// 실행: 만기 불일치와 현금 동결 상태에서 개시를 시도한다.
// 기대 결과: 잘못된 만기나 전송 불가 현금으로 포지션이 남지 않는다.
#[test]
fn signed_maturity_and_asset_freeze_are_enforced() {
    let f = F::new();
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1001 + 30 * DAY))
        .is_err());
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.a, &false);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 3단계 포지션을 실제로 열고 원담보 토큰이 최하단 볼트에만 남는지 확인한다.
// 사전 조건: 기초 SAC와 두 단계의 LV 지분 담보 볼트를 준비한다.
// 실행: 동일 만기와 단계별 감소 LTV로 세 포지션을 실제 개시한다.
// 기대 결과: 위 단계에는 지분만 이동하고 원담보는 최하단 볼트에 유지된다.
#[test]
fn three_actual_open_positions_keep_original_tokens_at_the_bottom() {
    let f = F::new();
    f.open();
    let mut p = f.market().config().params;
    p.collateral = f.lv.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.lender = f.third.clone();
    p.borrow_ltv -= 100;
    p.apr = 1;
    let (m2, lv2) = f.create(&p);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
    let bcv = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &m2,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &p.maturity,
    );
    let d = Address::generate(&f.e);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&d, &true);
    let u = token::StellarAssetClient::new(&f.e, &f.cash);
    u.set_authorized(&d, &true);
    let permission = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &permission);
    kyc.set_approval(&d, &f.coll, &u64::MAX);
    kyc.set_approval(&d, &f.cash, &u64::MAX);
    u.mint(&d, &100000);
    p.collateral = lv2.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    p.lender = d.clone();
    p.borrow_ltv -= 100;
    let (m3, lv3) = f.create(&p);
    LendingClient::new(&f.e, &lv3).deposit(&20000, &d, &d, &d);
    let ccv = f.share_vault(&f.third, &lv2);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.third,
        &m3,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &7000,
        &p.maturity,
    );
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&bcv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&ccv), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m2).debtOf(&f.b) > 0);
    assert!(radius_repo_market::RepoMarketClient::new(&f.e, &m3).debtOf(&f.third) > 0);
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 만료된 시장과 등록되지 않은 담보 출처로 개시·생성할 수 없는지 검사한다.
// 사전 조건: 만료된 조건과 미등록 담보 출처를 준비한다.
// 실행: 새 마켓 생성과 포지션 개시를 시도한다.
// 기대 결과: 시간 또는 출처 검사를 우회할 수 없다.
#[test]
fn expired_markets_and_unregistered_sources_cannot_open_or_create() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.collateral = f.router.clone();
    p.collateral_market = MarketFactoryClient::new(&f.e, &f.factory).share_market(&p.collateral);
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
    f.e.ledger().set_timestamp(1000 + 30 * DAY);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &(1000 + 30 * DAY))
        .is_err());
}

// [유형: 전체 WASM 통합]
// 검증 대상: 실제 WASM 배치에서 개시·상환·인출을 실행하고 정상 종료 상태를 확인한다.
// 사전 조건: 실제 Router WASM과 팩토리 배포 계약을 연결한다.
// 실행: 배치 개시와 이어지는 상환·인출을 실행한다.
// 기대 결과: 허용된 호출 조합으로 거래가 종료되고 잔고·채무·할당이 맞는다.
#[test]
fn batch_open_repay_withdraw_wasm() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.batch(
        &f.a,
        &soroban_sdk::vec![
            &f.e,
            Deposit(f.m.clone(), 10000),
            Lock(f.m.clone(), 10000),
            Open(f.m.clone(), 9000, 1000 + 30 * DAY)
        ],
    );
    assert_eq!(f.market().debtOf(&f.a), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)],
    );
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
}

// [유형: 전체 WASM 통합 · 실패·롤백]
// 검증 대상: 최종 건전성 실패와 포지션 없는 잠금은 배치의 앞선 상태 변경까지 되돌린다.
// 사전 조건: 최종 LTV 실패 배치와 포지션을 만들지 않는 잠금 배치를 준비한다.
// 실행: 각 배치를 실행한다.
// 기대 결과: 미완성 포지션이나 고립된 할당을 남기지 않고 앞선 변경도 취소한다.
#[test]
fn batch_final_failure_and_orphan_lock_roll_back() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    for actions in [
        soroban_sdk::vec![
            &f.e,
            Deposit(f.m.clone(), 10000),
            Lock(f.m.clone(), 10000),
            Open(f.m.clone(), 9900, 1000 + 30 * DAY)
        ],
        soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 10000), Lock(f.m.clone(), 10000)],
    ] {
        assert!(r.try_batch(&f.a, &actions).is_err());
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), 1_000_000);
        assert!(f.market().position(&f.a).is_none());
    }
}

// [유형: 최소 채무와 상태 복원]
// 개시 P2가 Config의 최소 채무보다 작으면 예치·잠금·지급이 모두 되돌아간다.
// 설정을 낮춰도 기존 마켓에는 적용되지 않으며 새 마켓에만 적용된다.
#[test]
fn protocol_config_min_debt_rejects_open_and_preserves_existing_terms() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 9000,
            day_count_basis: 360,
        },
    );
    let mut params = f.market().config().params;
    params.apr = 1;
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let collateral = token::Client::new(&f.e, &f.coll);
    let before = collateral.balance(&f.a);
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &8000, &params.maturity)
        .is_err());
    assert_eq!(collateral.balance(&f.a), before);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&lv), 20000);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 1,
            day_count_basis: 360,
        },
    );
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &8000, &params.maturity)
        .is_err());
    router.open(&f.a, &market, &10000, &10000, &9000, &params.maturity);
    f.e.ledger().set_timestamp(
        f.e.ledger().timestamp().max(
            radius_repo_market::RepoMarketClient::new(&f.e, &market)
                .config()
                .params
                .maturity,
        ),
    );
    radius_repo_market::RepoMarketClient::new(&f.e, &market).repay(&f.a, &f.a);
}

// [전체 WASM: 추가 차입 경계] 만기 직전 추가 차입은 허용하고 정확한 만기부터 거부하며 채무는 만기에 고정된다.
#[test]
fn additional_draw_closes_at_maturity_and_interest_stops_accruing() {
    let f = F::wasm();
    f.open();
    let m = f.market();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let maturity = m.config().params.maturity;
    f.e.ledger().set_timestamp(maturity - 1);
    assert!(!m.isMatured());
    router.open(&f.a, &f.m, &0, &0, &1, &maturity);
    let position = m.position(&f.a).unwrap();
    assert_eq!(position.principal, 9001);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = (cash.balance(&f.a), cash.balance(&f.lv));
    for timestamp in [maturity, maturity + 1, maturity + 365 * DAY] {
        f.e.ledger().set_timestamp(timestamp);
        assert!(m.isMatured());
        assert_eq!(
            router.try_open(&f.a, &f.m, &0, &0, &1, &maturity),
            Err(Ok(radius_repo_types::Error::Maturity.into()))
        );
        assert_eq!(m.position(&f.a), Some(position.clone()));
        assert_eq!(m.debtOf(&f.a), position.due);
        assert_eq!((cash.balance(&f.a), cash.balance(&f.lv)), before);
    }
    m.repay(&f.a, &f.third);
    assert_eq!(m.debtOf(&f.a), 0);
    assert!(m.position(&f.a).is_none());
}

// [전체 WASM] 실패한 첫 개시는 차입자를 고정하지 않으며, 성공 뒤 상환해도 다른 차입자로 바뀌지 않는다.
#[test]
fn first_successful_borrower_is_sticky_and_failed_open_rolls_back() {
    let f = F::wasm();
    let m = f.market();
    let router = RepoRouterClient::new(&f.e, &f.router);
    let maturity = m.config().params.maturity;
    assert_eq!(m.borrower(), None);
    assert!(router
        .try_open(&f.a, &f.m, &100, &100, &9000, &maturity)
        .is_err());
    assert_eq!(m.borrower(), None);
    assert_eq!(m.position(&f.a), None);
    // 다른 참여자의 실제 담보 볼트를 준비한다.
    let vf = CollateralVaultFactoryClient::new(&f.e, &f.vf);
    let cv = vf.vault_address(&f.third, &f.coll);
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    sac.set_authorized(&cv, &true);
    vf.deploy(&f.third, &f.coll);
    sac.mint(&f.third, &10000);
    router.open(&f.third, &f.m, &10000, &10000, &9000, &maturity);
    assert_eq!(m.borrower(), Some(f.third.clone()));
    assert!(router
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.third, &f.third);
    assert_eq!(m.borrower(), Some(f.third.clone()));
    assert!(router
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
}

// [유형: 실제 WASM 첫 차입] 현금 101의 50%는 올림한 51. 실패 시 담보·차입자 고정도 취소된다.
#[test]
fn first_draw_rounds_up_and_uses_cash_before_payout() {
    let f = F::wasm();
    let mut request = radius_repo_types::MarketRequest::from(&f.market().config().params);
    request.min_first_draw_bps = 5000;
    let (m, lv) = MarketFactoryClient::new(&f.e, &f.factory).create_market(&request);
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&lv, &true);
    let lending = LendingClient::new(&f.e, &lv);
    lending.deposit(&101, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let market = radius_repo_market::RepoMarketClient::new(&f.e, &m);
    assert!(router
        .try_open(&f.a, &m, &100, &100, &50, &request.maturity)
        .is_err());
    assert_eq!(market.borrower(), None);
    assert_eq!(market.position(&f.a), None);
    assert_eq!(lending.available_cash(), 101);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&m), 0);
    router.open(&f.a, &m, &100, &100, &51, &request.maturity);
    assert_eq!(market.borrower(), Some(f.a.clone()));
    assert_eq!(market.position(&f.a).unwrap().principal, 51);
    assert_eq!(lending.available_cash(), 50);
}

// [원금 하한] P2가 최소 채무에 도달해도 첫 지급 원금이 부족하면 전체 거래를 취소한다.
#[test]
fn first_draw_min_debt_uses_principal_not_interest() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    pc.set_lending_asset(
        &f.cash,
        &radius_repo_types::LendingPolicy {
            min_debt: 20,
            day_count_basis: 360,
        },
    );
    let params = f.market().config().params;
    let (market, lv) = f.create(&params);
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&lv, &true);
    LendingClient::new(&f.e, &lv).deposit(&100, &f.b, &f.b, &f.b);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let r = RepoRouterClient::new(&f.e, &f.router);
    // 현금 비율 하한은 1이며 P2=20. min_debt만이 원금 19를 거부하는 조건이다.
    assert!(r
        .try_open(&f.a, &market, &100, &100, &19, &params.maturity)
        .is_err());
    assert_eq!(m.position(&f.a), None);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    r.open(&f.a, &market, &100, &100, &20, &params.maturity);
    assert_eq!(m.debtOf(&f.a), 20);
    assert_eq!(m.position(&f.a).unwrap().due, 21);
}

// [추가 차입] 서로 다른 실행 시각의 가중합으로 한 번만 올림하며 최소 차입 기준은 재적용하지 않는다.
#[test]
fn additional_draw_weights_interest_and_reconciles_vault() {
    use radius_repo_router::BatchAction;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let m = f.market();
    let maturity = m.config().params.maturity;
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    r.open(&f.a, &f.m, &10000, &10000, &1000, &maturity);
    f.e.ledger().set_timestamp(1000 + 15 * DAY);
    // 최소 원금 10보다 작은 추가 차입도 허용하며 추가 담보 없이 기존 배정분을 사용한다.
    r.open(&f.a, &f.m, &0, &0, &9, &maturity);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, BatchAction::Open(f.m.clone(), 1, maturity)],
    );
    assert_eq!(m.position(&f.a).unwrap().principal, 1010);
    // 1000의 30일 이자 10 + 10의 15일 이자 0.05 → 전체 이자 올림 11.
    assert_eq!(m.debtOf(&f.a), 1015);
    assert_eq!(m.position(&f.a).unwrap().due, 1021);
    assert_eq!(lv.position_due(&f.a), 1021);
    assert_eq!(lv.available_cash(), 100000 - 1010);
    f.e.ledger().set_timestamp(m.config().params.maturity);
    m.repay(&f.a, &f.a);
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(lv.position_due(&f.a), 0);
    assert_eq!(lv.available_cash(), 100011);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [추가 차입 실패] 최종 LTV 초과·만기 도달은 기존 채무와 현금을 그대로 보존한다.
#[test]
fn additional_draw_failure_restores_existing_position() {
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let m = f.market();
    let maturity = m.config().params.maturity;
    r.open(&f.a, &f.m, &10000, &10000, &1000, &maturity);
    let before = m.position(&f.a);
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let cash = lv.available_cash();
    assert!(r.try_open(&f.a, &f.m, &0, &0, &9000, &maturity).is_err());
    assert_eq!(m.position(&f.a), before);
    assert_eq!(lv.position_due(&f.a), 1010);
    assert_eq!(lv.available_cash(), cash);
    // 별도 거래의 발행자 회수 후 추가 잠금 없는 차입도 실제 담보 부족을 검출한다.
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &9900);
    assert!(r.try_open(&f.a, &f.m, &0, &0, &1, &maturity).is_err());
    assert_eq!(m.position(&f.a), before);
    assert_eq!(lv.available_cash(), cash);
    f.e.ledger().set_timestamp(maturity);
    assert!(r.try_open(&f.a, &f.m, &0, &0, &1, &maturity).is_err());
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.a, &f.a);
    assert_eq!(lv.available_cash(), 100010);
}
