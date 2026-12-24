//! #63 공개 원장에서는 원하는 초를 지정할 수 없어 독립된 WASM 환경에서 시각을 고정함
use super::*;
use radius_lending_vault::{Error as VaultError, LendingVaultClient};
use radius_repo_market::RepoMarketClient;
use radius_repo_types::{Error, LendingPolicy, MarketRequest};

const UNIT: i128 = 10_000_000;
const DEPOSIT: i128 = 1_000 * UNIT;
const DRAW: i128 = 800 * UNIT;
const P2: i128 = 808 * UNIT;

// 7자리 현금과 13자리 지분, ACT/360, 연 12%, 차입 한도 92%, 만기 30일
fn setup(cash: i128, bps: u32) -> (F, u64) {
    let mut f = F::managed_nav();
    let e = &f.e;
    token::StellarAssetClient::new(e, &f.cash).mint(&f.b, &(2 * DEPOSIT));
    token::StellarAssetClient::new(e, &f.cash).mint(&f.a, &DEPOSIT);
    token::StellarAssetClient::new(e, &f.coll).mint(&f.a, &DEPOSIT);
    radius_protocol_config::ProtocolConfigClient::new(e, &f.protocol_config).set_lending_asset(
        &f.cash,
        &LendingPolicy {
            min_debt: UNIT / 10,
            day_count_basis: 360,
        },
    );
    let mut request = MarketRequest::from(&f.market().config().params);
    request.min_first_draw_bps = bps;
    request.designated_borrower = Some(f.a.clone());
    let factory = MarketFactoryClient::new(e, &f.factory);
    (f.m, f.lv) = factory.create_market_at_version(&request, &1);
    token::StellarAssetClient::new(e, &f.cash).set_authorized(&f.lv, &true);
    let lv = LendingVaultClient::new(e, &f.lv);
    assert_eq!(lv.deposit(&cash, &f.b, &f.b, &f.b), cash * SHARE_SCALE);
    (f, request.maturity)
}

#[test]
fn first_draw_checks_the_greater_of_minimum_debt_and_rounded_cash_fraction() {
    // 10.0000001의 10%를 올리면 1.0000001임. 0.01% 조건에서는 0.1의 원금 하한이 우선함
    for (bps, minimum) in [(1, 1_000_000), (1000, 10_000_001), (10000, 100_000_001)] {
        for amount in [minimum - 1, minimum, minimum + 1] {
            let supplied = 10 * UNIT + 1;
            let (f, t) = setup(supplied, bps);
            let r = RepoRouterClient::new(&f.e, &f.router);
            let c = CollateralClient::new(&f.e, &f.cv);
            let v = LendingVaultClient::new(&f.e, &f.lv);
            let cash = token::Client::new(&f.e, &f.cash);
            let coll = token::Client::new(&f.e, &f.coll);
            let balances = || {
                (
                    cash.balance(&f.a),
                    cash.balance(&f.lv),
                    coll.balance(&f.a),
                    coll.balance(&f.cv),
                )
            };
            let before = balances();
            let result = r.try_open(&f.a, &f.m, &DEPOSIT, &DEPOSIT, &amount, &t);
            if amount < minimum || amount > supplied {
                if amount < minimum {
                    assert_eq!(result, Err(Ok(Error::InvalidAmount.into())));
                } else {
                    assert_eq!(result, Err(Ok(VaultError::InsufficientCash.into())));
                }
                assert_eq!(before, balances());
                assert_eq!(c.allocation(&f.m), 0);
                assert_eq!(v.outstanding(), 0);
                assert!(f.market().position(&f.a).is_none());
            } else {
                assert!(result.is_ok());
                assert_eq!(f.market().position(&f.a).unwrap().principal, amount);
                assert_eq!(v.available_cash(), supplied - amount);
                assert_eq!(cash.balance(&f.a), before.0 + amount);
            }
        }
    }
}

// 최초 차입과 추가 차입의 시각 조건을 예치 성공 여부와 독립적으로 검사함
#[test]
fn deposits_and_first_draws_close_at_maturity() {
    for offset in [-1, 0, 1] {
        let (f, t) = setup(DEPOSIT, 1000);
        let v = LendingVaultClient::new(&f.e, &f.lv);
        let r = RepoRouterClient::new(&f.e, &f.router);
        f.e.ledger()
            .set_timestamp(t.checked_add_signed(offset).unwrap());
        if offset < 0 {
            v.deposit(&UNIT, &f.b, &f.b, &f.b);
            r.open(&f.a, &f.m, &DEPOSIT, &DEPOSIT, &DRAW, &t);
            assert_eq!(v.available_cash(), DEPOSIT + UNIT - DRAW);
            assert_eq!(f.market().position(&f.a).unwrap().principal, DRAW);
        } else {
            assert_eq!(
                v.try_deposit(&UNIT, &f.b, &f.b, &f.b),
                Err(Ok(VaultError::Matured.into()))
            );
            assert_eq!(
                r.try_open(&f.a, &f.m, &DEPOSIT, &DEPOSIT, &DRAW, &t),
                Err(Ok(Error::Maturity.into()))
            );
            assert_eq!(v.available_cash(), DEPOSIT);
            assert_eq!(v.balance(&f.b), DEPOSIT * SHARE_SCALE);
            assert_eq!(v.outstanding(), 0);
            assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), 0);
            assert!(f.market().position(&f.a).is_none());
        }
    }
}

