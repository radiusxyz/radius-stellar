// 로컬 원장의 실제 계약으로 청산 견적과 서명 한도, 권한, 자산 보존을 검증함
use super::*;
use radius_repo_types::{Error, LiquidationRequest, Trigger};
fn request(f: &F, who: &Address) -> LiquidationRequest {
    LiquidationRequest {
        holder: f.a.clone(),
        liquidator: who.clone(),
        recipient: who.clone(),
        max_cash: 9090,
        max_shares: 0,
        min_seized: 0,
    }
}
#[test]
fn deadlines_priority_and_exact_payment_limits() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let m = f.market();
    let opens = m.liquidation_opens_at();
    let public = m.public_liquidation_opens_at();
    let mut lender = request(&f, &f.b);
    let third = request(&f, &f.third);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let cash = token::Client::new(&f.e, &f.cash);
    let state = || {
        (
            m.position(&f.a),
            cv.allocation(&f.m),
            cash.balance(&f.b),
            cash.balance(&f.lv),
        )
    };
    let before = state();
    f.e.ledger().set_timestamp(opens - 1);
    assert_eq!(
        r.try_preview_liquidation(&f.m, &lender),
        Err(Ok(Error::NotLiquidatable.into()))
    );
    for time in [opens, opens + 1, public - 1] {
        f.e.ledger().set_timestamp(time);
        let q = r.preview_liquidation(&f.m, &lender);
        assert_eq!(
            (q.trigger, q.due, q.cash, q.seized),
            (Trigger::Maturity, 9090, 9090, 9275)
        );
        assert_eq!(
            r.try_preview_liquidation(&f.m, &third),
            Err(Ok(Error::Priority.into()))
        );
    }
    f.e.ledger().set_timestamp(public);
    assert_eq!(
        r.preview_liquidation(&f.m, &third).trigger,
        Trigger::Maturity
    );
    f.e.ledger().set_timestamp(public + 1);
    assert_eq!(
        r.preview_liquidation(&f.m, &third).trigger,
        Trigger::Maturity
    );
    lender.max_cash = 9089;
    assert!(r.try_preview_liquidation(&f.m, &lender).is_err());
    lender.max_cash = 9090;
    lender.min_seized = 9276;
    assert!(r.try_preview_liquidation(&f.m, &lender).is_err());
    lender.min_seized = 9275;
    lender.max_shares = 1000 * SHARE_SCALE;
    let mixed = r.preview_liquidation(&f.m, &lender);
    assert_eq!(mixed.shares_burned, lender.max_shares);
    assert_eq!(mixed.cash + mixed.share_payment, 9090);
    assert_eq!(mixed.share_payment, 1000);
    assert_eq!(state(), before);
}
#[test]
fn margin_precedes_maturity_and_rechecks_recipient() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let mut req = request(&f, &f.third);
    issuer.clawback(&f.cv, &1000);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    for at in [1001, f.market().liquidation_opens_at()] {
        f.e.ledger().set_timestamp(at);
        let q = r.preview_liquidation(&f.m, &req);
        assert_eq!((q.trigger, q.seized), (Trigger::Margin, 9000));
    }
    assert!(r.try_preview_liquidation(&f.m, &request(&f, &f.a)).is_err());
    req.recipient = f.cv.clone();
    assert!(r.try_preview_liquidation(&f.m, &req).is_err());
    req.recipient = f.third.clone();
    issuer.set_authorized(&f.third, &false);
    assert!(r.try_preview_liquidation(&f.m, &req).is_err());
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
}
#[test]
fn zero_allocation_still_requires_full_payment() {
    let f = F::wasm();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &10000);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let mut req = request(&f, &f.third);
    let q = r.preview_liquidation(&f.m, &req);
    assert_eq!((q.cash, q.seized), (9090, 0));
    req.min_seized = 1;
    assert!(r.try_preview_liquidation(&f.m, &req).is_err());
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
}

