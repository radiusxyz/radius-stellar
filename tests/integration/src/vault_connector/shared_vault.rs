//! 담보 볼트의 인출 조건과 여러 마켓이 공유하는 할당의 독립성을 검증함

use super::*;

// 준비. 승인된 볼트에 100을 예치하고 소유자 승인만 제공함
// 실행. 10을 직접 인출한 뒤 같은 금액을 Router 경유로 요청함
// 기대 결과. 직접 인출은 거절되어 100이 남고 Router 경유 시 90이 남음
#[test]
fn direct_cv_withdraw_cannot_bypass_router_health_check() {
    let f = F::wasm();
    let cv = CollateralClient::new(&f.e, &f.cv);
    cv.deposit(&100);
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.cv,
            fn_name: "withdraw",
            args: (10i128,).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(cv.try_withdraw(&10).is_err());
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 100);
    // Router의 계약 권한은 실제 호출로 충족하고, 소유자는 출금 트리만 승인한다.
    let inner = MockAuthInvoke {
        contract: &f.cv,
        fn_name: "withdraw",
        args: (10i128,).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "withdraw",
            args: (f.a.clone(), f.m.clone(), 10i128).into_val(&f.e),
            sub_invokes: &[inner],
        },
    }]);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.a, &f.m, &10);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 90);
}

// 준비. 정상 포지션에 1,000을 더 예치하고 10을 인출한 뒤 담보 가격을 낮춤
// 실행. 자유 담보 인출, 담보 보충, 보충과 인출을 묶은 거래를 순서대로 시도함
// 기대 결과. 보충만 성공하며 실패한 거래는 이전 할당과 보유자 잔액을 유지함
#[test]
fn unhealthy_withdraw_rolls_back_but_partial_top_up_succeeds() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let cv = CollateralClient::new(&f.e, &f.cv);
    cv.deposit(&1000);
    // 기존 채무가 건전하면 자유 담보 출금은 허용한다.
    r.withdraw(&f.a, &f.m, &10);
    assert!(f.market().check_account_status(&f.a));
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &Some(radius_price_adapter::PriceData {
            price: 50_000_000,
            timestamp: 1000,
        }),
    );
    assert!(!f.market().check_account_status(&f.a));
    let before = token::Client::new(&f.e, &f.coll).balance(&f.a);
    assert_eq!(
        r.try_withdraw(&f.a, &f.m, &10),
        Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
    );
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), before);
    r.top_up(&f.a, &f.m, &100, &100);
    assert_eq!(cv.allocation(&f.m), 10100);
    assert!(!f.market().check_account_status(&f.a));
    let actions = soroban_sdk::vec![
        &f.e,
        Deposit(f.m.clone(), 100),
        Lock(f.m.clone(), 100),
        Withdraw(f.m.clone(), 10)
    ];
    assert!(r.try_batch(&f.a, &actions).is_err());
    assert_eq!(cv.allocation(&f.m), 10100);
}

// 준비. 개설 후 담보 가격 피드의 응답을 제거함
// 실행. 담보 보충과 인출을 시도하고 만기에는 개설을 중지한 상태로 전액 상환과 인출을 묶음
// 기대 결과. 보충은 허용되고 채무가 남은 인출은 거절되며 전액 상환 후 10,200을 인출함
#[test]
fn missing_price_allows_cures_and_debt_free_exit_but_blocks_live_withdraw() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &None,
    );
    r.top_up(&f.a, &f.m, &100, &100);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 100), Lock(f.m.clone(), 50)],
    );
    assert!(r.try_withdraw(&f.a, &f.m, &1).is_err());
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10200)],
    );
    assert!(f.market().check_account_status(&f.a));
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
}

// 준비. 같은 대여자와 금리가 다른 두 마켓에서 볼트를 공유하고 가격 피드를 중단함
// 실행. 첫 마켓만 지정해 상환과 인출을 묶은 뒤 상환만 다시 시도함
// 기대 결과. 누락된 두 번째 마켓의 가격도 검사하므로 인출이 포함된 거래는 전부 취소됨
// 첫 마켓만 상환할 수 있고 두 번째 채무까지 갚으면 담보 20,000을 모두 인출할 수 있음
#[test]
fn omitted_shared_market_blocks_exit_and_rolls_back_repayment() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    f.open();
    let mut terms = f.market().config().params;
    terms.apr = 900;
    let (m2, lv2) = f.create(&terms);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(&f.a, &m2, &10000, &10000, &9000, &terms.maturity);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &None,
    );
    f.e.ledger().set_timestamp(terms.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    assert!(r
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)]
        )
        .is_err());
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 10000);
    r.batch(&f.a, &soroban_sdk::vec![&f.e, Repay(f.m.clone())]);
    assert!(f.market().position(&f.a).is_none());
    assert!(r.try_withdraw(&f.a, &f.m, &1).is_err());
    radius_repo_market::RepoMarketClient::new(&f.e, &m2).repay(&f.a, &f.a);
    r.withdraw(&f.a, &f.m, &20000);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 0);
}

