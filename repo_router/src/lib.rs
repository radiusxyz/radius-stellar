#![no_std]

// 차입자의 예치 → 담보 잠금 → 시장 개시 → 최종 건전성 검사를 한 거래로 묶는 진입점이다.
// 중간 단계가 실패하면 현금과 담보의 변경도 함께 롤백된다.

use radius_repo_types::*;
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env};
#[contracttype]
#[derive(Clone)]
enum Key {
    Factory,
    Registry,
    VaultFactory,
}
// 저장 키에 대응하는 고정 컨트랙트 주소를 읽는다.
fn addr(e: &Env, k: Key) -> Address {
    bump(e);
    e.storage().instance().get(&k).unwrap()
}
// 등록 시장의 출처와 담보, 신규 개시 중지 상태, 보유자 자격, 담보 볼트 존재 여부를 검사한다.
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
    // 호출할 MarketFactory·Registry·VaultFactory 주소를 고정한다.
    pub fn __constructor(e: Env, factory: Address, registry: Address, vault_factory: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        bump(&e);
    }
    // 보유자 승인을 받아 필요한 예치와 담보 잠금을 수행하고 대출을 연 뒤 최종 LTV를 검사한다.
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
    // 보유자 승인을 받아 기존 포지션의 담보를 늘리고 보충 상태를 재검사한다. 부도 후에는 거부한다.
    // 신규 개시 pause는 이 경로를 막지 않지만 실제 토큰 전송에는 SAC 제한이 적용된다.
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
