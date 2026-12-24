#![no_std]

// 시장별 Repo 포지션을 관리한다. 만기 전에는 차입하고 만기부터 원금+약정 이자(P2)를 전액 상환한다.
// Router가 개시를 요청하고, Market이 현금 볼트 정산과 담보 볼트 해제를 연결한다. 직접 청산은 고정 Router를 통해서만 실행함

mod liquidation;
mod valuation;
use radius_repo_types::*;
use soroban_sdk::{contract, contractevent, contractimpl, contracttype, Address, Env, U256};
#[contracttype]
#[derive(Clone)]
enum Key {
    Config,
    FirstBorrower,
    // 기존 상환 경로의 압류 검사 키를 유지함
    Seizing,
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
// 채무 종료를 알린다. 담보 토큰의 실제 인출 완료를 뜻하지 않는다.
#[contractevent]
pub struct PositionClosed {
    pub account: Address,
}
// 상환 이자에서 공제해 실제 전송한 프로토콜 수수료.
#[contractevent]
pub struct FeePaid {
    pub recipient: Address,
    pub amount: i128,
}
// 수령자 전송 실패로 LendingVault에 보류한 프로토콜 수수료. collect_fees로 나중에 전송한다.
#[contractevent]
pub struct FeeDeferred {
    pub recipient: Address,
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
// 전액 정산 금액과 지급 수단별 기여액을 구분함
#[contractevent]
pub struct Liquidated {
    pub holder: Address,
    pub liquidator: Address,
    pub recipient: Address,
    pub paid: i128,
    pub trigger: Trigger,
    pub lower_cash: i128,
    pub burned: i128,
    pub share_payment: i128,
    pub cash: i128,
    pub fee: i128,
    pub seized: i128,
    pub discount: u32,
    pub loss: i128,
}
// 시장 설정을 읽으며 인스턴스 TTL을 연장한다.
fn cfg(e: &Env) -> MarketConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
// Ethereum isMatured와 같은 경계: 정확한 만기부터 신규 차입을 닫고 상환을 연다.
fn is_matured(e: &Env, c: &MarketConfig) -> bool {
    e.ledger().timestamp() >= c.params.maturity
}
// 모든 단계는 Factory가 고정한 최하단 NAV 정책을 사용한다. 조회 실패도 진입 불가로 처리한다.
fn nav_above_floor(e: &Env, c: &MarketConfig) -> bool {
    let policy = LendingClient::new(e, &c.lending_vault).nav_policy();
    matches!(NavClient::new(e, &policy.adapter).try_get_price(), Ok(Ok(price)) if price > 0 && price >= policy.floor)
}
// 보유자별 포지션을 읽고 존재하는 항목의 TTL을 연장한다.
fn read(e: &Env, who: &Address) -> Option<Position> {
    let k = Key::Position(who.clone());
    if e.storage().persistent().has(&k) {
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    }
    bump(e);
    e.storage().persistent().get(&k)
}
// 보유자별 포지션을 저장하고 TTL을 연장한다.
fn save(e: &Env, who: &Address, p: &Position) {
    let k = Key::Position(who.clone());
    e.storage().persistent().set(&k, p);
    e.storage()
        .persistent()
        .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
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
    let k = touch_draw_keys(e, holder);
    e.storage().persistent().get(&k).unwrap_or_else(|| {
        U256::from_u128(e, p.principal as u128).mul(&U256::from_u128(e, p.opened as u128))
    })
}
// 차입 시각과 원금 가중합은 포지션과 함께 유지하되 없는 항목을 새로 만들지 않음
fn touch_draw_keys(e: &Env, holder: &Address) -> Key {
    let last = Key::LastDraw(holder.clone());
    if e.storage().persistent().has(&last) {
        e.storage()
            .persistent()
            .extend_ttl(&last, TTL_THRESHOLD, TTL_EXTEND);
    }
    let k = Key::PrincipalTimesStart(holder.clone());
    if e.storage().persistent().has(&k) {
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
    }
    k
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
#[contract]
pub struct RepoMarket;
#[contractimpl]
impl RepoMarket {
    // 팩토리가 전달한 시장 조건과 연결 주소를 저장한다. 이후 변경 API는 없다.
    pub fn __constructor(e: Env, config: MarketConfig) {
        require(
            &e,
            matches!(config.params.year_basis_days, 360 | 365)
                && config.min_debt > 0
                && config.params.valid_ltv()
                && config.params.valid_liquidation_terms(),
            Error::InvalidConfig,
        );
        require(
            &e,
            config.protocol_policy.fee_bps <= 10000
                && (config.protocol_policy.fee_bps == 0
                    || config.protocol_policy.fee_recipient.is_some()),
            Error::InvalidConfig,
        );
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    // 배포 시 고정한 설정을 조회한다.
    pub fn config(e: Env) -> MarketConfig {
        cfg(&e)
    }
    // 별도 선언이나 상태 변경 없이 현재 원장 시각과 만기를 비교한다.
    #[allow(non_snake_case)] // Ethereum 공개 인터페이스 이름을 유지한다.
    pub fn isMatured(e: Env) -> bool {
        is_matured(&e, &cfg(&e))
    }
    // 신규 예치·차입의 NAV 조건이다. 건전성·상환·담보 보충에서는 호출하지 않는다.
    #[allow(non_snake_case)] // Ethereum 공개 인터페이스 이름을 유지한다.
    pub fn navAboveFloor(e: Env) -> bool {
        nav_above_floor(&e, &cfg(&e))
    }
    // 지정 차입자 또는 처음 성공한 차입자를 조회한다. 상환 후에도 고정은 유지한다.
    pub fn borrower(e: Env) -> Option<Address> {
        let c = cfg(&e);
        c.params
            .designated_borrower
            .or_else(|| e.storage().instance().get(&Key::FirstBorrower))
    }
    // 보유자의 원금·만기 채무·개시 시각을 조회한다.
    pub fn position(e: Env, holder: Address) -> Option<Position> {
        read(&e, &holder)
    }
    // Ethereum debtOf와 동일: 현재까지 발생한 원금+이자. 만기 이후에는 증가하지 않는다.
    #[allow(non_snake_case)] // Ethereum 공개 인터페이스 이름을 유지한다.
    pub fn debtOf(e: Env, account: Address) -> i128 {
        let p = match read(&e, &account) {
            Some(p) if p.principal > 0 => p,
            _ => return 0,
        };
        let c = cfg(&e);
        draw_debt(
            &e,
            &c,
            p.principal,
            &weighted_start(&e, &account, &p),
            e.ledger().timestamp(),
        )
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
        r.can_borrow(&holder, &c.params.collateral);
        require(&e, !is_matured(&e, &c), Error::Maturity);
        // 예치 이후 NAV가 악화되어도 첫 차입과 추가 차입을 모두 막는다.
        require(&e, nav_above_floor(&e, &c), Error::NavUnavailable);
        let previous = read(&e, &holder).filter(|p| p.due > 0);
        let v = vault(&e, &c, &holder);
        // 기존 담보만으로 차입하면 전송 검사가 없으므로 지급마다 볼트의 SAC 승인을 확인함
        if c.params.collateral_market.is_none() {
            require_vault_authorized(&e, &c.registry, &v, &c.params.collateral);
        }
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
        };
        let key = Key::PrincipalTimesStart(holder.clone());
        e.storage().persistent().set(&key, &ps);
        e.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        let key = Key::LastDraw(holder.clone());
        e.storage().persistent().set(&key, &now);
        e.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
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
    // 만기 채무가 담보 인정액보다 엄격히 작은지 검사한다. 동일한 값은 거부한다.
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
        if amount <= 0 {
            return false;
        }
        let value = valuation::valuation(&e, &c, amount);
        value.compare(&e, p.due, c.params.borrow_ltv).is_lt()
    }
    // Router 최종 검사: 채무가 없으면 가격 조회 없이 통과한다.
    pub fn check_account_status(e: Env, holder: Address) -> bool {
        match read(&e, &holder) {
            None => true,
            Some(p) if p.due == 0 => true,
            Some(_) => Self::check_position(e, holder),
        }
    }
    // 잔고를 동기화하고 부족 여부만 알린다. 부도 상태 변경이나 자산 이동은 하지 않는다.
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
    // TODO: 대여자 합의에 의한 조기 상환(repay_accrued / repay_accrued_at)은 이후 별도 설계한다.
    // Ethereum은 _msgSender()로 납부자를 얻지만 Stellar는 payer 인자와 승인으로 확인한다.
    // 누구나 account의 채무 전액을 대신 납부할 수 있다. account의 승인은 요구하지 않는다.
    // 이자 수수료는 내림 계산해 즉시 전송한다. 수령자 전송이 실패하면 LV에 보류하고 상환은 완료한다.
    pub fn repay(e: Env, account: Address, payer: Address) -> i128 {
        payer.require_auth();
        require(
            &e,
            !e.storage()
                .instance()
                .get::<_, bool>(&Key::Seizing)
                .unwrap_or(false),
            Error::SeizureInProgress,
        );
        let c = cfg(&e);
        require(&e, is_matured(&e, &c), Error::NotMatured);
        let p =
            read(&e, &account).unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::NoDebt));
        require(&e, p.due > 0, Error::NoDebt);
        let paid = Self::debtOf(e.clone(), account.clone());
        let fee = mul_div(
            &e,
            paid - p.principal,
            c.protocol_policy.fee_bps as i128,
            10000,
            false,
        );
        let lv = LendingClient::new(&e, &c.lending_vault);
        lv.settle(&account, &payer, &paid, &0);
        Self::close(e, c, account, payer, paid, fee, None);
        paid
    }
    // 청산자의 한도는 서명에 포함되며 실행 시점의 조건과 가격을 다시 계산함
    pub fn settle_direct(e: Env, request: LiquidationRequest) -> LiquidationQuote {
        let c = cfg(&e);
        c.router.require_auth();
        request.liquidator.require_auth();
        let q = liquidation::quote(&e, &c, &request);
        let cv = CollateralClient::new(&e, &vault(&e, &c, &request.holder));
        let market = e.current_contract_address();
        let before = soroban_sdk::token::Client::new(&e, &c.params.asset).balance(&c.lending_vault);
        if q.lower_cash > 0 {
            cv.collect_lower(&market, &c.lending_vault, &q.lower_cash, &q.lower_shares);
        }
        LendingClient::new(&e, &c.lending_vault).settle_direct(&request, &q, &before);
        if q.seized > 0 {
            cv.seize(&market, &request.recipient, &q.seized);
        }
        let event = Liquidated {
            holder: request.holder.clone(),
            liquidator: request.liquidator.clone(),
            recipient: request.recipient,
            paid: q.due,
            trigger: q.trigger.clone(),
            lower_cash: q.lower_cash,
            burned: q.shares_burned,
            share_payment: q.share_payment,
            cash: q.cash,
            fee: q.fee,
            seized: q.seized,
            discount: c.params.liquidation_discount_bps,
            loss: 0,
        };
        Self::close(
            e,
            c,
            request.holder,
            request.liquidator,
            q.due,
            q.fee,
            Some(event),
        );
        q
    }
    fn close(
        e: Env,
        c: MarketConfig,
        account: Address,
        payer: Address,
        paid: i128,
        fee: i128,
        liquidation: Option<Liquidated>,
    ) {
        let lv = LendingClient::new(&e, &c.lending_vault);
        let fee_sent = fee > 0 && {
            let recipient = c
                .protocol_policy
                .fee_recipient
                .clone()
                .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
            lv.pay_fee(&recipient, &fee)
        };
        e.storage()
            .persistent()
            .remove(&Key::Position(account.clone()));
        e.storage()
            .persistent()
            .remove(&Key::PrincipalTimesStart(account.clone()));
        e.storage()
            .persistent()
            .remove(&Key::LastDraw(account.clone()));
        CollateralClient::new(&e, &vault(&e, &c, &account)).unlock(&e.current_contract_address());
        if let Some(event) = liquidation {
            event.publish(&e);
        } else {
            Repaid {
                holder: account.clone(),
                payer,
                amount: paid,
            }
            .publish(&e);
        }
        // 수납·포지션 삭제·잠금 해제가 모두 성공한 뒤 상환 이벤트 다음에 발행한다.
        PositionClosed { account }.publish(&e);
        if fee > 0 {
            let recipient = c.protocol_policy.fee_recipient.unwrap();
            if fee_sent {
                FeePaid {
                    recipient,
                    amount: fee,
                }
                .publish(&e);
            } else {
                FeeDeferred {
                    recipient,
                    amount: fee,
                }
                .publish(&e);
            }
        }
    }
    // 보류된 프로토콜 수수료를 고정 수령자에게 전송한다. 수령처가 고정이므로 누구나 호출할 수 있다.
    pub fn collect_fees(e: Env) -> i128 {
        let c = cfg(&e);
        let recipient = c
            .protocol_policy
            .fee_recipient
            .unwrap_or_else(|| soroban_sdk::panic_with_error!(&e, Error::InvalidConfig));
        let amount = LendingClient::new(&e, &c.lending_vault).claim_deferred_fee(&recipient);
        if amount > 0 {
            FeePaid { recipient, amount }.publish(&e);
        }
        amount
    }
    // 지분 직접 보유 또는 본인의 지분 볼트 보유를 통해 현재 청구권자인지 확인한다.
    pub fn is_claimant(e: Env, who: Address) -> bool {
        claim(&e, &cfg(&e), &who)
    }
    // 대여자가 미상환 채무를 만기 청산할 수 있는 시각: 만기 + 유예 기간. 상환은 만기에 열림
    pub fn liquidation_opens_at(e: Env) -> u64 {
        cfg(&e).params.liquidation_opens_at().unwrap()
    }
    // 누구나 미상환 채무를 만기 청산할 수 있는 시각: 유예 종료 + 대여자 우선 기간
    pub fn public_liquidation_opens_at(e: Env) -> u64 {
        cfg(&e).params.public_liquidation_opens_at().unwrap()
    }
    // 청산 사유와 납부 한도를 자산 이동 없이 조회함
    pub fn preview_liquidation(e: Env, request: LiquidationRequest) -> LiquidationQuote {
        liquidation::quote(&e, &cfg(&e), &request)
    }

