//! 마켓과 가격 책정 07. EVM repo-market의 반올림 방향을 7자리 테스트 SAC와 실제 WASM으로 검증함

use super::*;
use radius_lending_vault::LendingVaultClient;
use radius_repo_market::RepoMarketClient;

const UNIT: i128 = 10_000_000;
const OFFSET: i128 = 1_000_000; // 현금 7자리, 지분 13자리

// 연 12%, ACT/360, 30일이면 이자는 원금의 1%임. 대여자는 원금의 두 배를 공급함
fn funded_market(f: &F, principal: i128, fee_bps: u32) -> (Address, Address) {
    let cash = token::StellarAssetClient::new(&f.e, &f.cash);
    cash.mint(&f.b, &(3 * principal));
    cash.mint(&f.a, &principal);
    let collateral = 2 * principal;
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &collateral);
    radius_protocol_config::ProtocolConfigClient::new(&f.e, &f.protocol_config)
        .set_fee(&fee_bps, &Some(f.third.clone()));
    let mut terms = f.market().config().params;
    terms.designated_borrower = Some(f.a.clone());
    terms.apr = 1_200;
    terms.maturity = f.e.ledger().timestamp() + 30 * DAY;
    let (market, vault) = f.create(&terms);
    let lv = LendingVaultClient::new(&f.e, &vault);
    assert_eq!(token::Client::new(&f.e, &f.cash).decimals(), 7);
    assert_eq!(lv.decimals(), 13);
    assert_eq!(
        lv.deposit(&(2 * principal), &f.b, &f.b, &f.b),
        2 * principal * OFFSET
    );
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &collateral,
        &collateral,
        &principal,
        &terms.maturity,
    );
    (market, vault)
}

#[test]
fn interest_rounds_up_then_fee_rounds_down_at_one_unit_boundary() {
    // 원금, 만기 이자, 수수료를 모두 최소 단위로 명시함. 수수료율은 이자의 1bp임
    for (principal, interest, fee) in [
        (999_900, 9_999, 0),
        (999_901, 10_000, 1), // 9,999.01을 먼저 올린 뒤 수수료를 계산함
        (1_000_000, 10_000, 1),
        (1_000_100, 10_001, 1),
        (9_000 * UNIT, 90 * UNIT, 90_000), // 0.0090000 USDC
    ] {
        let f = F::wasm();
        let (market, vault) = funded_market(&f, principal, 1);
        let m = RepoMarketClient::new(&f.e, &market);
        let lv = LendingVaultClient::new(&f.e, &vault);
        let cash = token::Client::new(&f.e, &f.cash);
        let due = principal + interest;
        assert_eq!(m.position(&f.a).unwrap().due, due);
        f.e.ledger().set_timestamp(m.config().params.maturity);
        // 상환 전 LV 평가에는 총 발생 이자를 내림함. 상환 시에는 개별 차입자의 P2를 사용함
        let accrued = principal / 100;
        assert_eq!(lv.accruedFees(), accrued / 10_000);
        assert_eq!(
            lv.total_assets(),
            2 * principal + accrued - accrued / 10_000
        );
        let payer = cash.balance(&f.a);
        let recipient = cash.balance(&f.third);
        assert_eq!(m.repay(&f.a, &f.a), due);
        assert_eq!(payer - cash.balance(&f.a), due);
        assert_eq!(cash.balance(&f.third) - recipient, fee);
        let net = 2 * principal + interest - fee;
        assert_eq!(cash.balance(&vault), net);
        assert_eq!(lv.available_cash(), net);
        assert_eq!(lv.total_assets(), net);
        assert_eq!(lv.deferred_fees(), 0);
        assert_eq!(lv.accruedFees(), 0);
    }
}

#[test]
fn vault_previews_match_execution_for_exact_and_fractional_conversions() {
    // 개설 직후는 정수 환산, 하루 후에는 이자 3 USDC가 발생해 두 환산 방향 모두 나머지가 생김
    for elapsed in [0, DAY] {
        let f = F::wasm();
        let principal = 9_000 * UNIT;
        let (_, vault) = funded_market(&f, principal, 0);
        let lv = LendingVaultClient::new(&f.e, &vault);
        let cash = token::Client::new(&f.e, &f.cash);
        f.e.ledger()
            .set_timestamp(f.e.ledger().timestamp() + elapsed);
        assert_eq!(
            lv.total_assets(),
            2 * principal + if elapsed == 0 { 0 } else { 3 * UNIT }
        );
        let owner = &f.b;
        // 각 거래 직전의 장부로 직접 계산함. 가상 자산 1과 가상 지분 1,000,000을 포함함
        let bounds = |numerator: i128, denominator: i128| {
            let down = numerator / denominator;
            let up = (numerator + denominator - 1) / denominator;
            assert_eq!(up - down, i128::from(elapsed > 0));
            (down, up)
        };
        let quantity = UNIT * OFFSET;
        let to_shares = || bounds(UNIT * (lv.total_supply() + OFFSET), lv.total_assets() + 1);
        let to_assets = || {
            bounds(
                quantity * (lv.total_assets() + 1),
                lv.total_supply() + OFFSET,
            )
        };
        let mut expected_cash = cash.balance(owner);
        let mut expected_shares = lv.balance(owner);
        let mut check_balances = |cash_delta: i128, share_delta: i128| {
            expected_cash += cash_delta;
            expected_shares += share_delta;
            assert_eq!(cash.balance(owner), expected_cash);
            assert_eq!(lv.balance(owner), expected_shares);
            assert_eq!(lv.total_supply(), expected_shares);
        };

        let (issued, _) = to_shares();
        assert_eq!(lv.preview_deposit(&UNIT), issued);
        assert_eq!(lv.deposit(&UNIT, owner, owner, owner), issued);
        check_balances(-UNIT, issued);

        let (_, paid) = to_assets();
        assert_eq!(lv.preview_mint(&quantity), paid);
        assert_eq!(lv.mint(&quantity, owner, owner, owner), paid);
        check_balances(-paid, quantity);

        let (_, burned) = to_shares();
        assert_eq!(lv.preview_withdraw(&UNIT), burned);
        assert_eq!(lv.withdraw(&UNIT, owner, owner, owner), burned);
        check_balances(UNIT, -burned);

        let (received, _) = to_assets();
        assert_eq!(lv.preview_redeem(&quantity), received);
        assert_eq!(lv.redeem(&quantity, owner, owner, owner), received);
        check_balances(received, -quantity);
    }
}