// 로컬 원장에서 Router와 Factory가 배포한 Market·Vault의 WASM을 연결함
#[test]
fn local_margin_cash_settlement_and_no_replay() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let req = request(&f, &f.third);
    let coll = token::Client::new(&f.e, &f.coll);
    let cash = token::Client::new(&f.e, &f.cash);
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    issuer.clawback(&f.cv, &1000);
    let cv = CollateralClient::new(&f.e, &f.cv);
    let before = cash.balance(&f.third);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    let preview = r.preview_liquidation(&f.m, &req);
    f.e.mock_auths(&[]);
    assert!(r.try_liquidate(&f.m, &req).is_err());
    assert!(f.market().try_settle_direct(&req).is_err());
    // 금액·수령자와 하위 호출 전체를 묶은 승인 한 건만 허용함
    let transfers = [MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (&f.third, &f.lv, 9090i128).into_val(&f.e),
        sub_invokes: &[],
    }];
    let payments = [MockAuthInvoke {
        contract: &f.lv,
        fn_name: "settle_direct",
        args: (&req, &preview, 91000i128).into_val(&f.e),
        sub_invokes: &transfers,
    }];
    let settlements = [MockAuthInvoke {
        contract: &f.m,
        fn_name: "settle_direct",
        args: (&req,).into_val(&f.e),
        sub_invokes: &payments,
    }];
    let root = MockAuthInvoke {
        contract: &f.router,
        fn_name: "liquidate",
        args: (&f.m, &req).into_val(&f.e),
        sub_invokes: &settlements,
    };
    let approved = [MockAuth {
        address: &f.third,
        invoke: &root,
    }];
    let mut other = req.clone();
    other.recipient = f.b.clone();
    f.e.mock_auths(&approved);
    assert!(r.try_liquidate(&f.m, &other).is_err());
    f.e.mock_auths(&approved);
    let q = r.liquidate(&f.m, &req);
    // SDK의 전체 테스트 환경 구성 비용과 구분해 실제 최상위 호출 비용을 검사함
    let used = f.e.cost_estimate().resources();
    assert!(used.instructions > 0 && used.instructions <= 100_000_000);
    assert!(used.mem_bytes > 0 && used.mem_bytes <= 40 * 1024 * 1024);
    let auths = f.e.auths();
    assert_eq!(auths.len(), 1);
    f.e.mock_all_auths();
    assert_eq!(auths[0].0, f.third);
    assert_eq!(q, preview);
    assert_eq!((q.seized, q.cash), (9000, 9090));
    assert_eq!(cash.balance(&f.third), before - 9090);
    assert_eq!(cash.balance(&f.lv), 100090);
    assert_eq!(coll.balance(&f.third), 9000);
    assert_eq!(f.market().position(&f.a), None);
    assert_eq!(cv.allocation(&f.m), 0);
    assert!(r.try_liquidate(&f.m, &req).is_err());
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    assert!(f.market().try_repay(&f.a, &f.a).is_err());
}

#[test]
fn local_rechecks_price_and_payment_after_preview() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let mut req = request(&f, &f.third);
    let cash = token::Client::new(&f.e, &f.cash);
    let cv = CollateralClient::new(&f.e, &f.cv);
    f.e.ledger()
        .set_timestamp(f.market().public_liquidation_opens_at());
    req.min_seized = r.preview_liquidation(&f.m, &req).seized;
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    issuer.set_authorized(&req.recipient, &false);
    assert!(r.try_liquidate(&f.m, &req).is_err());
    assert!(f.e.events().all().events().is_empty());
    issuer.set_authorized(&req.recipient, &true);
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &1000);
    assert!(r.try_liquidate(&f.m, &req).is_err());
    req.min_seized = 0;
    cash.transfer(&f.third, &f.b, &cash.balance(&f.third));
    assert!(r.try_liquidate(&f.m, &req).is_err());
    assert_eq!(cv.allocation(&f.m), 9000);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_eq!(cash.balance(&f.lv), 91000);
}

#[test]
fn local_zero_collateral_and_mixed_shares() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let mut req = request(&f, &f.b);
    req.max_shares = 1000 * SHARE_SCALE;
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    let before = lv.balance(&f.b);
    token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &10000);
    let q = r.liquidate(&f.m, &req);
    assert_eq!(q.seized, 0);
    assert_eq!(q.cash + q.share_payment, q.due);
    assert_eq!(q.shares_burned, req.max_shares);
    assert_eq!(lv.balance(&f.b), before - q.shares_burned);
    assert_eq!(lv.available_cash(), 91000 + q.cash);
    assert_eq!(lv.outstanding(), 0);
}