// 담보 가격만 변경한다. 가격 단위는 이 테스트 피드의 소수점 8자리다.
fn set_boundary_collateral_price(f: &F, price: i128) {
    MockFeedClient::new(&f.e, &feed_of(f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.coll.clone()),
        &Some(radius_price_adapter::PriceData {
            price,
            timestamp: f.e.ledger().timestamp(),
        }),
    );
}

// 준비. 만기 채무 9,090과 차입 LTV 90.9%인 포지션에 자유 담보를 남김
// 실행. 담보 인정액이 채무와 같을 때, 더 작을 때, 조금 더 클 때 각각 10을 인출함
// 기대 결과. 마지막 경우에만 성공하며 실패한 경우에는 잔액과 할당을 복원함
#[test]
fn withdrawal_strict_ltv_boundary_and_fractional_headroom() {
    let f = F::oracle();
    set_boundary_collateral_price(&f, 101_000_000);
    let mut terms = f.market().config().params;
    terms.borrow_ltv = 9090;
    let (market, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv);
    r.open(&f.a, &market, &11000, &10000, &9000, &terms.maturity);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    assert_eq!(m.position(&f.a).unwrap().due, 9090);
    let token = token::Client::new(&f.e, &f.coll);
    let before = (token.balance(&f.a), token.balance(&f.cv), cv.unencumbered());
    for price in [100_000_000, 99_990_000] {
        set_boundary_collateral_price(&f, price);
        assert!(!m.check_account_status(&f.a));
        assert_eq!(
            r.try_withdraw(&f.a, &market, &10),
            Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
        );
        assert!(f.e.events().all().events().is_empty());
        assert_eq!(
            (token.balance(&f.a), token.balance(&f.cv), cv.unencumbered()),
            before
        );
        assert_eq!(cv.allocation(&market), 10000);
    }
    // 담보 가치 10001 × 90.9% = 9090.909 > 채무 9090.
    set_boundary_collateral_price(&f, 100_010_000);
    assert!(m.check_account_status(&f.a));
    r.withdraw(&f.a, &market, &10);
    assert_eq!(token.balance(&f.a), before.0 + 10);
    assert_eq!(cv.unencumbered(), before.2 - 10);
}

// 준비. 같은 볼트의 두 번째 마켓에서 채무와 담보 인정액이 같도록 가격을 설정함
// 실행. 첫 마켓의 전액 상환과 인출을 묶어 실행하고 가격을 올린 뒤 같은 거래를 재시도함
// 기대 결과. 한도와 같으면 첫 거래의 상태와 이벤트도 취소되고 여유가 생기면 첫 마켓만 종료됨
#[test]
fn equality_in_shared_market_rolls_back_repay_and_withdraw() {
    use radius_repo_router::BatchAction::*;
    let f = F::oracle();
    set_boundary_collateral_price(&f, 101_000_000);
    f.open();
    let mut terms = f.market().config().params;
    terms.borrow_ltv = 9090;
    let (other, lv) = f.create(&terms);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.open(&f.a, &other, &10000, &10000, &9000, &terms.maturity);
    f.e.ledger().set_timestamp(terms.maturity);
    MockFeedClient::new(&f.e, &feed_of(&f)).set(
        &radius_price_adapter::OracleAsset::Stellar(f.cash.clone()),
        &Some(radius_price_adapter::PriceData {
            price: 100_000_000,
            timestamp: terms.maturity,
        }),
    );
    set_boundary_collateral_price(&f, 100_000_000);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &f.cv);
    let cash = token::Client::new(&f.e, &f.cash);
    let coll = token::Client::new(&f.e, &f.coll);
    let before = (
        cash.balance(&f.a),
        cash.balance(&f.lv),
        coll.balance(&f.a),
        coll.balance(&f.cv),
    );
    assert_eq!(
        r.try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)]
        ),
        Err(Ok(radius_repo_types::Error::Undercollateralized.into()))
    );
    assert!(f.e.events().all().events().is_empty());
    assert_eq!(
        (
            cash.balance(&f.a),
            cash.balance(&f.lv),
            coll.balance(&f.a),
            coll.balance(&f.cv)
        ),
        before
    );
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(cv.allocation(&f.m), 10000);
    assert_eq!(cv.allocation(&other), 10000);
    assert_eq!(cv.unencumbered(), 0);
    // 동률을 벗어나면 같은 배치가 성공한다.
    set_boundary_collateral_price(&f, 100_010_000);
    r.batch(
        &f.a,
        &soroban_sdk::vec![&f.e, Repay(f.m.clone()), Withdraw(f.m.clone(), 10000)],
    );
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(cv.allocation(&other), 10000);
}

