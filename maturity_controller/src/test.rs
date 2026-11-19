//! [유형: Controller 단위·Mock] 실제 부도 선언 정책을 호출 기록용 의존 계약으로 검증한다.
//! 현금·담보의 실제 정산은 전체 WASM 통합 테스트에서 별도로 확인한다.
//! 실행: cargo test --manifest-path maturity_controller/Cargo.toml --locked --offline
use super::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Ledger},
};

#[contract]
// Factory·Registry·Market 의존 인터페이스의 대역이다. 포지션·위임·치유 결과와 검사 횟수를 제어한다.
struct Services;
#[contractimpl]
impl Services {
    pub fn setup(e: Env, config: MarketConfig, claimant: Address) {
        e.storage().instance().set(&"config", &config);
        e.storage().instance().set(&"claimant", &claimant);
        e.storage().instance().set(
            &"position",
            &Position {
                principal: 50,
                due: 51,
                opened: 100,

                default_at: None,
            },
        );
    }
    pub fn state(e: Env, position: Position, delegated: bool, clear_cure: bool) {
        e.storage().instance().set(&"position", &position);
        e.storage().instance().set(&"delegated", &delegated);
        e.storage().instance().set(&"clear", &clear_cure);
    }
    pub fn market_info(e: Env, _market: Address) -> Option<MarketRecord> {
        let c = Self::config(e);
        Some(MarketRecord {
            lending_vault: c.lending_vault,
            collateral: c.params.collateral,
            cash: c.params.asset,
            depth: 1,
            maturity: c.params.maturity,
        })
    }
    pub fn config(e: Env) -> MarketConfig {
        e.storage().instance().get(&"config").unwrap()
    }
    pub fn position(e: Env, _holder: Address) -> Option<Position> {
        e.storage().instance().get(&"position")
    }
    pub fn check_margin(e: Env, holder: Address) {
        let count: u32 = e.storage().instance().get(&"checks").unwrap_or(0);
        e.storage().instance().set(&"checks", &(count + 1));
        if e.storage()
            .instance()
            .get::<_, bool>(&"clear")
            .unwrap_or(false)
        {
            let mut p = Self::position(e.clone(), holder).unwrap();
            e.storage().instance().set(&"position", &p);
        }
    }
    pub fn is_claimant(e: Env, who: Address) -> bool {
        who == e
            .storage()
            .instance()
            .get::<_, Address>(&"claimant")
            .unwrap()
    }
    pub fn is_delegate(e: Env, participant: Address, _agent: Address) -> bool {
        Self::is_claimant(e.clone(), participant)
            && e.storage().instance().get(&"delegated").unwrap_or(false)
    }
    pub fn mark_default(e: Env, holder: Address, _by: Address) {
        Self::config(e.clone()).controller.require_auth();
        let mut p = Self::position(e.clone(), holder).unwrap();
        p.default_at = Some(e.ledger().timestamp());
        e.storage().instance().set(&"position", &p);
    }
    pub fn checks(e: Env) -> u32 {
        e.storage().instance().get(&"checks").unwrap_or(0)
    }
}
// 실제 Controller에 만기 200·통지 10인 모의 마켓을 연결한다. holder/claimant/agent는 서로 다른 역할이다.
struct F {
    e: Env,
    services: Address,
    controller: Address,
    holder: Address,
    claimant: Address,
    agent: Address,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths();
        e.ledger().set_timestamp(100);
        let services = e.register(Services, ());
        let controller = e.register(MaturityController, (services.clone(), services.clone()));
        let holder = Address::generate(&e);
        let claimant = Address::generate(&e);
        let agent = Address::generate(&e);
        ServicesClient::new(&e, &services).setup(
            &MarketConfig {
                protocol_policy: ProtocolPolicy {
                    max_apr: 10000,
                    max_term: 365 * 86400,
                    fee_bps: 0,
                    fee_recipient: None,
                    max_rehypothecation_depth: 3,
                    revision: 0,
                },
                min_debt: 1,
                params: MarketTerms {
                    collateral_market: None,
                    designated_borrower: None,
                    lender: claimant.clone(),
                    collateral: services.clone(),
                    asset: services.clone(),
                    adapter: services.clone(),
                    maturity: 200,
                    apr: 100,
                    grace_period: 0,
                    year_basis_days: 360,
                    borrow_ltv: 9000,
                    min_first_draw_bps: 1,
                },
                lending_vault: services.clone(),
                router: services.clone(),
                vault_factory: services.clone(),
                market_factory: services.clone(),
                registry: services.clone(),
                controller: controller.clone(),
                depth: 1,
            },
            &claimant,
        );
        Self {
            e,
            services,
            controller,
            holder,
            claimant,
            agent,
        }
    }
    fn client(&self) -> MaturityControllerClient<'_> {
        MaturityControllerClient::new(&self.e, &self.controller)
    }
    fn mock(&self) -> ServicesClient<'_> {
        ServicesClient::new(&self.e, &self.services)
    }
}

