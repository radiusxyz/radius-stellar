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
    can_borrow(e, holder, &record.collateral);
    let v = VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, &record.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral));
    (c, v)
}
// 신규 진입 중지와 보유자 자격을 Registry에서 검사한다. 실패하면 Registry 오류로 중단한다.
fn can_borrow(e: &Env, holder: &Address, collateral: &Address) {
    RegistryClient::new(e, &addr(e, Key::Registry)).can_borrow(holder, collateral);
}
// 최종 검사에서 이번 거래로 현금을 받은 기초 담보 볼트와 차입자의 자격만 다시 확인함
fn check_draw(e: &Env, holder: &Address, vault: &Address, collateral: &Address) {
    let registry = addr(e, Key::Registry);
    RegistryClient::new(e, &registry).can_borrow(holder, collateral);
    require_vault_authorized(e, &registry, vault, collateral);
}
/// 수량은 기초 토큰 최소 단위이며 Redeem만 CV 지분 최소 단위임
/// Deposit/Withdraw use a registered market to resolve the holder's vault.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BatchAction {
    Deposit(Address, i128),
    Lock(Address, i128),
    Open(Address, i128, u64),
    Repay(Address),
    Withdraw(Address, i128),
    // CV 지분 단위 환매이며 LV 환매와 구분함
    Redeem(Address, i128),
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
            && c.router == e.current_contract_address()
            && c.registry == addr(e, Key::Registry)
            && c.vault_factory == addr(e, Key::VaultFactory)
            && c.lending_vault == record.lending_vault
            && c.params.asset == record.cash
            && c.depth == record.depth
            && c.params.maturity == record.maturity,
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
// 변경 전후 배정을 합쳐, 동기화로 배정이 사라진 마켓도 검사 대상에 남긴다.
fn collect_markets(e: &Env, vault: &Address, markets: &mut Map<Address, bool>) {
    for a in CollateralClient::new(e, vault).allocations().iter() {
        markets.set(a.market, true);
    }
}
// 모든 CV 호출이 끝난 뒤 실행하여 CV → Market → CV 재진입을 피한다.
fn check_markets(e: &Env, holder: &Address, markets: &Map<Address, bool>) {
    for (market, _) in markets.iter() {
        require(
            e,
            MarketClient::new(e, &market).check_account_status(holder),
            Error::Undercollateralized,
        );
    }
}
// None은 해당 마켓 평가 실패임. 미평가를 청산 가능 또는 정상으로 처리하지 않음
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VaultAssessment {
    pub surplus: i128,
    pub shortfall: i128,
    pub free_loss: i128,
    pub allocation_loss: i128,
    pub markets: Map<Address, Option<LiquidationStatus>>,
}

fn holder_vault(e: &Env, holder: &Address, collateral: &Address) -> Address {
    VaultFactoryClient::new(e, &addr(e, Key::VaultFactory))
        .vault_of(holder, collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral))
}

fn assess(e: &Env, holder: &Address, vault: &Address) -> Map<Address, Option<LiquidationStatus>> {
    let mut results = Map::new(e);
    // 정식 볼트의 전체 할당 목록을 사용함. 전액 회수된 마켓도 검사 대상임
    for a in CollateralClient::new(e, vault).allocations().iter() {
        let status = match MarketClient::new(e, &a.market).try_liquidation_status(holder) {
            Ok(Ok(status)) => Some(status),
            _ => None,
        };
        results.set(a.market, status);
    }
    results
}

#[contract]
pub struct RepoRouter;

