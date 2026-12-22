//! 실제 프로토콜 WASM의 redeem을 직접 호출한다. 준비 이후에는 명시한 실행자 승인만 허용한다.
//! SDK 승인 대역을 사용하므로 실제 지갑 서명·Testnet 검증과는 구분한다.
use super::*;
use radius_lending_vault::{Error as VaultError, LendingVaultClient};

// 실패 전후 지분·공급량·위임 한도·장부 현금·실제 세 주소의 현금을 함께 비교한다.
fn snapshot(f: &F, owner: &Address, operator: &Address, receiver: &Address) -> [i128; 8] {
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let cash = token::Client::new(&f.e, &f.cash);
    [
        lv.total_supply(),
        lv.balance(owner),
        lv.allowance(owner, operator),
        lv.available_cash(),
        cash.balance(owner),
        cash.balance(receiver),
        cash.balance(&f.lv),
        cash.balance(operator),
    ]
}

fn authorize(
    f: &F,
    amount: i128,
    receiver: &Address,
    owner: &Address,
    operator: &Address,
    signer: &Address,
) {
    f.e.mock_auths(&[MockAuth {
        address: signer,
        invoke: &MockAuthInvoke {
            contract: &f.lv,
            fn_name: "redeem",
            args: (amount, receiver, owner, operator).into_val(&f.e),
            sub_invokes: &[],
        },
    }]);
}

// [권한 거부] 서명 누락·다른 서명자·미승인·부족·만료 allowance는 직접 환매를 막고 상태를 보존한다.
#[test]
fn wasm_redeem_rejects_missing_wrong_auth_and_invalid_allowance() {
    for case in 0..5 {
        let f = F::wasm();
        let lv = LendingVaultClient::new(&f.e, &f.lv);
        let amount = 100 * SHARE_SCALE;
        if case != 2 {
            lv.approve(
                &f.b,
                &f.third,
                &if case == 3 { amount - 1 } else { amount },
                &101,
            );
        }
        if case == 4 {
            f.e.ledger().set_sequence_number(102);
        }
        let before = snapshot(&f, &f.b, &f.third, &f.a);
        if case == 0 {
            f.e.mock_auths(&[]);
        } else {
            authorize(
                &f,
                amount,
                &f.a,
                &f.b,
                &f.third,
                if case == 1 { &f.b } else { &f.third },
            );
        }
        assert!(
            lv.try_redeem(&amount, &f.a, &f.b, &f.third).is_err(),
            "case {case}"
        );
        assert_eq!(snapshot(&f, &f.b, &f.third, &f.a), before);
    }
}

// [정상 권한] 본인과 위임 실행자 모두 제3자에게 현금을 지급할 수 있다. 위임 한도는 지분 단위로 차감한다.
#[test]
fn wasm_redeem_owner_and_delegate_pay_receiver_and_consume_exact_allowance() {
    for delegated in [false, true] {
        let f = F::wasm();
        let lv = LendingVaultClient::new(&f.e, &f.lv);
        let operator = if delegated { &f.third } else { &f.b };
        let amount = 100 * SHARE_SCALE;
        if delegated {
            lv.approve(&f.b, operator, &(amount + 7), &1000);
        }
        let before = snapshot(&f, &f.b, operator, &f.a);
        authorize(&f, amount, &f.a, &f.b, operator, operator);
        assert_eq!(lv.redeem(&amount, &f.a, &f.b, operator), 100);
        assert_eq!(f.e.auths().len(), 1);
        assert_eq!(f.e.auths()[0].0, *operator);
        let after = snapshot(&f, &f.b, operator, &f.a);
        assert_eq!(after[0], before[0] - amount);
        assert_eq!(after[1], before[1] - amount);
        assert_eq!(after[2], if delegated { 7 } else { 0 });
        assert_eq!(after[3], before[3] - 100);
        assert_eq!(after[4], before[4]);
        assert_eq!(after[5], before[5] + 100);
        assert_eq!(after[6], before[6] - 100);
        assert_eq!(after[7], before[7]);
    }
}

// [입력 경계] 음수·보유량 초과는 거부한다. 0은 상태를 유지하고, 지분 최소 단위 1은 0현금으로 소각된다.
// 0·미세 지분도 실행자 승인을 생략하지 못하며, 위임 환매이면 실제 소각량만 allowance에서 차감한다.
#[test]
fn wasm_redeem_amount_boundaries_preserve_authorization_and_rounding() {
    let f = F::wasm();
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    lv.approve(&f.b, &f.third, &10, &1000);
    for amount in [-1, lv.balance(&f.b) + 1] {
        let before = snapshot(&f, &f.b, &f.b, &f.a);
        authorize(&f, amount, &f.a, &f.b, &f.b, &f.b);
        let error = if amount < 0 {
            VaultError::InvalidAmount
        } else {
            VaultError::InsufficientCash
        };
        assert_eq!(
            lv.try_redeem(&amount, &f.a, &f.b, &f.b),
            Err(Ok(error.into()))
        );
        assert_eq!(snapshot(&f, &f.b, &f.b, &f.a), before);
    }
    for amount in [0, 1] {
        let before = snapshot(&f, &f.b, &f.third, &f.a);
        f.e.mock_auths(&[]);
        assert!(lv.try_redeem(&amount, &f.a, &f.b, &f.third).is_err());
        assert_eq!(snapshot(&f, &f.b, &f.third, &f.a), before);
        authorize(&f, amount, &f.a, &f.b, &f.third, &f.third);
        assert_eq!(lv.redeem(&amount, &f.a, &f.b, &f.third), 0);
        let mut expected = before;
        expected[0] -= amount;
        expected[1] -= amount;
        expected[2] -= amount;
        assert_eq!(snapshot(&f, &f.b, &f.third, &f.a), expected);
    }
}

