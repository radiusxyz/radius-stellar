//! 개설 중지, 서명 권한 및 발행사·KYC 승인 변경의 영향을 검증함

use super::*;
use crate::test::snapshot::snapshot;

// 만기 전에 개설 중지 효과만 분리해 검증함. 같은 입력이 중지 해제 후 성공해야 함
#[test]
fn pause_blocks_opening_but_not_repayment_withdrawal() {
    let f = F::wasm();
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let maturity = f.market().config().params.maturity;
    let initial = token::Client::new(&f.e, &f.coll).balance(&f.a);
    registry.pause_openings(&true);
    let before = snapshot(&f);
    assert!(router
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &maturity)
        .is_err());
    assert_eq!(snapshot(&f), before);
    registry.pause_openings(&false);
    f.open();

    // 중지를 다시 걸면 최초 개설과 마찬가지로 추가 차입도 차단함
    registry.pause_openings(&true);
    let opened = snapshot(&f);
    assert!(router.try_open(&f.a, &f.m, &0, &0, &50, &maturity).is_err());
    assert_eq!(snapshot(&f), opened);
    registry.pause_openings(&false);
    router.open(&f.a, &f.m, &0, &0, &50, &maturity);
    registry.pause_openings(&true);
    f.e.ledger().set_timestamp(maturity);
    f.market().repay(&f.a, &f.a);
    router.withdraw(&f.a, &f.m, &10000);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), initial);
    assert!(registry.openings_paused());
}

// [유형: 전체 WASM · 권한]
// 검증 대상: 차입자 서명 호출 트리를 검사하고 Router를 우회한 직접 개시를 거부한다.
// 사전 조건: 차입자의 승인 대역을 제한해 실제 호출 트리와 비교한다.
// 실행: 직접 Market 개시 및 불완전한 승인을 시도한 뒤 정확한 Router 승인 트리를 제공한다.
// 기대 결과: 고정 Router와 보유자 동의를 우회하지 못하며 올바른 호출 트리만 성공한다.
#[test]
fn exact_borrower_tree_and_router_bypass_rejection() {
    let f = F::wasm();
    f.e.mock_auths(&[]);
    assert!(f.market().try_open_position(&f.a, &10000, &9000).is_err());
    let token = MockAuthInvoke {
        contract: &f.coll,
        fn_name: "transfer",
        args: (&f.a, &f.cv, 10000i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let ts = [token];
    let calls = [
        MockAuthInvoke {
            contract: &f.cv,
            fn_name: "deposit",
            args: (10000i128,).into_val(&f.e),
            sub_invokes: &ts,
        },
        MockAuthInvoke {
            contract: &f.cv,
            fn_name: "lock",
            args: (&f.m, 10000i128).into_val(&f.e),
            sub_invokes: &[],
        },
        MockAuthInvoke {
            contract: &f.m,
            fn_name: "open_position",
            args: (&f.a, 10000i128, 9000i128).into_val(&f.e),
            sub_invokes: &[],
        },
    ];
    let root = MockAuthInvoke {
        contract: &f.router,
        fn_name: "open",
        args: (&f.a, &f.m, 10000i128, 10000i128, 9000i128, 1000 + 30 * DAY).into_val(&f.e),
        sub_invokes: &calls,
    };
    let approved = [MockAuth {
        address: &f.a,
        invoke: &root,
    }];
    // 서명한 원금과 다른 금액으로 개설할 수 없으며 이후 원래 요청은 한 번의 승인으로 성공함
    let before = snapshot(&f);
    f.e.mock_auths(&approved);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &8999, &(1000 + 30 * DAY))
        .is_err());
    assert_eq!(snapshot(&f), before);
    f.e.mock_auths(&approved);
    f.open();
    assert_eq!(f.e.auths().len(), 1);
    assert_eq!(f.e.auths()[0].0, f.a);
}