#[test]
fn local_repledge_collects_cash_before_discount() {
    let f = F::wasm();
    f.open();
    let mut t = f.market().config().params;
    t.collateral = f.lv.clone();
    t.collateral_market = Some(f.m.clone());
    t.grace_period = 0;
    t.liquidation_ltv = 0;
    t.lender = f.third.clone();
    t.borrow_ltv = 9100;
    let (m, lv) = f.create(&t);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.third, &f.third, &f.third);
    let cv = f.share_vault(&f.b, &f.lv);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let shares = 10000 * SHARE_SCALE;
    r.open(&f.b, &m, &shares, &shares, &8000, &t.maturity);
    let mut req = request(&f, &f.third);
    req.holder = f.b.clone();
    req.max_cash = 0;
    f.e.ledger()
        .set_timestamp(f.market().liquidation_opens_at());
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.third);
    let q = r.liquidate(&m, &req);
    assert_eq!(q.lower_cash, q.due);
    assert_eq!((q.cash, q.seized, q.shares_burned), (0, 0, 0));
    assert_eq!(cash.balance(&f.third), before);
    assert_eq!(cash.balance(&lv), 12000 + q.due);
    assert_eq!(cash.balance(&f.lv), 91000 - q.due);
    assert_eq!(CollateralClient::new(&f.e, &cv).allocation(&m), 0);
    assert_eq!(
        LendingClient::new(&f.e, &f.lv).balance(&cv),
        shares - q.lower_shares
    );
}

// 하위 LV에 현금 1,000만 남겨 일부만 회수함. 나머지 채무에만 할인 적용함
#[test]
fn local_partial_lower_cash_is_not_discounted_or_collected_twice() {
    let f = F::wasm();
    f.open();
    let lower = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    lower.withdraw(&90000, &f.b, &f.b, &f.b);
    let mut t = f.market().config().params;
    t.collateral = f.lv.clone();
    t.collateral_market = Some(f.m.clone());
    t.grace_period = 0;
    t.liquidation_ltv = 0;
    t.lender = f.third.clone();
    t.borrow_ltv = 9100;
    let (m, lv) = f.create(&t);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.third, &f.third, &f.third);
    let cv = f.share_vault(&f.b, &f.lv);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let shares = 10000 * SHARE_SCALE;
    r.open(&f.b, &m, &shares, &shares, &8000, &t.maturity);
    let mut req = request(&f, &f.third);
    req.holder = f.b.clone();
    f.e.ledger()
        .set_timestamp(f.market().liquidation_opens_at());
    let pre = r.preview_liquidation(&m, &req);
    assert_eq!(pre.lower_cash, 1000);
    assert_eq!(pre.cash, 7080);
    let expected = 7080 * (shares + SHARE_SCALE - pre.lower_shares) * 10000 / (9091 * 9800);
    assert_eq!(pre.seized, expected);
    let cash = token::Client::new(&f.e, &f.cash);
    let saved = cash.balance(&f.third);
    cash.transfer(&f.third, &f.a, &saved);
    assert!(r.try_liquidate(&m, &req).is_err());
    assert_eq!(lower.available_cash(), 1000);
    assert_eq!(lower.balance(&cv), shares);
    cash.transfer(&f.a, &f.third, &saved);
    assert_eq!(r.liquidate(&m, &req), pre);
    assert_eq!(lower.available_cash(), 0);
    assert_eq!(lower.balance(&f.third), expected);
    assert_eq!(lower.balance(&cv), shares - pre.lower_shares - expected);
    assert_eq!(cash.balance(&f.third), saved - 7080);
    assert_eq!(cash.balance(&lv), 20080);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
}

#[test]
fn local_deferred_fee_and_release_after_liquidation() {
    let f = F::wasm();
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&1000, &Some(f.third.clone()));
    let t = f.market().config().params;
    let (market, lv) = f.create(&t);
    let v = radius_lending_vault::LendingVaultClient::new(&f.e, &lv);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let r = RepoRouterClient::new(&f.e, &f.router);
    v.deposit(&20000, &f.b, &f.b, &f.b);
    r.open(&f.a, &market, &10000, &10000, &9000, &t.maturity);
    f.e.ledger().set_timestamp(m.liquidation_opens_at());
    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    issuer.set_authorized(&f.third, &false);
    let req = request(&f, &f.b);
    let q = r.liquidate(&market, &req);
    assert_eq!((q.fee, q.seized), (9, 9275));
    assert_eq!(v.deferred_fees(), 9);
    assert_eq!(v.available_cash(), 20081);
    let cv = CollateralClient::new(&f.e, &f.cv);
    assert_eq!(cv.allocation(&market), 0);
    assert_eq!(cv.recorded_free(), 725);
    issuer.set_authorized(&f.third, &true);
    assert_eq!(m.collect_fees(), 9);
    assert_eq!(m.collect_fees(), 0);
    assert_eq!(v.deferred_fees(), 0);
    assert_eq!(v.available_cash(), 20081);
}

