#![no_std]
use radius_repo_types::*;
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env};
#[contracttype]
#[derive(Clone)]
enum Key {
    Factory,
    Registry,
    VaultFactory,
}
fn addr(e: &Env, k: Key) -> Address {
    bump(e);
    e.storage().instance().get(&k).unwrap()
}
fn config(e: &Env, market: &Address, holder: &Address) -> (MarketConfig, Address) {
    let f = addr(e, Key::Factory);
    let record = FactoryClient::new(e, &f)
        .market_info(market)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnknownMarket));
    let c = MarketClient::new(e, market).config();
    require(
        e,
        c.market_factory == f && c.params.collateral == record.collateral,
        Error::UnknownMarket,
    );
    let r = RegistryClient::new(e, &addr(e, Key::Registry));
    require(e, !r.openings_paused(), Error::Paused);
    require(
        e,
        r.is_eligible(holder, &record.collateral),
        Error::Ineligible,
    );
    let v = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral));
    (c, v)
}
#[contract]
pub struct RepoRouter;
#[contractimpl]
impl RepoRouter {
    pub fn __constructor(e: Env, factory: Address, registry: Address, vault_factory: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        bump(&e);
    }
    pub fn open(
        e: Env,
        holder: Address,
        market: Address,
        deposit_amount: i128,
        collateral: i128,
        principal: i128,
        maturity: u64,
    ) {
        holder.require_auth();
        require(
            &e,
            deposit_amount >= 0 && collateral > 0 && principal > 0,
            Error::InvalidAmount,
        );
        let (c, v) = config(&e, &market, &holder);
        require(
            &e,
            maturity == c.params.maturity && e.ledger().timestamp() < maturity,
            Error::Maturity,
        );
        let vc = CollateralClient::new(&e, &v);
        if deposit_amount > 0 {
            vc.deposit(&deposit_amount)
        }
        vc.lock(&market, &collateral);
        let m = MarketClient::new(&e, &market);
        m.open_position(&holder, &collateral, &principal);
        require(&e, m.check_position(&holder), Error::Undercollateralized);
    }
    pub fn top_up(e: Env, holder: Address, market: Address, deposit_amount: i128, amount: i128) {
        holder.require_auth();
        require(&e, deposit_amount >= 0 && amount > 0, Error::InvalidAmount);
        let f = addr(&e, Key::Factory);
        require(
            &e,
            FactoryClient::new(&e, &f).market_info(&market).is_some(),
            Error::UnknownMarket,
        );
        let m = MarketClient::new(&e, &market);
        let c = m.config();
        let p = m.position(&holder).unwrap();
        require(&e, p.default_at.is_none(), Error::AlreadyDefaulted);
        // Cure and repayment remain available during an openings pause or revoked eligibility.
        let v = VaultFactoryClient::new(&e, &addr(&e, Key::VaultFactory))
            .vault_of(&holder, &c.params.collateral)
            .unwrap();
        let vc = CollateralClient::new(&e, &v);
        if deposit_amount > 0 {
            vc.deposit(&deposit_amount)
        }
        vc.lock(&market, &amount);
        m.check_margin(&holder);
    }
}