// [유형: 전체 WASM · 대여자 자격 정책]
// 사전 조건: 대여자의 기초 담보 승인을 철회하되 현금 승인은 유지한다.
// 실행: 새 시장 생성·현금 공급·대출·상환·지분 환매를 실행한다.
// 기대 결과: 담보 승인 없이 대여할 수 있고 차입자·실제 담보 수령자의 담보 자격은 여전히 필요하다.
#[test]
fn lender_without_collateral_approval_can_create_fund_and_redeem() {
    let f = F::wasm();
    let collateral = token::StellarAssetClient::new(&f.e, &f.coll);
    collateral.set_authorized(&f.b, &false);
    let mut params = f.market().config().params;
    params.apr = 1;
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    // 현금 자격도 없으면 시장 생성은 여전히 거부된다.
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    cash.set_authorized(&f.b, &false);
    assert!(factory
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
    cash.set_authorized(&f.b, &true);
    let (market, lv) = f.create(&params);
    assert!(factory.can_receive(&lv, &f.b));
    assert!(!factory.can_receive(&f.coll, &f.b));
    // 다른 비승인 수령자에게까지 지분 수령을 허용하지 않는다.
    collateral.set_authorized(&f.third, &false);
    assert!(!factory.can_receive(&lv, &f.third));
    let lender_vault = LendingClient::new(&f.e, &lv);
    lender_vault.deposit(&20000, &f.b, &f.b, &f.b);
    let router = RepoRouterClient::new(&f.e, &f.router);
    collateral.set_authorized(&f.a, &false);
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &8000, &params.maturity)
        .is_err());
    collateral.set_authorized(&f.a, &true);
    router.open(&f.a, &market, &10000, &10000, &8000, &params.maturity);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.a, &f.a);
    let before = token::Client::new(&f.e, &f.cash).balance(&f.b);
    lender_vault.withdraw(&20000, &f.b, &f.b, &f.b);
    assert_eq!(
        token::Client::new(&f.e, &f.cash).balance(&f.b),
        before + 20000
    );
    assert!(!collateral.authorized(&f.b));
}

// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 관리자·대리인 권한, SAC 승인 철회, 팩토리 출처에 따른 지분 수령 정책을 검사한다.
// 사전 조건: Registry 관리자·참여자·대리인과 정식 팩토리 지분 볼트를 준비한다.
// 실행: 무권한 설정, 위임 부여·철회, 기초 승인 철회와 지분 수령 정책을 검사한다.
// 기대 결과: 권한 없는 설정은 막고 일반 주소와 정식 지분 담보 볼트의 수령 정책을 구분한다.
#[test]
fn registry_authority_revocation_delegates_and_canonical_vault_policy() {
    let f = F::new();
    let r = ParticipantRegistryClient::new(&f.e, &f.registry);
    f.e.mock_auths(&[]);
    assert!(r.try_pause_openings(&true).is_err());
    assert!(r.try_set_delegate(&f.b, &f.third, &true).is_err());
    f.e.mock_all_auths();
    r.set_delegate(&f.b, &f.third, &true);
    assert!(r.is_delegate(&f.b, &f.third));
    r.set_delegate(&f.b, &f.third, &false);
    assert!(!r.is_delegate(&f.b, &f.third));
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.third, &false);
    assert!(!r.is_eligible(&f.third, &f.coll));
    let cv = f.share_vault(&f.third, &f.lv);
    let mf = MarketFactoryClient::new(&f.e, &f.factory);
    assert!(mf.can_receive(&f.lv, &cv));
    assert!(!mf.can_receive(&f.coll, &cv));
    assert!(!mf.can_receive(&f.lv, &f.router));
    let root = MockAuthInvoke {
        contract: &f.registry,
        fn_name: "pause_openings",
        args: (true,).into_val(&f.e),
        sub_invokes: &[],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.admin,
        invoke: &root,
    }]);
    r.pause_openings(&true);
}

// [유형: 실제 계약 혼합 통합]
// 검증 대상: 담보 동결 중 현금 상환과 배정 해제는 가능하지만 실제 담보 출금은 실패하는지 확인한다.
// 사전 조건: 포지션 개시 뒤 담보 볼트와 보유자의 WTGXX 승인을 철회한다.
// 실행: 현금으로 전액 상환하고 해제된 담보를 인출하려 한다.
// 기대 결과: 현금 상환·장부 해제는 성공하지만 실제 동결 담보 전송은 실패한다.
#[test]
fn frozen_collateral_still_allows_cash_repayment_and_unlock() {
    let f = F::new();
    f.open();
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.cv, &false);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.a, &false);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_withdraw(&f.a, &f.m, &10000)
        .is_err());
}