// [유형: 만기 경계]
// 검증 대상: 만기 직전에는 거부하고 정확한 만기에는 청구권자의 선언을 허용한다.
// 사전 조건: 만기 200, grace_period 0인 미상환 포지션을 준비한다.
// 실행: 원장 시각 199와 200에서 청구권자가 부도를 선언한다.
// 기대 결과: 만기 전에는 거부되고 정확한 만기부터 성공하며 만기 경로는 check_margin을 추가 호출하지 않는다.
#[test]
fn exact_maturity_boundary_and_no_margin_check_after_maturity() {
    let f = F::new();
    f.e.ledger().set_timestamp(199);
    assert_eq!(
        f.client()
            .try_declare_default(&f.services, &f.holder, &f.claimant, &f.claimant),
        Err(Ok(Error::NotDefaultable.into()))
    );
    f.e.ledger().set_timestamp(200);
    f.client()
        .declare_default(&f.services, &f.holder, &f.claimant, &f.claimant);
    assert_eq!(f.mock().position(&f.holder).unwrap().default_at, Some(200));
    assert_eq!(f.mock().checks(), 0);
}

// [유형: 유예 기간]
// 검증 대상: 일반 선언자는 유예 종료 직전 거부되고 종료 시점부터 허용된다.
// 사전 조건: 만기 200인 포지션에 일반 선언자를 준비한다.
// 실행: 유예 종료 직전 209와 종료 시점 210에서 부도를 선언한다.
// 기대 결과: 유예 중에는 NotDefaultable이고 종료 시점부터 현재 청구권자가 아닌 주소도 선언할 수 있다.
#[test]
fn public_default_opens_at_exact_grace_end() {
    let f = F::new();
    let mut config = f.mock().config();
    config.params.grace_period = 10;
    f.mock().setup(&config, &f.claimant);
    f.e.ledger().set_timestamp(209);
    assert_eq!(
        f.client()
            .try_declare_default(&f.services, &f.holder, &f.agent, &f.agent),
        Err(Ok(Error::NotDefaultable.into()))
    );
    f.e.ledger().set_timestamp(210);
    f.client()
        .declare_default(&f.services, &f.holder, &f.agent, &f.agent);
    assert_eq!(f.mock().position(&f.holder).unwrap().default_at, Some(210));
}

// [유형: 상태·권한 거부]
// 검증 대상: 상환 완료·기부도 포지션과 선언자 서명 누락을 거부한다.
// 사전 조건: 상환 완료·이미 부도난 상태 및 정상 상태를 각각 준비한다.
// 실행: 중복 부도 선언과 선언자 승인 없는 요청을 보낸다.
// 기대 결과: 상태상 부도 불가인 요청과 무권한 요청을 모두 거부한다.
#[test]
fn closed_defaulted_and_unsigned_positions_are_rejected() {
    let f = F::new();
    f.e.ledger().set_timestamp(200);
    let initial = f.mock().position(&f.holder).unwrap();
    for already_defaulted in [false, true] {
        let mut p = initial.clone();
        if already_defaulted {
            p.default_at = Some(190);
        } else {
            p.due = 0;
        }
        f.mock().state(&p, &false, &false);
        assert_eq!(
            f.client()
                .try_declare_default(&f.services, &f.holder, &f.claimant, &f.claimant),
            Err(Ok(Error::NotDefaultable.into()))
        );
    }
    f.mock().state(&initial, &false, &false);
    f.e.mock_auths(&[]);
    assert!(f
        .client()
        .try_declare_default(&f.services, &f.holder, &f.claimant, &f.claimant)
        .is_err());
}