// 02 준비. 같은 보유자와 담보 자산으로 서로 다른 대여자의 마켓 A와 B를 구성함
// 실행. A에 10,000, B에 15,000을 잠근 뒤 만기에 A만 상환함
// 기대 결과. A의 채무와 할당은 0이 되고 B의 채무·할당·현금·대여자 지분은 유지됨
#[test]
fn distinct_lenders_repay_only_a() {
    use radius_collateral_vault::CollateralVaultClient;
    use radius_lending_vault::LendingVaultClient;
    use radius_repo_market::RepoMarketClient;

    // 기본 마켓 A의 대여자는 f.b이며 이미 100,000을 공급함
    let f = F::wasm();
    let a = f.market();
    let mut terms = a.config().params;
    terms.lender = f.third.clone();
    let (market_b, vault_b) = f.create(&terms);
    let b = RepoMarketClient::new(&f.e, &market_b);
    let lv_a = LendingVaultClient::new(&f.e, &f.lv);
    let lv_b = LendingVaultClient::new(&f.e, &vault_b);
    let cv = CollateralVaultClient::new(&f.e, &f.cv);
    let cash = token::Client::new(&f.e, &f.cash);
    let collateral = token::Client::new(&f.e, &f.coll);
    assert_ne!(a.config().params.lender, b.config().params.lender);
    assert_ne!(f.lv, vault_b);
    assert!(lv_a.balance(&f.b) > 0);
    lv_b.deposit(&20_000, &f.third, &f.third, &f.third);
    let lender_b_shares = lv_b.balance(&f.third);
    assert!(lender_b_shares > 0);

    f.open();
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market_b,
        &15_000,
        &15_000,
        &12_000,
        &terms.maturity,
    );
    for market in [&a, &b] {
        let config = market.config();
        let factory = CollateralVaultFactoryClient::new(&f.e, &config.vault_factory);
        assert_eq!(market.borrower(), Some(f.a.clone()));
        assert_eq!(
            factory.vault_of(&f.a, &config.params.collateral),
            Some(f.cv.clone())
        );
    }
    assert_eq!(cv.allocations().len(), 2);
    assert_eq!(cv.allocation(&f.m), 10_000);
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(a.position(&f.a).unwrap().due, 9_090);

    // 시간 경과로 인한 이자 변동이 없도록 같은 만기 시각에서 상환 전후를 비교함
    f.e.ledger().set_timestamp(terms.maturity);
    let position_b = b.position(&f.a).unwrap();
    let assert_b_unchanged = || {
        assert_eq!(b.position(&f.a).unwrap(), position_b);
        assert_eq!(b.debtOf(&f.a), 12_120);
        assert_eq!(cv.allocation(&market_b), 15_000);
        assert_eq!(lv_b.balance(&f.third), lender_b_shares);
        assert_eq!(lv_b.outstanding(), 12_120);
        assert_eq!(cash.balance(&vault_b), 8_000);
        assert_eq!(collateral.balance(&f.cv), 25_000);
    };
    assert_b_unchanged();
    assert_eq!(a.repay(&f.a, &f.a), 9_090);
    assert!(a.position(&f.a).is_none());
    assert_eq!(a.debtOf(&f.a), 0);
    assert_eq!(lv_a.outstanding(), 0);
    assert_eq!(cv.allocation(&f.m), 0);
    assert_eq!(cv.allocations().len(), 1);
    assert_eq!(cv.unencumbered(), 10_000);
    assert_b_unchanged();
}
