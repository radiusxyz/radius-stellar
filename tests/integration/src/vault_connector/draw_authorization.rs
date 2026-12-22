//! #76 · 차입자의 자격과 기초 담보를 실제로 보관하는 볼트의 SAC 승인을 분리함
use super::*;
use crate::test::snapshot::snapshot;
use radius_collateral_vault::CollateralVaultClient;
use radius_repo_router::BatchAction;
use radius_repo_types::Error;
use soroban_sdk::{contract, contractimpl};

// 첫 차입은 사전 예치한 자유 담보를 잠금. 추가 차입은 기존 할당만 사용함
fn draw(f: &F, batch: bool, additional: bool, allowed: bool) {
    let router = RepoRouterClient::new(&f.e, &f.router);
    let market = f.market();
    let maturity = market.config().params.maturity;
    let principal = if additional { 50 } else { 9_000 };
    let cash = token::Client::new(&f.e, &f.cash);
    let before = snapshot(f);
    let balance = cash.balance(&f.a);
    let borrower = market.borrower();
    let result = if batch {
        let mut actions = Vec::new(&f.e);
        if !additional {
            actions.push_back(BatchAction::Lock(f.m.clone(), 10_000));
        }
        actions.push_back(BatchAction::Open(f.m.clone(), principal, maturity));
        router.try_batch(&f.a, &actions)
    } else {
        let lock = if additional { 0 } else { 10_000 };
        router.try_open(&f.a, &f.m, &0, &lock, &principal, &maturity)
    };
    if allowed {
        assert_eq!(result, Ok(Ok(())));
        assert_eq!(cash.balance(&f.a), balance + principal);
        assert_eq!(market.borrower(), Some(f.a.clone()));
    } else {
        assert_eq!(result, Err(Ok(Error::Ineligible.into())));
        assert_eq!(snapshot(f), before);
        assert_eq!(market.borrower(), borrower);
    }
}

fn independent_revocation(batch: bool, additional: bool) {
    let f = F::wasm();
    let issuer = token::StellarAssetClient::new(&f.e, &f.coll);
    let registry = ParticipantRegistryClient::new(&f.e, &f.registry);
    if additional {
        f.open();
    } else {
        CollateralVaultClient::new(&f.e, &f.cv).deposit(&10_000);
        assert_eq!(f.market().borrower(), None);
    }
    // 볼트는 별도 KYC 기록이 없어도 자기 SAC 승인으로 보유할 수 있음
    assert!(!registry.is_eligible(&f.cv, &f.coll));
    for revoked in [&f.cv, &f.a] {
        issuer.set_authorized(revoked, &false);
        assert_eq!(registry.is_eligible(&f.a, &f.coll), revoked != &f.a);
        assert_eq!(
            registry.is_vault_authorized(&f.cv, &f.coll),
            revoked != &f.cv
        );
        draw(&f, batch, additional, false);
        issuer.set_authorized(revoked, &true);
    }
    draw(&f, batch, additional, true);
}

#[test]
fn first_draw_from_free_collateral_requires_both_approvals() {
    independent_revocation(false, false);
}

#[test]
fn zero_deposit_additional_draw_requires_both_approvals() {
    independent_revocation(false, true);
}

#[test]
fn batch_first_and_additional_draw_require_both_approvals() {
    independent_revocation(true, false);
    independent_revocation(true, true);
}

// 한 거래 도중 외부 발행자 거래를 끼워 넣을 수 없으므로 Registry만 대역으로 교체함
// 현금 잔액으로 지급 전과 후를 구분해 한쪽 검사만 실패시킴
#[contract]
struct Lookup;
#[contractimpl]
impl Lookup {
    pub fn __constructor(e: Env, cash: Address, holder: Address, after: bool, error: bool) {
        let before = token::Client::new(&e, &cash).balance(&holder);
        e.storage()
            .instance()
            .set(&0u32, &(cash, holder, before, after, error));
    }

    pub fn can_borrow(_e: Env, _participant: Address, _asset: Address) {}

    pub fn is_vault_authorized(e: Env, vault: Address, asset: Address) -> Result<bool, Error> {
        let (cash, holder, before, after, error): (Address, Address, i128, bool, bool) =
            e.storage().instance().get(&0u32).unwrap();
        let paid = token::Client::new(&e, &cash).balance(&holder) > before;
        if paid == after {
            if error {
                return Err(Error::InvalidConfig);
            }
            return Ok(false);
        }
        Ok(token::StellarAssetClient::new(&e, &asset).authorized(&vault))
    }
}

#[test]
fn lookup_errors_before_payout_and_final_rejection_roll_back_the_draw() {
    for (after, error) in [(false, true), (true, false), (true, true)] {
        for batch in [false, true] {
            for additional in [false, true] {
                let f = F::wasm();
                if additional {
                    f.open();
                } else {
                    CollateralVaultClient::new(&f.e, &f.cv).deposit(&10_000);
                }
                f.e.register_at(
                    &f.registry,
                    Lookup,
                    (f.cash.clone(), f.a.clone(), after, error),
                );
                draw(&f, batch, additional, false);
            }
        }
    }
}