// 개설 중지와 무관하게 등록된 마켓만 정산함. 납부자 서명에 마켓과 모든 한도를 포함함
#[contractimpl]
impl RepoRouter {
    pub fn liquidate(e: Env, market: Address, request: LiquidationRequest) -> LiquidationQuote {
        request.liquidator.require_auth();
        batch_config(&e, &market, &request.holder);
        MarketClient::new(&e, &market).settle_direct(&request)
    }
    // 호출할 MarketFactory·Registry·VaultFactory 주소를 고정한다.
    pub fn __constructor(e: Env, factory: Address, registry: Address, vault_factory: Address) {
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Registry, &registry);
        e.storage()
            .instance()
            .set(&Key::VaultFactory, &vault_factory);
        bump(&e);
    }
    // 청산과 상환은 신규 차입 중지와 분리하여 마켓·볼트 연결만 검사함
    pub fn preview_liquidation(
        e: Env,
        market: Address,
        request: LiquidationRequest,
    ) -> LiquidationQuote {
        batch_config(&e, &market, &request.holder);
        MarketClient::new(&e, &market).preview_liquidation(&request)
    }
    pub fn router_links(e: Env) -> RouterLinks {
        RouterLinks {
            market_factory: addr(&e, Key::Factory),
            participants: addr(&e, Key::Registry),
            vault_factory: addr(&e, Key::VaultFactory),
        }
    }
    // 발행자 회수 후 누구나 호출 가능함. CV 호출이 끝난 뒤에만 각 마켓을 호출함
    pub fn sync_and_assess(e: Env, holder: Address, collateral: Address) -> VaultAssessment {
        let vault = holder_vault(&e, &holder, &collateral);
        let cv = CollateralClient::new(&e, &vault);
        let free = cv.recorded_free();
        let (surplus, shortfall) = cv.sync_balance();
        let free_loss = shortfall.min(free);
        let allocation_loss = shortfall - free_loss;
        let markets = if allocation_loss > 0 {
            assess(&e, &holder, &vault)
        } else {
            Map::new(&e)
        };
        VaultAssessment {
            surplus,
            shortfall,
            free_loss,
            allocation_loss,
            markets,
        }
    }
    // 이미 잔고를 동기화한 경우나 가격 복구 후 다시 평가할 때 사용함
    pub fn assess_vault(
        e: Env,
        holder: Address,
        collateral: Address,
    ) -> Map<Address, Option<LiquidationStatus>> {
        assess(&e, &holder, &holder_vault(&e, &holder, &collateral))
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
        // 공유 볼트는 한 번만 검사함. 상환·인출만 한 볼트를 진입 검사에 포함하지 않음
        let mut draws: Map<Address, Address> = Map::new(&e);
        let mut vaults: Vec<Address> = Vec::new(&e);
        let mut locked: Vec<Address> = Vec::new(&e);
        let mut strict = false;
        for action in actions.iter() {
            let market = match &action {
                BatchAction::Deposit(m, _)
                | BatchAction::Lock(m, _)
                | BatchAction::Open(m, _, _)
                | BatchAction::Repay(m)
                | BatchAction::Withdraw(m, _)
                | BatchAction::Redeem(m, _) => m.clone(),
            };
            let (c, v) = batch_config(&e, &market, &holder);
            if !vaults.contains(&v) {
                collect_markets(&e, &v, &mut touched);
                vaults.push_back(v.clone());
            }
            if !touched.contains_key(market.clone()) {
                touched.set(market.clone(), false);
            }
            let vc = CollateralClient::new(&e, &v);
            let mc = MarketClient::new(&e, &market);
            match action {
                BatchAction::Deposit(_, amount) => vc.deposit(&amount),
                BatchAction::Withdraw(_, amount) => {
                    strict = true;
                    vc.withdraw(&amount);
                }
                BatchAction::Redeem(_, amount) => {
                    strict = true;
                    vc.redeem(&amount);
                }
                BatchAction::Lock(_, amount) => {
                    if let Some(p) = mc.position(&holder) {
                        require(&e, p.due > 0, Error::NoPosition);
                    } else {
                        can_borrow(&e, &holder, &c.params.collateral);
                    }
                    vc.lock(&market, &amount);
                    if !locked.contains(&market) {
                        locked.push_back(market.clone());
                    }
                }
                BatchAction::Open(_, principal, maturity) => {
                    strict = true;
                    can_borrow(&e, &holder, &c.params.collateral);
                    require(&e, maturity == c.params.maturity, Error::Maturity);
                    mc.open_position(&holder, &vc.allocation(&market), &principal);
                    if c.params.collateral_market.is_none() {
                        draws.set(v, c.params.collateral);
                    }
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
        // 상환·보충만 하는 거래는 가격 장애나 남은 담보 부족으로 막지 않는다.
        if strict {
            check_markets(&e, &holder, &touched);
            for (vault, collateral) in draws.iter() {
                check_draw(&e, &holder, &vault, &collateral);
            }
        }
    }
    // 출금을 배치와 같은 최종 검사 경로로 보낸다.
    pub fn withdraw(e: Env, holder: Address, market: Address, amount: i128) {
        let actions = soroban_sdk::vec![&e, BatchAction::Withdraw(market, amount)];
        Self::batch(e, holder, actions);
    }
    // CV 지분 환매도 출금과 동일한 전체 관련 마켓 최종 검사를 적용함
    pub fn redeem(e: Env, holder: Address, market: Address, amount: i128) {
        let actions = soroban_sdk::vec![&e, BatchAction::Redeem(market, amount)];
        Self::batch(e, holder, actions);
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
        let mut touched = Map::new(&e);
        touched.set(market.clone(), true);
        collect_markets(&e, &v, &mut touched);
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
        vc.sync_balance();
        collect_markets(&e, &v, &mut touched);
        check_markets(&e, &holder, &touched);
        if c.params.collateral_market.is_none() {
            check_draw(&e, &holder, &v, &c.params.collateral);
        }
    }
    // 보유자 승인으로 담보를 보충한다. 만기 후에도 가격 검사 없이 일부 부족을 허용한다.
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
        let p = m
            .position(&holder)
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::NoPosition));
        require(&e, p.due > 0, Error::NoPosition);
        // Cure and repayment remain available during an openings pause or revoked eligibility.
        let v = holder_vault(&e, &holder, &c.params.collateral);
        let vc = CollateralClient::new(&e, &v);
        if deposit_amount > 0 {
            vc.deposit(&deposit_amount)
        }
        vc.lock(&market, &amount);
        // 보충만으로 부족분을 모두 해소하지 못해도 허용한다. 가격 점검은 별도 호출한다.
    }
}

#[cfg(test)]
mod test;
