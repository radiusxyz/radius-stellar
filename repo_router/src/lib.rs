#![no_std]

// 차입자의 예치 → 담보 잠금 → 시장 개시 → 최종 건전성 검사를 한 거래로 묶는 진입점이다.
// 중간 단계가 실패하면 현금과 담보의 변경도 함께 롤백된다.

use radius_repo_types::*;
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Map, Vec};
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
    r.can_enter(holder, &record.collateral);
    let v = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral));
    (c, v)
}
/// Supported Radius operations; all amounts are token base units.
/// Deposit/Withdraw use a registered market to resolve the holder's vault.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BatchAction {
    Deposit(Address, i128),
    Lock(Address, i128),
    Open(Address, i128, u64),
    Repay(Address),
    Withdraw(Address, i128),
}
pub const MAX_BATCH_ACTIONS: u32 = 16;

// Exit and cure operations must remain usable while openings are paused.
fn batch_config(e: &Env, market: &Address, holder: &Address) -> (MarketConfig, Address) {
    let factory = addr(e, Key::Factory);
    let record = FactoryClient::new(e, &factory)
        .market_info(market)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::UnknownMarket));
    let c = MarketClient::new(e, market).config();
    require(
        e,
        c.market_factory == factory
            && c.params.collateral == record.collateral
            && c.router == e.current_contract_address(),
        Error::UnknownMarket,
    );
    let v = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral));
    let vc = CollateralClient::new(e, &v);
    require(
        e,
        vc.owner() == *holder && vc.asset() == record.collateral,
        Error::InvalidConfig,
    );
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
    /// Atomic, holder-authorized composition. No arbitrary external calls.
    pub fn batch(e: Env, holder: Address, actions: Vec<BatchAction>) {
        holder.require_auth();
        require(
            &e,
            !actions.is_empty() && actions.len() <= MAX_BATCH_ACTIONS,
            Error::InvalidAmount,
        );
        let mut touched: Map<Address, bool> = Map::new(&e);
        let mut vaults: Vec<Address> = Vec::new(&e);
        let mut locked: Vec<Address> = Vec::new(&e);
        for action in actions.iter() {
            let market = match &action {
                BatchAction::Deposit(m, _)
                | BatchAction::Lock(m, _)
                | BatchAction::Open(m, _, _)
                | BatchAction::Repay(m)
                | BatchAction::Withdraw(m, _) => m.clone(),
            };
            let (c, v) = batch_config(&e, &market, &holder);
            if !vaults.contains(&v) {
                vaults.push_back(v.clone());
            }
            if !touched.contains_key(market.clone()) {
                touched.set(market.clone(), false);
            }
            let vc = CollateralClient::new(&e, &v);
            let mc = MarketClient::new(&e, &market);
            match action {
                BatchAction::Deposit(_, amount) => vc.deposit(&amount),
                BatchAction::Withdraw(_, amount) => vc.withdraw(&amount),
                BatchAction::Lock(_, amount) => {
                    if let Some(p) = mc.position(&holder) {
                        require(&e, p.due > 0, Error::NoPosition);
                        require(&e, p.default_at.is_none(), Error::AlreadyDefaulted);
                    } else {
                        config(&e, &market, &holder);
                    }
                    vc.lock(&market, &amount);
                    if !locked.contains(&market) {
                        locked.push_back(market.clone());
                    }
                }
                BatchAction::Open(_, principal, maturity) => {
                    config(&e, &market, &holder);
                    require(&e, maturity == c.params.maturity, Error::Maturity);
                    mc.open_position(&holder, &vc.allocation(&market), &principal);
                    touched.set(market.clone(), true);
                }
                BatchAction::Repay(_) => {
                    mc.repay(&holder, &holder);
                }
            }
        }
        // Synchronization may affect every allocation in a shared vault,
        // including markets omitted from the user-provided action list.
        for v in vaults.iter() {
            let vc = CollateralClient::new(&e, &v);
            vc.sync_balance();
            for allocation in vc.allocations().iter() {
                batch_config(&e, &allocation.market, &holder);
                if !touched.contains_key(allocation.market.clone()) {
                    touched.set(allocation.market, false);
                }
            }
        }
        // A standalone lock must not strand funds without a position.
        for market in locked.iter() {
            require(
                &e,
                MarketClient::new(&e, &market).position(&holder).is_some(),
                Error::NoPosition,
            );
        }
        for (market, opened) in touched.iter() {
            let mc = MarketClient::new(&e, &market);
            if let Some(p) = mc.position(&holder) {
                if p.due > 0 {
                    if opened {
                        require(&e, mc.check_position(&holder), Error::Undercollateralized);
                    }
                    // Partial cures remain valid and preserve/start the cure period.
                    mc.check_margin(&holder);
                }
            }
        }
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
            deposit_amount >= 0 && collateral >= 0 && principal > 0,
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
        // 추가 차입은 기존 배정 담보를 재사용할 수 있다. collateral은 추가 잠금량이다.
        if collateral > 0 {
            vc.lock(&market, &collateral);
        } else {
            // 추가 예치·잠금이 없어도 발행자 회수 등 실제 잔고 변화를 반영한다.
            vc.sync_balance();
        }
        let m = MarketClient::new(&e, &market);
        m.open_position(&holder, &vc.allocation(&market), &principal);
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

#[cfg(test)]
mod test;