// 가격 오류가 담보 부족으로 해석되지 않으며, 가격이 없어도 정상 만기 상환은 가능함
#[test]
fn unavailable_quote_keeps_debt_and_maturity_repayment_open() {
    use radius_price_adapter::{OracleAsset, PriceData};
    let f = F::oracle();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let req = request(&f, &f.b);
    let feed = MockFeedClient::new(&f.e, &feed_of(&f));
    let key = OracleAsset::Stellar(f.cash.clone());
    for data in [
        None,
        Some(PriceData {
            price: 0,
            timestamp: 1000,
        }),
        Some(PriceData {
            price: 100000000,
            timestamp: 1001,
        }),
    ] {
        feed.set(&key, &data);
        assert!(r.try_preview_liquidation(&f.m, &req).is_err());
        assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    }
    f.e.ledger()
        .set_timestamp(f.market().liquidation_opens_at());
    assert!(r.try_preview_liquidation(&f.m, &req).is_err());
    assert_eq!(f.market().repay(&f.a, &f.a), 9090);
}

// 하위 채권의 회수 한도가 3단계까지 전파되며 임계값 판정은 가격 회복 후 정상화됨
#[test]
fn three_levels_reprice_after_collateral_loss_and_recovery() {
    let f = F::wasm();
    f.open();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let mut t = f.market().config().params;
    t.grace_period = 0;
    t.liquidation_ltv = 0;
    t.lender = f.third.clone();
    t.collateral = f.lv.clone();
    t.collateral_market = Some(f.m.clone());
    t.borrow_ltv = 9100;
    let (m2, lv2) = f.create(&t);
    LendingClient::new(&f.e, &lv2).deposit(&20000, &f.third, &f.third, &f.third);
    f.share_vault(&f.b, &f.lv);
    let pledged = 10000 * SHARE_SCALE;
    r.open(&f.b, &m2, &pledged, &pledged, &8900, &t.maturity);
    let fourth = Address::generate(&f.e);
    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    issuer.set_authorized(&fourth, &true);
    issuer.mint(&fourth, &20000);
    t.lender = fourth.clone();
    t.collateral = lv2.clone();
    t.collateral_market = Some(m2.clone());
    t.borrow_ltv = 9000;
    let (m3, lv3) = f.create(&t);
    LendingClient::new(&f.e, &lv3).deposit(&20000, &fourth, &fourth, &fourth);
    f.share_vault(&f.third, &lv2);
    r.open(&f.third, &m3, &pledged, &pledged, &8000, &t.maturity);
    let bottom = token::StellarAssetClient::new(&f.e, &f.coll);
    let third = radius_repo_market::RepoMarketClient::new(&f.e, &m3);
    assert_eq!(third.liquidation_status(&f.third).collateral_value, 10000);
    // 1단계 현금을 모두 인출 가능한 범위에서 줄여 손실이 상위 마켓으로 전파되도록 함
    let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    lv.withdraw(&90000, &f.b, &f.b, &f.b);
    bottom.clawback(&f.cv, &9000);
    // 1단계 1,000 + 1,000. 2단계 11,100 + min(8,900, 2,000). 3단계 지분 50%
    let risk = third.liquidation_status(&f.third);
    assert_eq!(risk.collateral_value, 6550);
    assert!(risk.liquidatable);
    // 손실 뒤 예치 지분 내림과 잠금 지분 올림을 감안해 최소 단위 하나를 추가 예치함
    r.top_up(&f.a, &f.m, &9001, &9000);
    let restored = third.liquidation_status(&f.third);
    assert_eq!(restored.collateral_value, 10000);
    assert!(!restored.liquidatable);
    // 최상위 청산이 하위 두 대출을 대신 정산하지 않음
    f.e.ledger().set_timestamp(third.liquidation_opens_at());
    let mut req = request(&f, &fourth);
    req.holder = f.third.clone();
    req.max_cash = 0;
    let q = r.liquidate(&m3, &req);
    assert_eq!((q.lower_cash, q.cash, q.seized), (8080, 0, 0));
    let second = radius_repo_market::RepoMarketClient::new(&f.e, &m2);
    assert_eq!(second.position(&f.b).unwrap().due, 8989);
    assert_eq!(f.market().position(&f.a).unwrap().due, 9090);
    assert_eq!(second.repay(&f.b, &f.b), 8989);
    assert_eq!(f.market().repay(&f.a, &f.a), 9090);
    assert!(r.try_liquidate(&m3, &req).is_err());
    assert_eq!(
        LendingClient::new(&f.e, &lv2).available_cash(),
        11100 - 8080 + 8989
    );
    assert_eq!(
        LendingClient::new(&f.e, &lv3).available_cash(),
        12000 + 8080
    );
}

