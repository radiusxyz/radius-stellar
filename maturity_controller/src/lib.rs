#![no_std]

// 만기 + grace_period 도달과 부도 선언자의 서명을 검사한다.
// 실제 포지션 변경은 연결된 RepoMarket의 mark_default에 요청한다.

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
    // 시장 출처 확인용 팩토리와 대리인 조회용 Registry를 고정한다.
    pub fn __constructor(e: Env, factory: Address, registry: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Registry, &registry);
        bump(&e);
    }
    // 유예 종료 이후 누구나 서명하여 등록 시장의 부도를 선언할 수 있다.
    // claimant 인자는 호출 호환용이며 청구권자 우선권 정책은 현재 적용하지 않는다.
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
        let _ = (registry, claimant); // 우선권·대리인별 청산 정책은 추후 구현한다.
        let p = m.position(&holder).unwrap();
        require(
            &e,
            p.due > 0 && p.default_at.is_none(),
            Error::NotDefaultable,
        );
        let eligible_at = time_add(&e, c.params.maturity, c.params.grace_period);
        require(
            &e,
            e.ledger().timestamp() >= eligible_at,
            Error::NotDefaultable,
        );
        m.mark_default(&holder, &by);
        DefaultDeclared { market, holder, by }.publish(&e);
    }
}

#[cfg(test)]
mod test;