// [유형: 대여자 지분 반환 회귀 · 전체 WASM]
// 사전 조건: 전체 WASM에서 LV 지분 재담보 후 보유자의 기초 WTGXX 승인을 철회하고 신규 개시도 중지한다.
// 실행: 기초 담보 자격 철회·pause 상태에서 상위 채무를 상환하고 자유 지분을 원래 대여자에게 반환한다.
// 기대 결과: 현금 자격을 유지한 고정 대여자는 기초 담보 자격 없이도 자기 LV 지분을 돌려받는다.
#[test]
fn review_revoked_holder_can_repay_and_receive_own_lender_shares() {
    let f = F::wasm();
    f.open();
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.collateral_market =
        MarketFactoryClient::new(&f.e, &f.factory).share_market(&params.collateral);
    params.grace_period = 0;
    params.liquidation_ltv = 0;
    params.lender = f.third.clone();
    params.borrow_ltv -= 100;
    params.apr = 1;
    let (market, lending_vault) = f.create(&params);
    LendingClient::new(&f.e, &lending_vault).deposit(&20000, &f.third, &f.third, &f.third);
    let share_vault = f.share_vault(&f.b, &f.lv);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &market,
        &(10000 * SHARE_SCALE),
        &(10000 * SHARE_SCALE),
        &8000,
        &params.maturity,
    );
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.b, &false);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    f.e.ledger()
        .set_timestamp(f.e.ledger().timestamp().max(m.config().params.maturity));
    m.repay(&f.b, &f.b);
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &share_vault);
    assert_eq!(m.debtOf(&f.b), 0);
    assert_eq!(cv.allocation(&market), 0);
    assert_eq!(cv.unencumbered(), 10000 * SHARE_SCALE);
    let shares = token::Client::new(&f.e, &f.lv);
    let owner_before = shares.balance(&f.b);
    RepoRouterClient::new(&f.e, &f.router).withdraw(&f.b, &market, &(10000 * SHARE_SCALE));
    assert_eq!(cv.unencumbered(), 0);
    assert_eq!(shares.balance(&share_vault), 0);
    assert_eq!(shares.balance(&f.b), owner_before + 10000 * SHARE_SCALE);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10000);
}

// [유형: 실제 계약 혼합 통합 · 권한]
// 검증 대상: 시장 생성·볼트 배포·지급 등 권한이 필요한 호출을 승인 없이 실행하면 거부되는지 검사한다.
// 사전 조건: 시장·볼트·지급 API를 호출할 환경에서 승인 대역을 제거한다.
// 실행: 권한이 필요한 진입점을 직접 호출한다.
// 기대 결과: 각 진입점이 필요한 주체의 승인 없이 상태를 바꾸지 못한다.
#[test]
fn all_new_privileged_entries_reject_missing_authority() {
    let f = F::new();
    let mut p = f.market().config().params;
    p.maturity += 1;
    f.e.mock_auths(&[]);
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&p))
        .is_err());
    assert!(CollateralVaultFactoryClient::new(&f.e, &f.vf)
        .try_deploy(&f.b, &f.coll)
        .is_err());
    assert!(LendingClient::new(&f.e, &f.lv)
        .try_pay_out(&f.a, &100, &101)
        .is_err());
}

// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 배치의 보유자 승인이 없거나 허용 개수를 벗어나면 실행하지 않는다.
// 사전 조건: 빈 배치·개수 초과 배치와 잘못된 금액의 승인 트리를 준비한다.
// 실행: 해당 입력으로 batch를 실행한다.
// 기대 결과: 길이·정확한 함수 인자·보유자 권한 검사를 통과해야만 실행된다.
#[test]
fn batch_requires_exact_holder_authorization_and_bounds() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let r = RepoRouterClient::new(&f.e, &f.router);
    let actions = soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 1)];
    f.e.mock_auths(&[]);
    assert!(r.try_batch(&f.a, &actions).is_err());
    // 다른 수량으로 서명한 승인 트리는 이 배치를 실행할 권한이 없다.
    r.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "batch",
            args: (
                f.a.clone(),
                soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 2)],
            )
                .into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(r.try_batch(&f.a, &actions).is_err());
    f.e.mock_all_auths();
    assert!(r.try_batch(&f.a, &Vec::new(&f.e)).is_err());
    let mut too_many = Vec::new(&f.e);
    for _ in 0..17 {
        too_many.push_back(Deposit(f.m.clone(), 1));
    }
    assert!(r.try_batch(&f.a, &too_many).is_err());
    assert!(r
        .try_batch(
            &f.a,
            &soroban_sdk::vec![&f.e, Repay(Address::generate(&f.e))]
        )
        .is_err());
}

