#![no_std]

// 시장별 Repo 포지션을 관리한다. 개시 원금(P1), 상환액(P2), 보충 기한과 부도 상태를 기록한다.
// Router가 개시를 요청하고, Market이 현금 볼트 정산과 담보 볼트 해제·압류를 연결한다.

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
// 시장 설정을 읽으며 인스턴스 TTL을 연장한다.
fn cfg(e: &Env) -> MarketConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
// 보유자별 포지션을 읽고 존재하는 항목의 TTL을 연장한다.
fn read(e: &Env, who: &Address) -> Option<Position> {
    let k = Key::Position(who.clone());
    if e.storage().persistent().has(&k) {
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
    }
    bump(e);
    e.storage().persistent().get(&k)
}
// 보유자별 포지션을 저장하고 TTL을 연장한다.
fn save(e: &Env, who: &Address, p: &Position) {
    let k = Key::Position(who.clone());
    e.storage().persistent().set(&k, p);
    e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
    bump(e);
}
// 보유자와 시장 담보에 해당하는 정식 볼트를 찾는다. 미배포 상태는 거부한다.
fn vault(e: &Env, c: &MarketConfig, holder: &Address) -> Address {
    VaultFactoryClient::new(e, &c.vault_factory)
        .vault_of(holder, &c.params.collateral)
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoCollateral))
}
// 현재 지분 또는 자신의 지분 볼트 잔고를 확인한다. 최초 대여자 주소만으로 판정하지 않는다.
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
// 현금 볼트에 상환을 수납시키고 채무를 0으로 만든 뒤 해당 시장의 담보 배정을 해제한다.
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
    // 팩토리가 전달한 시장 조건과 연결 주소를 저장한다. 이후 변경 API는 없다.
    pub fn __constructor(e: Env, config: MarketConfig) {
        require(
            &e,
            matches!(config.params.year_basis_days, 360 | 365) && config.min_debt > 0,
            Error::InvalidConfig,
        );
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    // 배포 시 고정한 설정을 조회한다.
    pub fn config(e: Env) -> MarketConfig {
        cfg(&e)
    }
    // 보유자의 원금·잔여 채무·개시·보충·부도 상태를 조회한다.
    pub fn position(e: Env, holder: Address) -> Option<Position> {
        read(&e, &holder)
    }
    // 저장된 잔여 상환액을 조회한다. 포지션이 없으면 0이다.
    pub fn amount_due(e: Env, holder: Address) -> i128 {
        read(&e, &holder).map(|p| p.due).unwrap_or(0)
    }
    // 만기 전 발생 이자를 계산한다. 만기 도달 또는 부도 선언 후에는 저장된 잔여 채무를 반환한다.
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
            c.params.year_basis_days,
        )
        .min(p.due)
    }
    // 고정 Router와 보유자의 승인을 요구한다. 담보 배정·만기·자격을 검사하고 P2 기록 후 P1을 지급한다.
    // 최종 담보 가치 검사는 이 호출을 감싼 Router가 수행하며 실패 시 전체 거래가 되돌아간다.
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
            c.params.year_basis_days,
        );
        require(&e, p2 >= c.min_debt, Error::InvalidAmount);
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
    // 담보를 현금 가치로 환산하여 잔여 채무가 차입 LTV 이내인지 검사한다.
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
    // 실제 담보 잔고를 동기화한 뒤 부족하면 보충 기한을 시작하고 충분하면 해제한다.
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
    // 지급자의 승인으로 저장된 잔여 채무 전액을 상환한다. 신규 개시 pause와 별개다.
    pub fn repay(e: Env, holder: Address, payer: Address) {
        payer.require_auth();
        let p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        settle(&e, &holder, &payer, p.due);
    }
    // 만기 전 정상 포지션을 발생 이자로 상환한다. 지급자와 고정 대여자 모두 동의해야 한다.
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
    // 양측이 승인한 계산 시각으로 금액을 고정한다. 원장 사이의 시간 변화가
    // settle·토큰 전송의 서명된 승인 인자를 바꾸지 않도록 하는 공개 네트워크 경로다.
    // 과거 기준 시각의 이자 할인을 수락하는 고정 대여자의 공동 승인이 반드시 필요하다.
    pub fn repay_accrued_at(e: Env, holder: Address, payer: Address, as_of: u64) {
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
        require(
            &e,
            as_of >= p.opened && as_of <= e.ledger().timestamp(),
            Error::Maturity,
        );
        let amount = radius_repo_types::accrued(
            &e,
            p.principal,
            c.params.rate_bps,
            as_of - p.opened,
            c.params.year_basis_days,
        )
        .min(p.due);
        settle(&e, &holder, &payer, amount);
    }
    // 지분 직접 보유 또는 본인의 지분 볼트 보유를 통해 현재 청구권자인지 확인한다.
    pub fn is_claimant(e: Env, who: Address) -> bool {
        claim(&e, &cfg(&e), &who)
    }
    // 고정 MaturityController만 호출할 수 있다. 조기 부도는 담보 부족을 재검사하고 채무를 발생 이자로 조정한다.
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
                c.params.year_basis_days,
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
    // 부도 후 경과 시간에 따라 차입 LTV에서 0까지 선형으로 내려가는 청산 기준을 계산한다.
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
    // 청산인의 승인으로 현금을 수납하고 수령자에게 담보를 전송한다. 우선권·할인·수취 자격을 검사한다.
    // 담보가 전부 소진되면 남은 채권을 손실로 정산한다. 전송 실패는 현금 정산까지 되돌린다.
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
        // 현재 청구권자(또는 그 대리인)가 청구권자에게 담보를 보내는 경우에만 우선·무할인 경로를 허용한다.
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
        // 청산인이 낸 현금에 할인율을 반영한 담보 가치를 계산하고 실제 담보 수량은 내림 환산한다.
        let target = mul_div(&e, amount, 10000, 10000 - discount as i128, false);
        let seized = adapter.amount_for_value(&c.params.collateral, &c.params.cash, &target);
        // Never overcharge for a smaller collateral delivery. Partial payments remain possible.
        require(&e, seized > 0 && seized <= allocation, Error::NoCollateral);
        let left = p.due - amount;
        // 담보 전량을 넘긴 경우만 잔여 채권을 손실로 확정한다. 일부 청산이면 잔여 채무를 유지한다.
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
    // 부도 상태이며 실제 배정 담보가 0일 때만 남은 채권을 손실 처리한다. 임의 관리자 탕감 기능이 아니다.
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
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(e: Env, holder: Address) {
        let _ = read(&e, &holder);
    }
}

#[cfg(test)]
mod test;