#[test]
fn additional_draws_close_at_maturity() {
    for offset in [-1, 0, 1] {
        let (f, t) = setup(DEPOSIT, 1000);
        let r = RepoRouterClient::new(&f.e, &f.router);
        r.open(&f.a, &f.m, &DEPOSIT, &DEPOSIT, &DRAW, &t);
        f.e.ledger()
            .set_timestamp(t.checked_add_signed(offset).unwrap());
        let result = r.try_open(&f.a, &f.m, &0, &0, &UNIT, &t);
        let extra = if offset < 0 {
            assert!(result.is_ok());
            UNIT
        } else {
            assert_eq!(result, Err(Ok(Error::Maturity.into())));
            0
        };
        assert_eq!(f.market().position(&f.a).unwrap().principal, DRAW + extra);
        assert_eq!(
            LendingVaultClient::new(&f.e, &f.lv).available_cash(),
            DEPOSIT - DRAW - extra
        );
        assert_eq!(CollateralClient::new(&f.e, &f.cv).allocation(&f.m), DEPOSIT);
    }
}

#[test]
fn repayment_unlocks_only_at_maturity_and_redeems_at_the_same_quote_afterwards() {
    for offset in [-1, 0, 1] {
        let (f, t) = setup(DEPOSIT, 1000);
        let r = RepoRouterClient::new(&f.e, &f.router);
        let v = LendingVaultClient::new(&f.e, &f.lv);
        let c = CollateralClient::new(&f.e, &f.cv);
        let m = RepoMarketClient::new(&f.e, &f.m);
        let cash = token::Client::new(&f.e, &f.cash);
        let collateral = token::Client::new(&f.e, &f.coll);
        let initial = collateral.balance(&f.a);
        r.open(&f.a, &f.m, &DEPOSIT, &DEPOSIT, &DRAW, &t);
        assert_eq!(m.position(&f.a).unwrap().due, P2);
        let shares = v.balance(&f.b);
        f.e.ledger()
            .set_timestamp(t.checked_add_signed(offset).unwrap());
        let payer = cash.balance(&f.a);
        let lender = cash.balance(&f.b);
        // 상환 전에는 잠긴 담보와 유동 현금을 초과하는 전 지분 환매를 보호함
        assert!(r.try_withdraw(&f.a, &f.m, &1).is_err());
        assert!(v.try_redeem(&shares, &f.b, &f.b, &f.b).is_err());
        assert_eq!(v.balance(&f.b), shares);
        assert_eq!(c.allocation(&f.m), DEPOSIT);
        assert_eq!(cash.balance(&f.b), lender);
        if offset < 0 {
            // 이자 8 USDC에서 마지막 1초분을 빼고 최소 단위로 올림함
            assert_eq!(m.debtOf(&f.a), P2 - 30);
            assert_eq!(m.try_repay(&f.a, &f.a), Err(Ok(Error::NotMatured.into())));
            assert_eq!(cash.balance(&f.a), payer);
            assert_eq!(c.allocation(&f.m), DEPOSIT);
            assert_eq!(v.outstanding(), P2);
            continue;
        }
        assert_eq!(m.debtOf(&f.a), P2);
        assert_eq!(v.total_assets(), DEPOSIT + P2 - DRAW);
        assert_eq!(m.repay(&f.a, &f.a), P2);
        assert_eq!(cash.balance(&f.a), payer - P2);
        assert_eq!(
            (m.debtOf(&f.a), v.outstanding(), v.position_due(&f.a)),
            (0, 0, 0)
        );
        assert_eq!(c.allocation(&f.m), 0);
        assert_eq!(m.try_repay(&f.a, &f.a), Err(Ok(Error::NoDebt.into())));
        r.withdraw(&f.a, &f.m, &DEPOSIT);
        assert_eq!(collateral.balance(&f.a), initial);
        let quote = DEPOSIT + P2 - DRAW - 1;
        assert_eq!(v.preview_redeem(&shares), quote);
        assert_eq!(v.redeem(&shares, &f.b, &f.b, &f.b), quote);
        assert_eq!(cash.balance(&f.b), lender + quote);
        assert_eq!(cash.balance(&f.lv), 1);
        assert_eq!(v.total_supply(), 0);
    }
}

// 만기는 신규 진입만 닫음. 대출에 쓰이지 않은 현금의 일부 인출·환매는 계속 가능함
#[test]
fn idle_cash_exits_remain_available_across_maturity() {
    for offset in [-1, 0, 1] {
        let (f, t) = setup(DEPOSIT, 1000);
        let v = LendingVaultClient::new(&f.e, &f.lv);
        let cash = token::Client::new(&f.e, &f.cash);
        f.e.ledger()
            .set_timestamp(t.checked_add_signed(offset).unwrap());
        let before = cash.balance(&f.b);
        assert_eq!(v.withdraw(&UNIT, &f.b, &f.b, &f.b), UNIT * SHARE_SCALE);
        assert_eq!(v.redeem(&(UNIT * SHARE_SCALE), &f.b, &f.b, &f.b), UNIT);
        assert_eq!(cash.balance(&f.b), before + 2 * UNIT);
        assert_eq!(v.available_cash(), DEPOSIT - 2 * UNIT);
    }
}