// [유형: 전체 WASM 통합 · 권한]
// 검증 대상: 함수·인자·하위 호출을 정확히 포함한 보유자 승인 트리로 배치가 성공한다.
// 사전 조건: 보유자가 배치와 필요한 하위 호출 전체를 정확한 인자로 승인한다.
// 실행: 그 승인 트리만 허용한 상태에서 배치를 실행한다.
// 기대 결과: 추가 임의 권한 없이 서명한 호출 트리로 성공한다.
#[test]
fn batch_exact_auth_tree_succeeds() {
    use radius_repo_router::BatchAction::*;
    let f = F::wasm();
    let actions = soroban_sdk::vec![&f.e, Deposit(f.m.clone(), 10)];
    let r = RepoRouterClient::new(&f.e, &f.router);
    r.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "batch",
            args: (f.a.clone(), actions.clone()).into_val(&f.e),
            sub_invokes: &[MockAuthInvoke {
                contract: &f.cv,
                fn_name: "deposit",
                args: (10_i128,).into_val(&f.e),
                sub_invokes: &[MockAuthInvoke {
                    contract: &f.coll,
                    fn_name: "transfer",
                    args: (f.a.clone(), f.cv.clone(), 10_i128).into_val(&f.e),
                    sub_invokes: &[],
                }],
            }],
        },
    }])
    .batch(&f.a, &actions);
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.cv), 10);
}

// 지정 차입자만 개시할 수 있고 거부된 시도의 예치·잠금·현금 상태는 원상복구된다.
#[test]
fn designated_borrower_is_enforced_and_rejection_is_atomic() {
    let f = F::wasm();
    let mut params = f.market().config().params;
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.third, &true);
    params.designated_borrower = Some(f.third.clone());
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    let before = token::Client::new(&f.e, &f.coll).balance(&f.a);
    let router = RepoRouterClient::new(&f.e, &f.router);
    assert!(router
        .try_open(&f.a, &market, &10000, &10000, &9000, &params.maturity)
        .is_err());
    assert_eq!(token::Client::new(&f.e, &f.coll).balance(&f.a), before);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&lv), 20000);
    // 별도 마켓에서 지정한 실제 보유자는 정상 개시한다.
    params.designated_borrower = Some(f.a.clone());
    let (allowed, vault) = f.create(&params);
    LendingClient::new(&f.e, &vault).deposit(&20000, &f.b, &f.b, &f.b);
    router.open(&f.a, &allowed, &10000, &10000, &9000, &params.maturity);
    f.e.ledger().set_timestamp(
        f.e.ledger().timestamp().max(
            radius_repo_market::RepoMarketClient::new(&f.e, &allowed)
                .config()
                .params
                .maturity,
        ),
    );
    radius_repo_market::RepoMarketClient::new(&f.e, &allowed).repay(&f.a, &f.a);
}

// [전체 WASM] 지정 차입자는 생성 시 승인되어야 하며, 생성 후 철회해도 개시 시 재검사한다.
#[test]
fn designated_borrower_preflight_and_live_revocation() {
    let f = F::wasm();
    let mut params = f.market().config().params;
    params.designated_borrower = Some(f.a.clone());
    let sac = token::StellarAssetClient::new(&f.e, &f.coll);
    let factory = MarketFactoryClient::new(&f.e, &f.factory);
    sac.set_authorized(&f.a, &false);
    assert_eq!(
        factory.try_create_market(&radius_repo_types::MarketRequest::from(&params)),
        Err(Ok(soroban_sdk::Error::from_contract_error(
            radius_repo_types::Error::Ineligible as u32
        )))
    );
    // 거부된 요청도 승인을 받은 뒤에는 정상 생성된다.
    sac.set_authorized(&f.a, &true);
    let (market, lv) = f.create(&params);
    LendingClient::new(&f.e, &lv).deposit(&20000, &f.b, &f.b, &f.b);
    // 예치를 먼저 완료해 토큰 전송이 아닌 Market의 자격 검사에서 철회를 확인한다.
    CollateralClient::new(&f.e, &f.cv).deposit(&10000);
    sac.set_authorized(&f.a, &false);
    let router = RepoRouterClient::new(&f.e, &f.router);
    let before = token::Client::new(&f.e, &f.cash).balance(&lv);
    assert!(router
        .try_open(&f.a, &market, &0, &10000, &9000, &params.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&market), 0);
    assert_eq!(token::Client::new(&f.e, &f.cash).balance(&lv), before);
    // 미지정 생성은 차입자 사전 검사를 생략한다.
    params.designated_borrower = None;
    params.apr += 1;
    f.create(&params);
}