// 기초 담보별 상한은 새 마켓과 재담보 마켓 모두에 적용함. 기존 조건은 소급 변경하지 않음
#[test]
fn collateral_cap_preserves_existing_market_and_applies_to_new_levels() {
    let f = F::wasm();
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    let mut terms = f.market().config().params;
    assert_eq!(pc.liquidation_ltv_cap(&f.coll), Some(9800));
    use soroban_sdk::events::Event;
    let revision = pc.policy().revision + 1;
    pc.set_liquidation_ltv_cap(&f.coll, &Some(9600));
    assert_eq!(
        f.e.events()
            .all()
            .filter_by_contract(&f.protocol_config)
            .events()
            .last()
            .unwrap(),
        &radius_protocol_config::ConfigChanged { revision }.to_xdr(&f.e, &f.protocol_config)
    );
    terms.liquidation_ltv = 9601;
    assert!(factory
        .try_create_market(&radius_repo_types::MarketRequest::from(&terms))
        .is_err());
    terms.liquidation_ltv = 9600;
    let (m, lv) = f.create(&terms);
    pc.set_liquidation_ltv_cap(&f.coll, &Some(9400));
    assert_eq!(f.market().liquidation_threshold(&f.a), 9500);
    assert_eq!(
        radius_repo_market::RepoMarketClient::new(&f.e, &m).liquidation_threshold(&f.a),
        9600
    );
    terms.collateral = lv;
    terms.collateral_market = Some(m);
    terms.borrow_ltv = 9100;
    terms.grace_period = 0;
    terms.liquidation_ltv = 0;
    assert!(factory
        .try_create_market(&radius_repo_types::MarketRequest::from(&terms))
        .is_err());
    pc.set_liquidation_ltv_cap(&f.coll, &Some(9600));
    f.create(&terms);
    pc.set_liquidation_ltv_cap(&f.coll, &Some(9400));
    assert!(pc.try_set_borrow_ltv(&f.coll, &2, &9400).is_err());
    let mut profile = pc.collateral_profile(&f.coll).unwrap();
    profile.liquidation_discount_bps = 601;
    assert!(pc.try_set_collateral(&f.coll, &profile).is_err());
    for cap in [0, 9200, 9801, u32::MAX] {
        assert!(pc.try_set_liquidation_ltv_cap(&f.coll, &Some(cap)).is_err());
    }
    pc.set_liquidation_ltv_cap(&f.coll, &None);
    assert_eq!(pc.liquidation_ltv_cap(&f.coll), Some(9800));
    f.e.mock_auths(&[]);
    assert!(pc
        .try_set_liquidation_ltv_cap(&f.coll, &Some(9600))
        .is_err());
}

