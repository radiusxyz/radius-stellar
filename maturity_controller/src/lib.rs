#![no_std]
use radius_repo_types::*;
use soroban_sdk::{contract, contractevent, contractimpl, contracttype, Address, Env};
#[contracttype]
#[derive(Clone)]
enum Key {
    Factory,
    Registry,
}
#[contractevent]
pub struct DefaultDeclared {
    pub market: Address,
    pub holder: Address,
    pub by: Address,
}
#[contract]
pub struct MaturityController;
#[contractimpl]
impl MaturityController {
    pub fn __constructor(e: Env, factory: Address, registry: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Registry, &registry);
        bump(&e);
    }
    pub fn declare_default(
        e: Env,
        market: Address,
        holder: Address,
        by: Address,
        claimant: Address,
    ) {
        by.require_auth();
        let factory: Address = e.storage().instance().get(&Key::Factory).unwrap();
        let registry: Address = e.storage().instance().get(&Key::Registry).unwrap();
        bump(&e);
        require(
            &e,
            FactoryClient::new(&e, &factory)
                .market_info(&market)
                .is_some(),
            Error::UnknownMarket,
        );
        let m = MarketClient::new(&e, &market);
        let c = m.config();
        require(
            &e,
            c.controller == e.current_contract_address(),
            Error::InvalidConfig,
        );
        // Refresh clawback/donation effects before testing cure expiration.
        if e.ledger().timestamp() < c.params.maturity {
            m.check_margin(&holder);
        }
        let p = m.position(&holder).unwrap();
        require(
            &e,
            p.due > 0 && p.default_at.is_none(),
            Error::NotDefaultable,
        );
        let now = e.ledger().timestamp();
        let mut eligible_at = c.params.maturity;
        if let Some(t) = p.cure_until {
            eligible_at = eligible_at.min(t)
        }
        require(&e, now >= eligible_at, Error::NotDefaultable);
        if now < time_add(&e, eligible_at, c.params.notice) {
            require(
                &e,
                m.is_claimant(&claimant)
                    && (by == claimant
                        || RegistryClient::new(&e, &registry).is_delegate(&claimant, &by)),
                Error::NotClaimant,
            );
        }
        m.mark_default(&holder, &by);
        DefaultDeclared { market, holder, by }.publish(&e);
    }
}