    pub fn liquidation_threshold(e: Env, holder: Address) -> u32 {
        let _ = holder;
        cfg(&e).params.liquidation_ltv
    }

    // 차입 검사와 같은 P2·현금 단위를 사용함. 판정만 수행하고 청산이나 채무 변경은 하지 않음
    pub fn liquidation_status(e: Env, holder: Address) -> LiquidationStatus {
        Self::position_health(e, holder).status
    }
    pub fn position_health(e: Env, holder: Address) -> PositionHealth {
        let c = cfg(&e);
        let due = read(&e, &holder).map_or(0, |p| p.due);
        let limit = c.params.liquidation_ltv;
        let borrow = c.params.borrow_ltv;
        let amount = if due == 0 {
            0
        } else {
            CollateralClient::new(&e, &vault(&e, &c, &holder))
                .allocation(&e.current_contract_address())
        };
        let value = valuation::valuation(&e, &c, amount);
        let (value_num, value_den) = value.ratio(&e);
        PositionHealth {
            value_num,
            value_den,
            borrow_ltv: borrow,
            below_borrow_limit: due == 0 || value.compare(&e, due, borrow).is_lt(),
            borrow_health_bps: value.health(&e, due, borrow),
            liquidation_health_bps: value.health(&e, due, limit),
            status: LiquidationStatus {
                due,
                collateral_value: value.floor(&e),
                ltv_bps: (!value.is_zero(&e)).then(|| value.displayed(&e, due)),
                lltv_bps: limit,
                liquidatable: due > 0 && value.compare(&e, due, limit).is_gt(),
            },
        }
    }
    // 기존 공개 청산 및 임의 상각 경로는 계속 차단함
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
        if read(&e, &holder).is_some() {
            touch_draw_keys(&e, &holder);
        }
    }
}

#[cfg(test)]
mod test;
