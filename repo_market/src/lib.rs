#![no_std]
use radius_repo_types::*;
use soroban_sdk::{contract, contractevent, contractimpl, contracttype, Address, Env};
#[contracttype]
#[derive(Clone)]
enum Key {
    Config,
    Position(Address),
}
#[contractevent]
pub struct PositionOpened {
    pub holder: Address,
    pub p1: i128,
    pub p2: i128,
    pub maturity: u64,
}
#[contractevent]
pub struct Repaid {
    pub holder: Address,
    pub payer: Address,
    pub amount: i128,
}
#[contractevent]
pub struct MarginDeficit {
    pub holder: Address,
    pub cure_until: u64,
}
#[contractevent]
pub struct MarginCleared {
    pub holder: Address,
}
#[contractevent]
pub struct Liquidated {
    pub holder: Address,
    pub liquidator: Address,
    pub recipient: Address,
    pub paid: i128,
    pub seized: i128,
    pub discount: u32,
    pub loss: i128,
}
fn cfg(e: &Env) -> MarketConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
fn read(e: &Env, who: &Address) -> Option<Position> {
    let k = Key::Position(who.clone());
    if e.storage().persistent().has(&k) {
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
    }
    bump(e);
    e.storage().persistent().get(&k)
}
fn save(e: &Env, who: &Address, p: &Position) {
    let k = Key::Position(who.clone());
    e.storage().persistent().set(&k, p);
    e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
    bump(e);
}
fn vault(e: &Env, c: &MarketConfig, holder: &Address) -> Address {
    VaultFactoryClient::new(e, &c.vault_factory)
        .vault_of(holder, &c.params.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral))
}
fn claim(e: &Env, c: &MarketConfig, who: &Address) -> bool {
    let lv = LendingClient::new(e, &c.lending_vault);
    if lv.balance(who) > 0 {
        return true;
    }
    match VaultFactoryClient::new(e, &c.vault_factory).vault_of(who, &c.lending_vault) {
        Some(v) => lv.balance(&v) > 0,
        None => false,
    }
}
fn settle(e: &Env, holder: &Address, payer: &Address, amount: i128) {
    let c = cfg(e);
    let mut p = read(e, holder).unwrap();
    let due = p.due;
    LendingClient::new(e, &c.lending_vault).settle(holder, payer, &amount, &0);
    p.due = 0;
    p.cure_until = None;
    save(e, holder, &p);
    CollateralClient::new(e, &vault(e, &c, holder)).release(&e.current_contract_address());
    require(e, due > 0, Error::NoPosition);
    Repaid {
        holder: holder.clone(),
        payer: payer.clone(),
        amount,
    }
    .publish(e);
}
#[contract]
pub struct RepoMarket;
#[contractimpl]
impl RepoMarket {
    pub fn __constructor(e: Env, config: MarketConfig) {
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    pub fn config(e: Env) -> MarketConfig {
        cfg(&e)
    }
    pub fn position(e: Env, holder: Address) -> Option<Position> {
        read(&e, &holder)
    }
    pub fn amount_due(e: Env, holder: Address) -> i128 {
        read(&e, &holder).map(|p| p.due).unwrap_or(0)
    }
    pub fn accrued(e: Env, holder: Address) -> i128 {
        let c = cfg(&e);
        let p = read(&e, &holder).unwrap();
        if p.due == 0 {
            return 0;
        }
        if p.default_at.is_some() || e.ledger().timestamp() >= c.params.maturity {
            return p.due;
        }
        radius_repo_types::accrued(
            &e,
            p.principal,
            c.params.rate_bps,
            e.ledger().timestamp().saturating_sub(p.opened),
        )
        .min(p.due)
    }
    pub fn open_position(e: Env, holder: Address, collateral: i128, principal: i128) {
        let c = cfg(&e);
        c.router.require_auth();
        holder.require_auth();
        require(
            &e,
            principal >= c.params.min_principal && principal > 0 && collateral > 0,
            Error::InvalidAmount,
        );
        let r = RegistryClient::new(&e, &c.registry);
        require(&e, !r.openings_paused(), Error::Paused);
        require(
            &e,
            r.is_eligible(&holder, &c.params.collateral),
            Error::Ineligible,
        );
        require(
            &e,
            e.ledger().timestamp() < c.params.maturity,
            Error::Maturity,
        );
        require(&e, read(&e, &holder).is_none(), Error::PositionExists);
        let v = vault(&e, &c, &holder);
        require(
            &e,
            CollateralClient::new(&e, &v).allocation(&e.current_contract_address()) == collateral,
            Error::NoCollateral,
        );
        let p2 = radius_repo_types::accrued(
            &e,
            principal,
            c.params.rate_bps,
            c.params.maturity - e.ledger().timestamp(),
        );
        let p = Position {
            principal,
            due: p2,
            opened: e.ledger().timestamp(),
            cure_until: None,
            default_at: None,
        };
        save(&e, &holder, &p);
        LendingClient::new(&e, &c.lending_vault).pay_out(&holder, &principal, &p2);
        PositionOpened {
            holder,
            p1: principal,
            p2,
            maturity: c.params.maturity,
        }
        .publish(&e);
    }
    pub fn check_position(e: Env, holder: Address) -> bool {
        let c = cfg(&e);
        let p = match read(&e, &holder) {
            Some(p) => p,
            None => return false,
        };
        if p.due == 0 {
            return true;
        }
        let amount = CollateralClient::new(&e, &vault(&e, &c, &holder))
            .allocation(&e.current_contract_address());
        let val = AdapterClient::new(&e, &c.params.adapter).quote(
            &c.params.collateral,
            &c.params.cash,
            &amount,
        );
        p.due <= mul_div(&e, val, c.params.borrow_ltv as i128, 10000, false)
    }
    pub fn check_margin(e: Env, holder: Address) {
        let c = cfg(&e);
        let mut p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        if p.default_at.is_some() {
            return;
        }
        CollateralClient::new(&e, &vault(&e, &c, &holder)).sync_balance();
        if Self::check_position(e.clone(), holder.clone()) {
            if p.cure_until.is_some() {
                p.cure_until = None;
                save(&e, &holder, &p);
                MarginCleared { holder }.publish(&e)
            }
        } else if p.cure_until.is_none() {
            let until = time_add(&e, e.ledger().timestamp(), c.params.cure);
            p.cure_until = Some(until);
            save(&e, &holder, &p);
            MarginDeficit {
                holder,
                cure_until: until,
            }
            .publish(&e)
        }
    }
    pub fn repay(e: Env, holder: Address, payer: Address) {
        payer.require_auth();
        let p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        settle(&e, &holder, &payer, p.due);
    }
    pub fn repay_accrued(e: Env, holder: Address, payer: Address) {
        let c = cfg(&e);
        payer.require_auth();
        if c.params.lender != payer {
            c.params.lender.require_auth()
        }
        let p = read(&e, &holder).unwrap();
        require(
            &e,
            p.due > 0 && p.default_at.is_none() && e.ledger().timestamp() < c.params.maturity,
            Error::Maturity,
        );
        let amount = Self::accrued(e.clone(), holder.clone());
        settle(&e, &holder, &payer, amount);
    }
    pub fn is_claimant(e: Env, who: Address) -> bool {
        claim(&e, &cfg(&e), &who)
    }
    pub fn mark_default(e: Env, holder: Address, by: Address) {
        let c = cfg(&e);
        c.controller.require_auth();
        let mut p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        require(&e, p.default_at.is_none(), Error::AlreadyDefaulted);
        let now = e.ledger().timestamp();
        let expired = p.cure_until.map(|t| now >= t).unwrap_or(false);
        require(
            &e,
            now >= c.params.maturity || expired,
            Error::NotDefaultable,
        );
        // A cure may have been met by a direct token transfer after the last check.
        if now < c.params.maturity {
            CollateralClient::new(&e, &vault(&e, &c, &holder)).sync_balance();
            require(
                &e,
                !Self::check_position(e.clone(), holder.clone()),
                Error::NotDefaultable,
            );
            let due = radius_repo_types::accrued(
                &e,
                p.principal,
                c.params.rate_bps,
                now.saturating_sub(p.opened),
            )
            .min(p.due);
            if due < p.due {
                LendingClient::new(&e, &c.lending_vault).settle(&holder, &by, &0, &due);
                p.due = due;
            }
        }
        p.default_at = Some(now);
        save(&e, &holder, &p);
    }
    pub fn liquidation_threshold(e: Env, holder: Address) -> u32 {
        let c = cfg(&e);
        let p = read(&e, &holder).unwrap();
        let at = p.default_at.unwrap();
        let elapsed = e.ledger().timestamp().saturating_sub(at);
        if elapsed >= c.params.ladder {
            return 0;
        }
        mul_div(
            &e,
            c.params.borrow_ltv as i128,
            (c.params.ladder - elapsed) as i128,
            c.params.ladder as i128,
            false,
        ) as u32
    }
    pub fn liquidate(
        e: Env,
        holder: Address,
        liquidator: Address,
        recipient: Address,
        amount: i128,
        claimant: Address,
    ) {
        liquidator.require_auth();
        require(&e, amount > 0, Error::InvalidAmount);
        let c = cfg(&e);
        let mut p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        let at = p
            .default_at
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::NotDefaulted));
        let privileged = claim(&e, &c, &claimant)
            && (liquidator == claimant
                || RegistryClient::new(&e, &c.registry).is_delegate(&claimant, &liquidator))
            && recipient == claimant;
        let discount = if privileged {
            0
        } else {
            require(
                &e,
                e.ledger().timestamp() >= time_add(&e, at, c.params.priority),
                Error::Priority,
            );
            require(
                &e,
                RegistryClient::new(&e, &c.registry).is_eligible(&liquidator, &c.params.collateral),
                Error::Ineligible,
            );
            c.params.max_discount
        };
        let v = vault(&e, &c, &holder);
        let vc = CollateralClient::new(&e, &v);
        vc.sync_balance();
        let allocation = vc.allocation(&e.current_contract_address());
        let adapter = AdapterClient::new(&e, &c.params.adapter);
        let val = adapter.quote(&c.params.collateral, &c.params.cash, &allocation);
        if !privileged {
            require(
                &e,
                p.due
                    > mul_div(
                        &e,
                        val,
                        Self::liquidation_threshold(e.clone(), holder.clone()) as i128,
                        10000,
                        false,
                    ),
                Error::NotLiquidatable,
            );
        }
        require(
            &e,
            FactoryClient::new(&e, &c.market_factory).can_receive(&c.params.collateral, &recipient),
            Error::InvalidRecipient,
        );
        require(&e, amount <= p.due, Error::InvalidAmount);
        let target = mul_div(&e, amount, 10000, 10000 - discount as i128, false);
        let seized = adapter.amount_for_value(&c.params.collateral, &c.params.cash, &target);
        // Never overcharge for a smaller collateral delivery. Partial payments remain possible.
        require(&e, seized > 0 && seized <= allocation, Error::NoCollateral);
        let left = p.due - amount;
        let loss = if seized == allocation { left } else { 0 };
        let remaining = left - loss;
        LendingClient::new(&e, &c.lending_vault).settle(&holder, &liquidator, &amount, &remaining);
        if seized > 0 {
            vc.seize(&e.current_contract_address(), &recipient, &seized)
        }
        p.due = remaining;
        save(&e, &holder, &p);
        if remaining == 0 {
            vc.release(&e.current_contract_address())
        }
        Liquidated {
            holder,
            liquidator,
            recipient,
            paid: amount,
            seized,
            discount,
            loss,
        }
        .publish(&e);
    }
    /// Zero-collateral terminal settlement after default: no arbitrary admin write-off.
    pub fn settle_exhausted(e: Env, holder: Address) {
        let c = cfg(&e);
        let mut p = read(&e, &holder).unwrap();
        require(&e, p.default_at.is_some() && p.due > 0, Error::NotDefaulted);
        let v = vault(&e, &c, &holder);
        let vc = CollateralClient::new(&e, &v);
        vc.sync_balance();
        require(
            &e,
            vc.allocation(&e.current_contract_address()) == 0,
            Error::NoCollateral,
        );
        LendingClient::new(&e, &c.lending_vault).settle(&holder, &holder, &0, &0);
        p.due = 0;
        save(&e, &holder, &p);
    }
    pub fn keep_alive(e: Env, holder: Address) {
        let _ = read(&e, &holder);
    }
}
