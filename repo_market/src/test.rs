//! [유형: Market 단위·Mock] 실제 포지션·이자·상환·증거금 상태 전이를 격리해 검증한다.
//! Mock 볼트는 요청 금액을 기록할 뿐 토큰을 전송하지 않는다. 실제 회계는 전체 WASM 테스트가 담당한다.
//! 실행: cargo test --manifest-path repo_market/Cargo.toml --locked --offline
use super::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Ledger},
};

#[contract]
// 할당·자격·가격·지급·정산을 제어하는 대역이다. 지급액을 기록하지만 실제 현금을 보내지는 않는다.
struct Dependencies;
#[contractimpl]
impl Dependencies {
    pub fn setup(e: Env, lender: Address) {
        e.storage().instance().set(&"allocation", &10000i128);
        e.storage().instance().set(&"lender", &lender);
    }
    pub fn openings_paused(_e: Env) -> bool {
        false
    }
    pub fn is_eligible(_e: Env, _who: Address, _asset: Address) -> bool {
        true
    }
    pub fn vault_of(e: Env, _owner: Address, _asset: Address) -> Option<Address> {
        Some(e.current_contract_address())
    }
    pub fn allocation(e: Env, _market: Address) -> i128 {
        e.storage().instance().get(&"allocation").unwrap()
    }
    pub fn set_allocation(e: Env, amount: i128) {
        e.storage().instance().set(&"allocation", &amount);
    }
    pub fn sync_balance(_e: Env) -> (i128, i128) {
        (0, 0)
    }
    pub fn quote(_e: Env, _asset: Address, _cash: Address, amount: i128) -> i128 {
        amount
    }
    pub fn pay_out(e: Env, _holder: Address, principal: i128, due: i128) {
        e.storage().instance().set(&"principal", &principal);
        e.storage().instance().set(&"remaining", &due);
    }
    pub fn settle(e: Env, _holder: Address, _payer: Address, paid: i128, remaining: i128) {
        e.storage().instance().set(&"paid", &paid);
        e.storage().instance().set(&"remaining", &remaining);
    }
    pub fn release(e: Env, _market: Address) {
        e.storage().instance().set(&"allocation", &0i128);
    }
    pub fn balance(e: Env, account: Address) -> i128 {
        if account == e.storage().instance().get::<_, Address>(&"lender").unwrap() {
            100
        } else {
            0
        }
    }
    pub fn accounting(e: Env) -> (i128, i128, i128) {
        (
            e.storage().instance().get(&"principal").unwrap_or(0),
            e.storage().instance().get(&"paid").unwrap_or(0),
            e.storage().instance().get(&"remaining").unwrap_or(0),
        )
    }
}
const DAY: u64 = 86400;
// 실제 RepoMarket의 포지션 상태 전이를 검증하는 환경이다. 금융 자산의 실제 이동은 통합 테스트에서 확인한다.
struct F {
    e: Env,
    market: Address,
    dependencies: Address,
    holder: Address,
    maturity: u64,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths();
        e.ledger().set_timestamp(1000);
        let dependencies = e.register(Dependencies, ());
        let holder = Address::generate(&e);
        let lender = Address::generate(&e);
        DependenciesClient::new(&e, &dependencies).setup(&lender);
        let maturity = 1000 + 30 * DAY;
        let market = e.register(
            RepoMarket,
            (MarketConfig {
                protocol_policy: ProtocolPolicy {
                    fee_bps: 0,
                    fee_recipient: None,
                    max_rehypothecation_depth: 3,
                    revision: 0,
                },
                min_debt: 1,
                params: MarketParams {
                    lender,
                    collateral: dependencies.clone(),
                    cash: dependencies.clone(),
                    adapter: dependencies.clone(),
                    maturity,
                    rate_bps: 1200,
                    year_basis_days: 360,
                    borrow_ltv: 9200,
                    liquidation_ltv: 9500,
                    max_discount: 200,
                    notice: DAY,
                    ladder: DAY,
                    cure: DAY,
                    priority: DAY,
                    min_principal: 10,
                },
                lending_vault: dependencies.clone(),
                router: dependencies.clone(),
                vault_factory: dependencies.clone(),
                market_factory: dependencies.clone(),
                registry: dependencies.clone(),
                controller: dependencies.clone(),
                depth: 1,
            },),
        );
        Self {
            e,
            market,
            dependencies,
            holder,
            maturity,
        }
    }
    fn client(&self) -> RepoMarketClient<'_> {
        RepoMarketClient::new(&self.e, &self.market)
    }
    fn mock(&self) -> DependenciesClient<'_> {
        DependenciesClient::new(&self.e, &self.dependencies)
    }
    fn open(&self) {
        self.client().open_position(&self.holder, &10000, &9000);
    }
}

