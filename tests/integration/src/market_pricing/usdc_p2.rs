//! USDC와 같은 소수점 7자리의 로컬 SAC로 개설 시 확정액과 만기 실납부액을 검증함

use super::*;

const UNIT: i128 = 10_000_000;
const PRINCIPAL: i128 = 9_000 * UNIT;
const COLLATERAL: i128 = 25_000 * UNIT;

// 컨트랙트의 이자 함수를 호출하지 않고 ACT/360 단리 이자를 최소 단위로 한 번만 올림함
fn expected_p2(bps: u32, seconds: u64) -> i128 {
    let numerator = PRINCIPAL * i128::from(bps) * i128::from(seconds);
    let denominator = 10_000 * 360 * i128::from(DAY);
    PRINCIPAL + (numerator + denominator - 1) / denominator
}

fn open_and_repay(bps: u32, term: u64, delay: u64) -> i128 {
    let f = F::wasm();
    let cash = token::Client::new(&f.e, &f.cash);
    assert_eq!(cash.decimals(), 7);
    let start = f.e.ledger().timestamp();
    let mut terms = f.market().config().params;
    terms.designated_borrower = Some(f.a.clone());
    terms.maturity = start + term;
    terms.apr = bps;
    let (market, vault) = f.create(&terms);
    let m = radius_repo_market::RepoMarketClient::new(&f.e, &market);
    let config = m.config();
    assert_eq!(config.params.year_basis_days, 360);
    assert_eq!(config.params.apr, bps);
    assert_eq!(config.params.maturity, terms.maturity);
    assert_eq!(config.lending_vault, vault);

    let issuer = token::StellarAssetClient::new(&f.e, &f.cash);
    issuer.mint(&f.b, &PRINCIPAL);
    issuer.mint(&f.a, &(10_000 * UNIT)); // 365일·연 100% 사례의 이자까지 충당함
    token::StellarAssetClient::new(&f.e, &f.coll).mint(&f.a, &COLLATERAL);
    LendingClient::new(&f.e, &vault).deposit(&PRINCIPAL, &f.b, &f.b, &f.b);

    f.e.ledger().set_timestamp(start + delay);
    assert_eq!(m.debtOf(&f.a), 0);
    assert!(m.position(&f.a).is_none());
    let expected = expected_p2(bps, term - delay);
    let before = cash.balance(&f.a);
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.a,
        &market,
        &COLLATERAL,
        &COLLATERAL,
        &PRINCIPAL,
        &terms.maturity,
    );
    let position = m.position(&f.a).unwrap();
    assert_eq!(position.opened, start + delay);
    assert_eq!(position.due, expected);
    assert_eq!(cash.balance(&f.a) - before, PRINCIPAL);

    f.e.ledger().set_timestamp(terms.maturity - 1);
    assert_eq!(
        m.try_repay(&f.a, &f.a),
        Err(Ok(radius_repo_types::Error::NotMatured.into()))
    );
    assert_eq!(m.position(&f.a).unwrap().due, expected);
    f.e.ledger().set_timestamp(terms.maturity);
    let before_repay = cash.balance(&f.a);
    assert_eq!(m.repay(&f.a, &f.a), expected);
    assert_eq!(before_repay - cash.balance(&f.a), expected);
    assert_eq!(m.debtOf(&f.a), 0);
    assert_eq!(m.config(), config);
    position.due
}

#[test]
fn same_maturity_one_second_apart() {
    // 두 사례의 최초 견적 시각과 만기는 같고 실제 개설 시각만 1초 차이가 남
    let term = 30 * DAY + 1;
    let quote = expected_p2(1_200, term);
    let now = open_and_repay(1_200, term, 0);
    let later = open_and_repay(1_200, term, 1);
    assert_eq!(now, quote);
    assert_eq!(now, 90_900_000_348); // 9,090.0000348 USDC
    assert_eq!(later, 90_900_000_000); // 9,090.0000000 USDC
    assert_eq!(now - later, 348);
}

#[test]
fn act360_across_terms_and_rates() {
    for days in [1, 7, 30, 365] {
        for bps in [1, 100, 1_200, 10_000] {
            open_and_repay(bps, days * DAY, 0);
        }
    }
}
