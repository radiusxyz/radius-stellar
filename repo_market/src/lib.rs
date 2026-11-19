#![no_std]

// 시장별 Repo 포지션을 관리한다. 개시 원금(P1), 상환액(P2), 만기 유예와 부도 상태를 기록한다.
// Router가 개시를 요청하고, Market이 현금 볼트 정산과 담보 볼트 해제를 연결한다. 청산은 추후 구현한다.

use radius_repo_types::*;
use soroban_sdk::{contract, contractevent, contractimpl, contracttype, Address, Env, U256};
#[contracttype]
#[derive(Clone)]
enum Key {
    Config,
    FirstBorrower,
    Position(Address),
    PrincipalTimesStart(Address),
    LastDraw(Address),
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
}
#[contractevent]
pub struct MarginCleared {
    pub holder: Address,
}
// 향후 청산 정산을 위한 이벤트 타입. 현재 미지원 경로에서는 발행하지 않는다.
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
// 각 차입 원금 × 실행 시각의 합. 추가 차입 전 기간의 이자를 새 원금에 부과하지 않는다.
fn weighted_start(e: &Env, holder: &Address, p: &Position) -> U256 {
    // 이자 가중합과 마지막 차입 시각은 함께 보존해야 과거 시각 상환을 막을 수 있다.
    let last = Key::LastDraw(holder.clone());
    if e.storage().persistent().has(&last) {
        e.storage().persistent().extend_ttl(&last, 100_000, 500_000);
    }
    let k = Key::PrincipalTimesStart(holder.clone());
    if e.storage().persistent().has(&k) {
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
    }
    e.storage().persistent().get(&k).unwrap_or_else(|| {
        U256::from_u128(e, p.principal as u128).mul(&U256::from_u128(e, p.opened as u128))
    })
}
// 원금·시간 가중합으로 전체 이자를 한 번만 올림한다.
fn draw_debt(e: &Env, c: &MarketConfig, principal: i128, ps: &U256, at: u64) -> i128 {
    let elapsed = U256::from_u128(e, principal as u128)
        .mul(&U256::from_u128(e, at.min(c.params.maturity) as u128))
        .sub(ps);
    let numerator = elapsed.mul(&U256::from_u128(e, c.params.apr as u128));
    let denominator = U256::from_u128(e, 10000 * c.params.year_basis_days as u128 * 86400);
    let q = numerator.div(&denominator);
    let interest = q
        .to_u128()
        .and_then(|n| i128::try_from(n).ok())
        .unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::Overflow));
    add(
        e,
        principal,
        if numerator != q.mul(&denominator) {
            add(e, interest, 1)
        } else {
            interest
        },
    )
}
// 현금 볼트에 상환을 수납시키고 채무를 0으로 만든 뒤 해당 시장의 담보 배정을 해제한다.
fn settle(e: &Env, holder: &Address, payer: &Address, amount: i128) {
    let c = cfg(e);
    let mut p = read(e, holder).unwrap();
    let due = p.due;
    LendingClient::new(e, &c.lending_vault).settle(holder, payer, &amount, &0);
    p.due = 0;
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
        let _ = time_add(&e, config.params.maturity, config.params.grace_period);
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    // 배포 시 고정한 설정을 조회한다.
    pub fn config(e: Env) -> MarketConfig {
        cfg(&e)
    }
    // 지정 차입자 또는 처음 성공한 차입자를 조회한다. 상환 후에도 고정은 유지한다.
    pub fn borrower(e: Env) -> Option<Address> {
        let c = cfg(&e);
        c.params
            .designated_borrower
            .or_else(|| e.storage().instance().get(&Key::FirstBorrower))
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
        draw_debt(
            &e,
            &c,
            p.principal,
            &weighted_start(&e, &holder, &p),
            e.ledger().timestamp(),
        )
        .min(p.due)
    }
    // 고정 Router와 보유자의 승인을 요구한다. 담보 배정·만기·자격을 검사하고 P2 기록 후 P1을 지급한다.
    // 최종 담보 가치 검사는 이 호출을 감싼 Router가 수행하며 실패 시 전체 거래가 되돌아간다.
    pub fn open_position(e: Env, holder: Address, collateral: i128, principal: i128) {
        let c = cfg(&e);
        c.router.require_auth();
        holder.require_auth();
        // 지정 차입자가 있으면 해당 주소만 개시한다. 대리인은 기존 승인 트리를 사용한다.
        require(
            &e,
            Self::borrower(e.clone())
                .as_ref()
                .map_or(true, |who| who == &holder),
            Error::Ineligible,
        );
        require(&e, principal > 0 && collateral > 0, Error::InvalidAmount);
        let r = RegistryClient::new(&e, &c.registry);
        r.can_enter(&holder, &c.params.collateral);
        require(
            &e,
            e.ledger().timestamp() < c.params.maturity,
            Error::Maturity,
        );
        let previous = read(&e, &holder).filter(|p| p.due > 0);
        if let Some(p) = &previous {
            require(&e, p.default_at.is_none(), Error::AlreadyDefaulted);
        }
        let v = vault(&e, &c, &holder);
        require(
            &e,
            CollateralClient::new(&e, &v).allocation(&e.current_contract_address()) == collateral,
            Error::NoCollateral,
        );
        // 첫 차입에만 원금 기준 최소 채무와 현금 대비 최소 차입 비율을 적용한다.
        if previous.is_none() {
            let cash = LendingClient::new(&e, &c.lending_vault).available_cash();
            let minimum = mul_div(&e, cash, c.params.min_first_draw_bps as i128, 10000, true);
            require(
                &e,
                principal >= minimum && principal >= c.min_debt,
                Error::InvalidAmount,
            );
        }
        let now = e.ledger().timestamp();
        let old_due = previous.as_ref().map_or(0, |p| p.due);
        let total_principal = add(&e, previous.as_ref().map_or(0, |p| p.principal), principal);
        let ps = previous
            .as_ref()
            .map_or_else(
                || U256::from_u128(&e, 0),
                |p| weighted_start(&e, &holder, p),
            )
            .add(&U256::from_u128(&e, principal as u128).mul(&U256::from_u128(&e, now as u128)));
        let p2 = draw_debt(&e, &c, total_principal, &ps, c.params.maturity);
        let p = Position {
            principal: total_principal,
            due: p2,
            opened: previous.as_ref().map_or(now, |p| p.opened),
            default_at: None,
        };
        let key = Key::PrincipalTimesStart(holder.clone());
        e.storage().persistent().set(&key, &ps);
        e.storage().persistent().extend_ttl(&key, 100_000, 500_000);
        let key = Key::LastDraw(holder.clone());
        e.storage().persistent().set(&key, &now);
        e.storage().persistent().extend_ttl(&key, 100_000, 500_000);
        // 뒤의 지급·Router 최종 검사가 실패하면 이 고정도 원자적으로 취소된다.
        if c.params.designated_borrower.is_none()
            && !e.storage().instance().has(&Key::FirstBorrower)
        {
            e.storage().instance().set(&Key::FirstBorrower, &holder);
        }
        save(&e, &holder, &p);
        LendingClient::new(&e, &c.lending_vault).pay_out(&holder, &principal, &(p2 - old_due));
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
            &c.params.asset,
            &amount,
        );
        p.due <= mul_div(&e, val, c.params.borrow_ltv as i128, 10000, false)
    }
    // 잔고를 동기화하고 부족 여부를 알린다. 조기 부도·보충 기한 정책은 추후 구현한다.
    pub fn check_margin(e: Env, holder: Address) {
        let c = cfg(&e);
        let p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        CollateralClient::new(&e, &vault(&e, &c, &holder)).sync_balance();
        if Self::check_position(e.clone(), holder.clone()) {
            MarginCleared { holder }.publish(&e);
        } else {
            MarginDeficit { holder }.publish(&e);
        }
    }
    // 약정 채무 전액을 상환한다. 만기·유예 기간 이후에도 상환할 수 있다.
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
            as_of
                >= e.storage()
                    .persistent()
                    .get::<_, u64>(&Key::LastDraw(holder.clone()))
                    .unwrap_or(p.opened)
                && as_of <= e.ledger().timestamp(),
            Error::Maturity,
        );
        let amount =
            draw_debt(&e, &c, p.principal, &weighted_start(&e, &holder, &p), as_of).min(p.due);
        settle(&e, &holder, &payer, amount);
    }
    // 지분 직접 보유 또는 본인의 지분 볼트 보유를 통해 현재 청구권자인지 확인한다.
    pub fn is_claimant(e: Env, who: Address) -> bool {
        claim(&e, &cfg(&e), &who)
    }
    // 고정 Controller만 호출한다. 만기 + grace_period부터 부도 상태를 기록한다.
    pub fn mark_default(e: Env, holder: Address, by: Address) {
        let _ = by;
        let c = cfg(&e);
        c.controller.require_auth();
        let mut p = read(&e, &holder).unwrap();
        require(&e, p.due > 0, Error::NoPosition);
        require(&e, p.default_at.is_none(), Error::AlreadyDefaulted);
        let now = e.ledger().timestamp();
        require(
            &e,
            now >= time_add(&e, c.params.maturity, c.params.grace_period),
            Error::NotDefaultable,
        );
        p.default_at = Some(now);
        save(&e, &holder, &p);
    }
    // Future TODO: 할인·ladder·우선 청산·손실 정산 정책 확정 전에는 자산을 이동하지 않는다.
    pub fn liquidation_threshold(e: Env, holder: Address) -> u32 {
        let _ = holder;
        soroban_sdk::panic_with_error!(&e, Error::LiquidationNotSupported)
    }
    pub fn liquidate(
        e: Env,
        holder: Address,
        liquidator: Address,
        recipient: Address,
        amount: i128,
        claimant: Address,
    ) {
        let _ = (holder, liquidator, recipient, amount, claimant);
        soroban_sdk::panic_with_error!(&e, Error::LiquidationNotSupported)
    }
    pub fn settle_exhausted(e: Env, holder: Address) {
        let _ = holder;
        soroban_sdk::panic_with_error!(&e, Error::LiquidationNotSupported)
    }
    // 저장 상태를 읽어 TTL을 연장한다. 자산 이동이나 포지션 개시는 하지 않는다.
    pub fn keep_alive(e: Env, holder: Address) {
        let _ = read(&e, &holder);
    }
}

#[cfg(test)]
mod test;