// [전체 WASM] 외부 KYC 기록은 생성·개시에 적용되지만 기존 채무 상환을 막지 않는다.
#[test]
fn kyc_preflight_revocation_and_repayment_exit() {
    let f = F::wasm();
    let id = ParticipantRegistryClient::new(&f.e, &f.registry).permission_adapter();
    let kyc = radius_permission_adapter::PermissionAdapterClient::new(&f.e, &id);
    let mut params = f.market().config().params;
    params.designated_borrower = Some(f.a.clone());
    kyc.revoke(&f.a, &f.coll);
    assert!(!kyc.is_address_whitelisted(&f.a, &f.coll));
    assert!(MarketFactoryClient::new(&f.e, &f.factory)
        .try_create_market(&radius_repo_types::MarketRequest::from(&params))
        .is_err());
    assert!(RepoRouterClient::new(&f.e, &f.router)
        .try_open(&f.a, &f.m, &10000, &10000, &9000, &params.maturity)
        .is_err());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
    kyc.set_approval(&f.a, &f.coll, &(f.e.ledger().timestamp() + 100));
    assert!(kyc.is_address_whitelisted(&f.a, &f.coll));
    f.create(&params);
    f.open();
    kyc.revoke(&f.a, &f.coll);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [본인 상환 승인] 다른 계정의 승인만으로는 차입자의 자금을 사용할 수 없다.
#[test]
fn repay_account_requires_own_authorization_and_uses_own_cash() {
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    let lender_before = cash.balance(&f.b);
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.a.clone()).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(f.market().try_repay(&f.a, &f.a).is_err());
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(cash.balance(&f.a), before);
    // 본인 승인 트리에 내부 정산·현금 전송까지 포함해야 성공한다.
    let transfer = MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (f.a.clone(), f.lv.clone(), 9090i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let settlement = MockAuthInvoke {
        contract: &f.lv,
        fn_name: "settle",
        args: (f.a.clone(), f.a.clone(), 9090i128, 0i128).into_val(&f.e),
        sub_invokes: &[transfer],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.a.clone()).into_val(&f.e),
            sub_invokes: &[settlement],
        },
    }]);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.a);
    assert_eq!(cash.balance(&f.a), before - 9090);
    assert_eq!(cash.balance(&f.b), lender_before);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}

// [대리 상환] 차입자 승인 없이 납부자 승인만으로 상환하며, 차입자 잔액은 그대로 둔다.
#[test]
fn third_party_repayment_requires_only_payer_authorization() {
    let f = F::wasm();
    f.open();
    f.e.ledger()
        .set_timestamp(f.market().config().params.maturity);
    let cash = token::Client::new(&f.e, &f.cash);
    let before = cash.balance(&f.a);
    let lender_before = cash.balance(&f.b);
    f.e.mock_auths(&[MockAuth {
        address: &f.a,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.b.clone()).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
    assert!(f.market().try_repay(&f.a, &f.b).is_err());
    assert_eq!(f.market().debtOf(&f.a), 9090);
    assert_eq!(cash.balance(&f.a), before);
    // 차입자가 자격을 잃고 신규 진입이 중지되어도 대리 상환은 가능하다.
    f.e.mock_all_auths();
    token::StellarAssetClient::new(&f.e, &f.cash).set_authorized(&f.a, &false);
    token::StellarAssetClient::new(&f.e, &f.coll).set_authorized(&f.a, &false);
    ParticipantRegistryClient::new(&f.e, &f.registry).pause_openings(&true);
    // 납부자 승인 트리에 정산과 현금 전송을 포함한다. 차입자의 승인은 없다.
    let transfer = MockAuthInvoke {
        contract: &f.cash,
        fn_name: "transfer",
        args: (f.b.clone(), f.lv.clone(), 9090i128).into_val(&f.e),
        sub_invokes: &[],
    };
    let settlement = MockAuthInvoke {
        contract: &f.lv,
        fn_name: "settle",
        args: (f.a.clone(), f.b.clone(), 9090i128, 0i128).into_val(&f.e),
        sub_invokes: &[transfer],
    };
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &MockAuthInvoke {
            contract: &f.m,
            fn_name: "repay",
            args: (f.a.clone(), f.b.clone()).into_val(&f.e),
            sub_invokes: &[settlement],
        },
    }]);
    f.e.ledger().set_timestamp(
        f.e.ledger()
            .timestamp()
            .max(f.market().config().params.maturity),
    );
    f.market().repay(&f.a, &f.b);
    assert_eq!(cash.balance(&f.a), before);
    assert_eq!(cash.balance(&f.b), lender_before - 9090);
    assert_eq!(f.market().debtOf(&f.a), 0);
    assert!(f.market().position(&f.a).is_none());
    assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
}