// 담보 충분·부족·전액 소진 시 현금 및 실제 대여자 환매액을 각각 대조함
#[test]
fn lender_redemption_and_borrower_release_across_shortfalls() {
    for (lost, taken, released) in [(0, 9275, 725), (1000, 9000, 0), (10000, 0, 0)] {
        let f = F::wasm();
        f.open();
        let r = RepoRouterClient::new(&f.e, &f.router);
        let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
        let cash = token::Client::new(&f.e, &f.cash);
        let cv = CollateralClient::new(&f.e, &f.cv);
        if lost > 0 {
            token::StellarAssetClient::new(&f.e, &f.coll).clawback(&f.cv, &lost);
        }
        f.e.ledger()
            .set_timestamp(f.market().public_liquidation_opens_at());
        let before = cash.balance(&f.third);
        let req = request(&f, &f.third);
        let q = r.liquidate(&f.m, &req);
        assert_eq!((q.cash, q.seized, q.fee), (9090, taken, 0));
        assert_eq!(before - cash.balance(&f.third), 9090);
        assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.third), taken);
        assert_eq!((cv.recorded_free(), cv.allocation(&f.m)), (released, 0));
        let owned = lv.balance(&f.b);
        let paid = lv.redeem(&owned, &f.b, &f.b, &f.b);
        assert_eq!(paid, 100089);
        assert_eq!(lv.total_supply(), 0);
        assert_eq!(lv.outstanding(), 0);
        assert_eq!(cash.balance(&f.lv), 1);
        assert!(r.try_liquidate(&f.m, &req).is_err());
        assert!(f.e.events().all().events().is_empty());
    }
}

// 전액 지분 납부와 상환 선행 시 청산 거절을 분리해 이중 회수를 방지함
#[test]
fn share_only_and_repayment_first_never_charge_twice() {
    for repay_first in [true, false] {
        let f = F::wasm();
        f.open();
        let r = RepoRouterClient::new(&f.e, &f.router);
        let lv = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
        let cash = token::Client::new(&f.e, &f.cash);
        let mut req = request(&f, &f.b);
        req.max_shares = lv.balance(&f.b);
        req.max_cash = 0;
        f.e.ledger()
            .set_timestamp(f.market().liquidation_opens_at());
        let q = r.preview_liquidation(&f.m, &req);
        assert_eq!((q.cash, q.share_payment), (0, 9090));
        let burn = (9090i128 * 100001 * SHARE_SCALE + 100090) / 100091;
        assert_eq!(q.shares_burned, burn);
        if repay_first {
            f.market().repay(&f.a, &f.a);
            assert!(r.try_liquidate(&f.m, &req).is_err());
            assert!(f.e.events().all().events().is_empty());
            assert_eq!(lv.balance(&f.b), req.max_shares);
        } else {
            let before = cash.balance(&f.b);
            assert_eq!(r.liquidate(&f.m, &req), q);
            assert_eq!(cash.balance(&f.b), before);
            assert_eq!(lv.balance(&f.b), req.max_shares - burn);
            assert_eq!(lv.available_cash(), 91000);
        }
        assert_eq!(lv.outstanding(), 0);
    }
}

// 하위 자산이 전부 대출 중이면 환매·소각 없이 지분 자체를 담보로 이전함
#[test]
fn zero_lower_cash_transfers_only_pledged_shares() {
    let f = F::wasm();
    f.open();
    let lower = radius_lending_vault::LendingVaultClient::new(&f.e, &f.lv);
    lower.withdraw(&91000, &f.b, &f.b, &f.b);
    let mut t = f.market().config().params;
    t.collateral = f.lv.clone();
    t.collateral_market = Some(f.m.clone());
    t.grace_period = 0;
    t.liquidation_ltv = 0;
    t.lender = f.third.clone();
    t.borrow_ltv = 9100;
    let (m, lv) = f.create(&t);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.third, &f.third, &f.third);
    let cv = f.share_vault(&f.b, &f.lv);
    let r = RepoRouterClient::new(&f.e, &f.router);
    let shares = 9000 * SHARE_SCALE;
    r.open(&f.b, &m, &shares, &shares, &8000, &t.maturity);
    let mut req = request(&f, &f.third);
    req.holder = f.b.clone();
    f.e.ledger()
        .set_timestamp(f.market().liquidation_opens_at());
    let q = r.liquidate(&m, &req);
    assert_eq!((q.lower_cash, q.lower_shares, q.cash), (0, 0, 8080));
    assert_eq!(
        q.seized,
        8080 * (shares + SHARE_SCALE) * 10000 / (9091 * 9800)
    );
    assert_eq!(lower.balance(&f.third), q.seized);
    assert_eq!(lower.balance(&cv), shares - q.seized);
    assert_eq!(lower.total_supply(), shares);
    assert_eq!(lower.outstanding(), 9090);
}

mod nav_shock;