// [전송 실패 롤백] 수령자 또는 LV 현금 승인이 철회되면 소각·allowance 차감까지 전부 취소한다.
// 0현금 환매도 SAC 전송 조건을 우회한다고 가정하지 않고 직접 확인한다.
#[test]
fn wasm_redeem_frozen_cash_restores_supply_shares_allowance_and_balances() {
    for freeze_vault in [false, true] {
        for amount in [0, 1, 100 * SHARE_SCALE] {
            let f = F::wasm();
            let lv = LendingVaultClient::new(&f.e, &f.lv);
            lv.approve(&f.b, &f.third, &(100 * SHARE_SCALE), &1000);
            token::StellarAssetClient::new(&f.e, &f.cash)
                .set_authorized(if freeze_vault { &f.lv } else { &f.a }, &false);
            let before = snapshot(&f, &f.b, &f.third, &f.a);
            authorize(&f, amount, &f.a, &f.b, &f.third, &f.third);
            assert!(lv.try_redeem(&amount, &f.a, &f.b, &f.third).is_err());
            assert_eq!(snapshot(&f, &f.b, &f.third, &f.a), before);
        }
    }
}

// [자기 수령자] LV 자신에게 양수 현금을 보내면 잔고가 줄지 않으므로 TransferMismatch와 전체 취소를 확인한다.
#[test]
fn wasm_redeem_self_receiver_reverts_all_state_on_cash_delta_mismatch() {
    let f = F::wasm();
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let amount = 100 * SHARE_SCALE;
    lv.approve(&f.b, &f.third, &amount, &1000);
    let before = snapshot(&f, &f.b, &f.third, &f.lv);
    authorize(&f, amount, &f.lv, &f.b, &f.third, &f.third);
    assert_eq!(
        lv.try_redeem(&amount, &f.lv, &f.b, &f.third),
        Err(Ok(VaultError::TransferMismatch.into()))
    );
    assert_eq!(snapshot(&f, &f.b, &f.third, &f.lv), before);
}

// [담보 지분 보호] 재담보 중인 지분은 CV 소유다. 원래 대여자 서명만으로 CV를 실행자로 사칭하거나
// CV 지분 allowance 없이 직접 환매할 수 없고, 잠긴 지분의 Router 출금도 실패한다.
#[test]
fn wasm_redeem_cannot_bypass_locked_share_vault_custody() {
    let f = F::wasm();
    f.open();
    let mut params = f.market().config().params;
    params.collateral = f.lv.clone();
    params.collateral_market = Some(f.m.clone());
    params.grace_period = 0;
    params.liquidation_ltv = 0;
    params.lender = f.third.clone();
    params.borrow_ltv -= 100;
    let (market, upper_lv) = f.create(&params);
    LendingClient::new(&f.e, &upper_lv).deposit(&20000, &f.third, &f.third, &f.third);
    let cv_address = f.share_vault(&f.b, &f.lv);
    let locked = 10000 * SHARE_SCALE;
    RepoRouterClient::new(&f.e, &f.router).open(
        &f.b,
        &market,
        &locked,
        &locked,
        &8000,
        &params.maturity,
    );
    let cv = radius_collateral_vault::CollateralVaultClient::new(&f.e, &cv_address);
    let lv = LendingVaultClient::new(&f.e, &f.lv);
    let amount = 100 * SHARE_SCALE;
    for operator in [&f.b, &cv_address] {
        let before = snapshot(&f, &cv_address, operator, &f.b);
        let allocation = cv.allocation(&market);
        authorize(&f, amount, &f.b, &cv_address, operator, &f.b);
        assert!(lv.try_redeem(&amount, &f.b, &cv_address, operator).is_err());
        assert_eq!(snapshot(&f, &cv_address, operator, &f.b), before);
        assert_eq!(cv.allocation(&market), allocation);
        assert_eq!(cv.unencumbered(), 0);
    }
    // 정상 owner 승인으로 Router를 호출해도 잠긴 지분은 꺼낼 수 없다.
    f.e.mock_auths(&[MockAuth {
        address: &f.b,
        invoke: &MockAuthInvoke {
            contract: &f.router,
            fn_name: "withdraw",
            args: (&f.b, &market, amount).into_val(&f.e),
            sub_invokes: &[MockAuthInvoke {
                contract: &cv_address,
                fn_name: "withdraw",
                args: (amount,).into_val(&f.e),
                sub_invokes: &[],
            }],
        },
    }]);
    let before = snapshot(&f, &cv_address, &f.b, &f.b);
    assert_eq!(
        RepoRouterClient::new(&f.e, &f.router).try_withdraw(&f.b, &market, &amount),
        Err(Ok(radius_collateral_vault::Error::InsufficientFree.into()))
    );
    assert_eq!(snapshot(&f, &cv_address, &f.b, &f.b), before);
    assert_eq!(cv.allocation(&market), locked);
}