// [유형: P1/P2 상태]
// 검증 대상: ACT/360의 P2를 개시 때 고정하고 볼트에 같은 원금·채권을 전달한다.
// 사전 조건: 원금 9,000, 30일, 연 12%, ACT/360 조건과 담보 10,000을 준비한다.
// 실행: 포지션을 열고 지급 Mock 기록을 확인한 뒤 같은 보유자로 재개시한다.
// 기대 결과: P2=9,090과 개시 시각을 기록하고 정확한 원금·채권을 전달하며 중복 포지션은 거부한다.
#[test]
fn opening_records_fixed_repurchase_price_and_payout_arguments() {
    let f = F::new();
    f.open();
    let p = f.client().position(&f.holder).unwrap();
    assert_eq!(p.principal, 9000);
    assert_eq!(p.due, 9090);
    assert_eq!(p.opened, 1000);
    assert_eq!(f.mock().accounting(), (9000, 0, 9090));
    assert!(f.client().check_position(&f.holder));
    assert_eq!(
        f.client().try_open_position(&f.holder, &10000, &9000),
        Err(Ok(Error::PositionExists.into()))
    );
}

// [유형: 만기 후 상환]
// 검증 대상: 만기 후 시간이 지나도 P2를 더 늘리지 않고 전액 상환 후 할당을 해제한다.
// 사전 조건: 정상 개시 후 원장 시각을 만기 100일 뒤로 옮긴다.
// 실행: 발생 금액 조회, 전액 상환, 중복 상환을 순서대로 실행한다.
// 기대 결과: 상환액은 P2=9,090으로 유지되고 채권·할당을 정산한 뒤 재상환은 거부한다.
#[test]
fn repayment_after_maturity_uses_fixed_due_and_rejects_double_payment() {
    let f = F::new();
    f.open();
    f.e.ledger().set_timestamp(f.maturity + 100 * DAY);
    assert_eq!(f.client().accrued(&f.holder), 9090);
    f.client().repay(&f.holder, &f.holder);
    assert_eq!(f.client().amount_due(&f.holder), 0);
    assert_eq!(f.mock().allocation(&f.market), 0);
    assert_eq!(f.mock().accounting(), (9000, 9090, 0));
    assert_eq!(
        f.client().try_repay(&f.holder, &f.holder),
        Err(Ok(Error::NoPosition.into()))
    );
}

// [유형: 증거금 치유]
// 검증 대상: 부족하면 기한을 한 번 시작하고 반복 검사로 미루지 않으며 복구 시 해제한다.
// 사전 조건: 정상 포지션의 할당을 9,000으로 줄여 담보 부족을 만든다.
// 실행: 증거금을 검사하고 시간을 진행해 재검사한 뒤 담보를 10,000으로 복원한다.
// 기대 결과: 최초 치유 기한을 반복 검사로 미루지 않으며 담보 복구 시 치유 표시를 해제한다.
#[test]
fn margin_deficit_starts_once_and_clears_after_collateral_recovery() {
    let f = F::new();
    f.open();
    f.mock().set_allocation(&9000);
    f.client().check_margin(&f.holder);
    let until = f.client().position(&f.holder).unwrap().cure_until.unwrap();
    assert_eq!(until, 1000 + DAY);
    f.e.ledger().set_timestamp(2000);
    f.client().check_margin(&f.holder);
    assert_eq!(
        f.client().position(&f.holder).unwrap().cure_until,
        Some(until)
    );
    f.mock().set_allocation(&10000);
    f.client().check_margin(&f.holder);
    assert_eq!(f.client().position(&f.holder).unwrap().cure_until, None);
}

// [유형: 부도·사다리]
// 검증 대상: 정상 만기 부도 후 임계값은 시작·중간·끝에서 차입 LTV → 0으로 감소한다.
// 사전 조건: 만기 미상환 포지션에 부도를 기록한다.
// 실행: 부도 직후, 사다리 절반, 사다리 종료에서 청산 임계값을 조회한다.
// 기대 결과: 차입 LTV 9,200에서 4,600을 거쳐 0으로 내려간다.
#[test]
fn liquidation_ladder_has_exact_start_middle_and_end_values() {
    let f = F::new();
    f.open();
    f.e.ledger().set_timestamp(f.maturity);
    f.client().mark_default(&f.holder, &f.holder);
    assert_eq!(f.client().liquidation_threshold(&f.holder), 9200);
    f.e.ledger().set_timestamp(f.maturity + DAY / 2);
    assert_eq!(f.client().liquidation_threshold(&f.holder), 4600);
    f.e.ledger().set_timestamp(f.maturity + DAY);
    assert_eq!(f.client().liquidation_threshold(&f.holder), 0);
}

// [유형: 권한 거부]
// 검증 대상: 무서명 개시·상환·직접 부도 기록은 포지션과 모의 정산 금액을 변경하지 않는다.
// 사전 조건: 승인을 비운 초기 상태와 정상 개시 후의 상태를 준비한다.
// 실행: 무승인 개시·상환·직접 부도 기록을 시도한다.
// 기대 결과: 요청을 거부하고 포지션과 지급·정산 Mock 기록이 바뀌지 않는다.
#[test]
fn missing_authorization_rejects_open_repay_and_default_updates() {
    let f = F::new();
    f.e.mock_auths(&[]);
    assert!(f
        .client()
        .try_open_position(&f.holder, &10000, &9000)
        .is_err());
    assert!(f.client().position(&f.holder).is_none());
    f.e.mock_all_auths();
    f.open();
    f.e.mock_auths(&[]);
    let before = f.client().position(&f.holder);
    assert!(f.client().try_repay(&f.holder, &f.holder).is_err());
    assert!(f.client().try_mark_default(&f.holder, &f.holder).is_err());
    assert_eq!(f.client().position(&f.holder), before);
    assert_eq!(f.mock().accounting(), (9000, 0, 9090));
}

// [유형: TTL]
// 검증 대상: keep_alive는 서명 없이 지정 보유자의 포지션과 인스턴스 TTL을 연장한다.
// 사전 조건: 서로 다른 두 보유자 포지션을 만들고 원장을 420,000개 진행한다.
// 실행: 승인 없이 한 보유자의 keep_alive만 호출한다.
// 기대 결과: 요청한 포지션과 인스턴스는 500,000원장이 되며 다른 포지션의 남은 TTL은 그대로다.
#[test]
fn keep_alive_extends_only_the_requested_position_and_instance() {
    use soroban_sdk::testutils::storage::{Instance, Persistent};
    let f = F::new();
    f.open();
    let other = Address::generate(&f.e);
    f.client().open_position(&other, &10000, &1000);
    f.e.ledger()
        .set_sequence_number(f.e.ledger().sequence() + 420000);
    let other_before = f.e.as_contract(&f.market, || {
        f.e.storage()
            .persistent()
            .get_ttl(&Key::Position(other.clone()))
    });
    f.e.mock_auths(&[]);
    f.client().keep_alive(&f.holder);
    f.e.as_contract(&f.market, || {
        assert_eq!(
            f.e.storage()
                .persistent()
                .get_ttl(&Key::Position(f.holder.clone())),
            500000
        );
        assert_eq!(f.e.storage().instance().get_ttl(), 500000);
        assert_eq!(
            f.e.storage().persistent().get_ttl(&Key::Position(other)),
            other_before
        );
    });
}
