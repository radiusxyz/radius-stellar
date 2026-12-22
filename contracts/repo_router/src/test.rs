//! [유형: Mock 조합 테스트] 실제 RepoRouter에 호출 기록용 의존 계약을 연결한다.
//! 문서의 자격 → 만기 → 예치 → 잠금 → 개시 → 최종 검사 순서와 실패 전파를 검증한다.
//! 토큰 전송·담보 회계는 이 Mock의 검증 범위가 아니며 integration_tests의 WASM 테스트에서 확인한다.
//! 실행: cargo test --manifest-path repo_router/Cargo.toml --locked --offline

use super::*;
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error,
    testutils::{Address as _, Ledger},
    Symbol,
};

#[contracttype]
#[derive(Clone)]
enum MockKey {
    Config,
    Trace,
    FailAt,
    Paused,
    Eligible,
    Deposited,
    Locked,
    Principal,
    HasPosition,
    MissingVault,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
enum MockError {
    InjectedFailure = 1,
}

// Mock 내에서 기록한 호출 목록도 원장 상태이므로 호출 실패 시 함께 롤백된다.
fn record(e: &Env, name: &str) {
    let mut trace: Vec<Symbol> = e.storage().instance().get(&MockKey::Trace).unwrap();
    trace.push_back(Symbol::new(e, name));
    e.storage().instance().set(&MockKey::Trace, &trace);
}
fn fail_if(e: &Env, at: u32) {
    if e.storage()
        .instance()
        .get::<_, u32>(&MockKey::FailAt)
        .unwrap()
        == at
    {
        panic_with_error!(e, MockError::InjectedFailure);
    }
}
fn cfg(e: &Env) -> MarketConfig {
    e.storage().instance().get(&MockKey::Config).unwrap()
}

// Factory·Registry·VaultFactory·Market·Collateral의 필요한 인터페이스만 구현한 대역이다.
// 여러 역할을 한 주소에 등록해도 Router의 실제 호출은 순서대로 각각 실행된다.
#[contract]
struct MockServices;
#[contractimpl]
impl MockServices {
    pub fn setup(e: Env, config: MarketConfig) {
        e.storage().instance().set(&MockKey::Config, &config);
        e.storage()
            .instance()
            .set(&MockKey::Trace, &Vec::<Symbol>::new(&e));
        e.storage().instance().set(&MockKey::FailAt, &0u32);
        e.storage().instance().set(&MockKey::Paused, &false);
        e.storage().instance().set(&MockKey::Eligible, &true);
        e.storage().instance().set(&MockKey::HasPosition, &true);
    }
    pub fn policy(e: Env, fail_at: u32, paused: bool, eligible: bool) {
        e.storage().instance().set(&MockKey::FailAt, &fail_at);
        e.storage().instance().set(&MockKey::Paused, &paused);
        e.storage().instance().set(&MockKey::Eligible, &eligible);
    }
    pub fn clear_position(e: Env) {
        e.storage().instance().set(&MockKey::HasPosition, &false);
    }
    pub fn trace(e: Env) -> Vec<Symbol> {
        e.storage().instance().get(&MockKey::Trace).unwrap()
    }
    pub fn balances(e: Env) -> (i128, i128, i128) {
        (
            e.storage().instance().get(&MockKey::Deposited).unwrap_or(0),
            e.storage().instance().get(&MockKey::Locked).unwrap_or(0),
            e.storage().instance().get(&MockKey::Principal).unwrap_or(0),
        )
    }
    pub fn market_info(e: Env, market: Address) -> Option<MarketRecord> {
        record(&e, "market_info");
        assert_eq!(market, e.current_contract_address());
        let c = cfg(&e);
        Some(MarketRecord {
            lending_vault: c.lending_vault,
            collateral: c.params.collateral,
            cash: c.params.asset,
            depth: 1,
            maturity: c.params.maturity,
        })
    }
    pub fn config(e: Env) -> MarketConfig {
        record(&e, "config");
        cfg(&e)
    }
    // 실제 Registry와 같은 진입 오류를 반환하는 검사 대역이다.
    pub fn can_borrow(e: Env, participant: Address, asset: Address) -> Result<(), Error> {
        if Self::openings_paused(e.clone()) {
            return Err(Error::Paused);
        }
        if !Self::is_eligible(e, participant, asset) {
            return Err(Error::Ineligible);
        }
        Ok(())
    }
    pub fn openings_paused(e: Env) -> bool {
        record(&e, "pause");
        e.storage().instance().get(&MockKey::Paused).unwrap()
    }
    pub fn is_eligible(e: Env, _who: Address, asset: Address) -> bool {
        record(&e, "eligible");
        assert_eq!(asset, cfg(&e).params.collateral);
        e.storage().instance().get(&MockKey::Eligible).unwrap()
    }
    pub fn is_vault_authorized(e: Env, vault: Address, collateral: Address) -> bool {
        record(&e, "vault_sac");
        vault == e.current_contract_address() && collateral == cfg(&e).params.collateral
    }
    pub fn vault_of(e: Env, _owner: Address, asset: Address) -> Option<Address> {
        record(&e, "vault_of");
        assert_eq!(asset, cfg(&e).params.collateral);
        if e.storage().instance().has(&MockKey::MissingVault) {
            return None;
        }
        Some(e.current_contract_address())
    }
    pub fn deposit(e: Env, amount: i128) {
        record(&e, "deposit");
        e.storage().instance().set(&MockKey::Deposited, &amount);
        fail_if(&e, 1);
    }
    pub fn lock(e: Env, market: Address, amount: i128) {
        record(&e, "lock");
        assert_eq!(market, e.current_contract_address());
        e.storage().instance().set(&MockKey::Locked, &amount);
        fail_if(&e, 2);
    }
    // Router는 추가 잠금량이 아니라 기존 배정을 포함한 총 담보를 조회한다.
    pub fn allocation(e: Env, market: Address) -> i128 {
        assert_eq!(market, e.current_contract_address());
        e.storage().instance().get(&MockKey::Locked).unwrap_or(0)
    }
    pub fn open_position(e: Env, _holder: Address, collateral: i128, principal: i128) {
        record(&e, "open");
        let locked: i128 = e.storage().instance().get(&MockKey::Locked).unwrap();
        assert_eq!(collateral, locked);
        e.storage().instance().set(&MockKey::Principal, &principal);
        fail_if(&e, 3);
    }
    pub fn allocations(e: Env) -> Vec<VaultAllocation> {
        Vec::new(&e)
    }
    pub fn sync_balance(_e: Env) -> (i128, i128) {
        (0, 0)
    }
    pub fn check_account_status(e: Env, _holder: Address) -> bool {
        record(&e, "check");
        // 최종 검사를 제거한 경우에도 발견할 수 있도록, 앞선 상태 변경 후 false를 반환한다.
        e.storage()
            .instance()
            .get::<_, u32>(&MockKey::FailAt)
            .unwrap()
            != 4
    }
    pub fn position(e: Env, _holder: Address) -> Option<Position> {
        record(&e, "position");
        if !e
            .storage()
            .instance()
            .get::<_, bool>(&MockKey::HasPosition)
            .unwrap()
        {
            return None;
        }
        Some(Position {
            principal: 50,
            due: 51,
            opened: 100,
        })
    }
    pub fn check_margin(e: Env, _holder: Address) {
        record(&e, "margin");
        fail_if(&e, 5);
    }
}

// 실제 RepoRouter와 역할 통합 Mock의 주소를 보관한다. 성공 시 호출 순서를 읽고 실패 시 기록 취소를 확인한다.
struct Fixture {
    e: Env,
    holder: Address,
    services: Address,
    router: Address,
}
impl Fixture {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        // 이 묶음은 호출 제어 검증이다. 실제 권한 경계는 별도 정확한 MockAuth/WASM 테스트로 검증한다.
        e.mock_all_auths();
        e.ledger().set_timestamp(100);
        let holder = Address::generate(&e);
        let services = e.register(MockServices, ());
        let router = e.register(
            RepoRouter,
            (services.clone(), services.clone(), services.clone()),
        );
        let params = MarketTerms {
            collateral_market: None,
            designated_borrower: None,
            lender: Address::generate(&e),
            collateral: Address::generate(&e),
            asset: Address::generate(&e),
            adapter: Address::generate(&e),
            maturity: 200,
            apr: 100,
            year_basis_days: 360,
            borrow_ltv: 9000,
            liquidation_ltv: 9500,
            min_first_draw_bps: 1,
            grace_period: 86_400,
            lender_priority_period: 86_400,
            liquidation_discount_bps: 200,
        };
        MockServicesClient::new(&e, &services).setup(&MarketConfig {
            protocol_policy: ProtocolPolicy {
                max_apr: 10000,
                max_term: 365 * 86400,
                fee_bps: 0,
                fee_recipient: None,
                max_rehypothecation_depth: 3,
                revision: 0,
                min_grace_period: 600,
                max_grace_period: 30 * 86_400,
                lender_priority_period: 86_400,
            },
            min_debt: 1,
            params,
            lending_vault: services.clone(),
            router: router.clone(),
            vault_factory: services.clone(),
            market_factory: services.clone(),
            registry: services.clone(),
            depth: 1,
        });
        Self {
            e,
            holder,
            services,
            router,
        }
    }
    fn mock(&self) -> MockServicesClient<'_> {
        MockServicesClient::new(&self.e, &self.services)
    }
    fn router(&self) -> RepoRouterClient<'_> {
        RepoRouterClient::new(&self.e, &self.router)
    }
    // 호출 종류뿐 아니라 순서·횟수까지 기대 목록과 정확히 비교한다.
    fn trace(&self, expected: &[&str]) {
        let mut actual = Vec::new(&self.e);
        for name in expected {
            actual.push_back(Symbol::new(&self.e, name));
        }
        assert_eq!(self.mock().trace(), actual);
    }
}

// [유형: Mock 호출 순서]
// 검증 대상: 예치가 있는 개시에서 필수 검사가 마지막에 정확히 한 번 호출되는지 확인한다.
// 사전 조건: 호출 기록용 의존 계약과 실제 Router를 연결한다.
// 실행: 예치 100·잠금 80·원금 50으로 개시한다.
// 기대 결과: 자격·만기 관련 조회 후 예치→잠금→개시→최종 검사가 각각 정해진 순서로 호출된다.
#[test]
fn mock_open_records_required_checks_and_call_order() {
    let f = Fixture::new();
    f.router()
        .open(&f.holder, &f.services, &100, &80, &50, &200);
    f.trace(&[
        "market_info",
        "config",
        "pause",
        "eligible",
        "vault_of",
        "deposit",
        "lock",
        "open",
        "check",
        "pause",
        "eligible",
        "vault_sac",
    ]);
    assert_eq!(f.mock().balances(), (100, 80, 50));
}

// [유형: Mock 조건 분기]
// 검증 대상: 사전 예치한 경우 deposit만 생략하고 잠금·개시·최종 검사는 유지한다.
// 사전 조건: 기존 자유 담보를 사용하는 개시를 Mock으로 구성한다.
// 실행: deposit_amount=0으로 개시한다.
// 기대 결과: 예치 호출만 생략하고 잠금·개시·최종 검사는 실행한다.
#[test]
fn mock_zero_deposit_skips_only_the_deposit_call() {
    let f = Fixture::new();
    f.router().open(&f.holder, &f.services, &0, &80, &50, &200);
    f.trace(&[
        "market_info",
        "config",
        "pause",
        "eligible",
        "vault_of",
        "lock",
        "open",
        "check",
        "pause",
        "eligible",
        "vault_sac",
    ]);
}

// [유형: Mock 실패 전파·롤백]
// 검증 대상: 예치·잠금·개시·최종 검사 각각의 실패가 기록과 모의 상태를 전부 취소한다.
// 사전 조건: 예치·잠금·개시·최종 검사 중 하나를 실패시키는 대역을 준비한다.
// 실행: 각 실패 지점마다 새 환경에서 개시를 시도한다.
// 기대 결과: 주입한 오류가 전파되고 최종 검사 false는 담보 부족 오류가 되며 모든 Mock 상태·호출 기록이 취소된다.
#[test]
fn mock_each_open_stage_failure_reverts_all_mock_state() {
    for stage in 1..=4 {
        let f = Fixture::new();
        f.mock().policy(&stage, &false, &true);
        let result = f
            .router()
            .try_open(&f.holder, &f.services, &100, &80, &50, &200);
        if stage == 4 {
            assert_eq!(result, Err(Ok(Error::Undercollateralized.into())));
        } else {
            // 다른 오류 때문에 실패한 것을 주입한 실패의 전파로 오인하지 않는다.
            assert_eq!(result, Err(Ok(MockError::InjectedFailure.into())));
        }
        assert_eq!(f.mock().balances(), (0, 0, 0));
        f.trace(&[]);
    }
}

// [유형: Mock 진입 제한]
// 검증 대상: 신규 개시 중지와 자격 철회를 다른 오류로 구분하고 개시 상태가 남지 않게 한다.
// 사전 조건: pause 또는 자격 거부를 반환하는 Registry 대역을 준비한다.
// 실행: 각 정책 상태에서 신규 개시를 시도한다.
// 기대 결과: Paused와 Ineligible을 구분해 거부하고 예치·잠금·원금 상태를 남기지 않는다.
#[test]
fn mock_pause_and_ineligibility_reject_opening() {
    let f = Fixture::new();
    f.mock().policy(&0, &true, &true);
    assert_eq!(
        f.router()
            .try_open(&f.holder, &f.services, &100, &80, &50, &200),
        Err(Ok(Error::Paused.into()))
    );
    f.mock().policy(&0, &false, &false);
    assert_eq!(
        f.router()
            .try_open(&f.holder, &f.services, &100, &80, &50, &200),
        Err(Ok(Error::Ineligible.into()))
    );
    assert_eq!(f.mock().balances(), (0, 0, 0));
}

// [유형: Mock 만기 경계]
// 검증 대상: 서명 만기 불일치와 정확한 만기 시점의 신규 개시를 모두 거부한다.
// 사전 조건: 만기 200인 Mock 마켓을 준비한다.
// 실행: 만기 201에 서명하거나 현재 시각이 200인 상태에서 개시한다.
// 기대 결과: 서명 만기 불일치와 만기 도달 모두 Maturity 오류로 거부한다.
#[test]
fn mock_maturity_guards_reject_mismatch_and_expired_market() {
    let f = Fixture::new();
    assert_eq!(
        f.router()
            .try_open(&f.holder, &f.services, &100, &80, &50, &201),
        Err(Ok(Error::Maturity.into()))
    );
    f.e.ledger().set_timestamp(200);
    assert_eq!(
        f.router()
            .try_open(&f.holder, &f.services, &100, &80, &50, &200),
        Err(Ok(Error::Maturity.into()))
    );
    assert_eq!(f.mock().balances(), (0, 0, 0));
}

// [유형: Mock 치유 경로]
// 검증 대상: pause·자격 철회 중 보충은 허용하고 신규 개시 검사 대신 가격 검사를 생략한다.
// 사전 조건: 활성 치유 대상 포지션에서 신규 개시는 중지하고 자격도 거부한다.
// 실행: 추가 예치가 있는 경우와 없는 경우로 담보를 보충한다.
// 기대 결과: 신규 진입 게이트를 호출하지 않고 필요한 예치·잠금만 실행한다.
#[test]
fn mock_top_up_skips_price_and_opening_eligibility_checks() {
    for deposit in [0, 10] {
        let f = Fixture::new();
        f.mock().policy(&0, &true, &false);
        f.router().top_up(&f.holder, &f.services, &deposit, &10);
        if deposit == 0 {
            f.trace(&["market_info", "config", "position", "vault_of", "lock"]);
        } else {
            f.trace(&[
                "market_info",
                "config",
                "position",
                "vault_of",
                "deposit",
                "lock",
            ]);
        }
    }
}

// [보충의 가격 독립성] 가격 점검 대역이 실패하도록 설정해도 보충은 성공한다.
#[test]
fn mock_top_up_does_not_call_failing_margin_check() {
    let f = Fixture::new();
    f.mock().policy(&5, &false, &true);
    f.router().top_up(&f.holder, &f.services, &10, &10);
    assert_eq!(f.mock().balances(), (10, 10, 0));
}

// [만기 후 보충] 만기 경과는 담보 보충을 막지 않으며 가격·자격 검사 없이 일부 보충을 허용한다.
#[test]
fn mock_top_up_remains_available_after_maturity() {
    let f = Fixture::new();
    f.mock().policy(&5, &true, &false);
    f.e.ledger().set_timestamp(200 + 365 * 86400);
    f.router().top_up(&f.holder, &f.services, &10, &10);
    assert_eq!(f.mock().balances(), (10, 10, 0));
    f.trace(&[
        "market_info",
        "config",
        "position",
        "vault_of",
        "deposit",
        "lock",
    ]);
}

// [없는 포지션 보충 거부] 상환으로 삭제된 포지션에는 담보를 새로 잠그지 않는다.
#[test]
fn mock_missing_position_rejects_top_up() {
    let f = Fixture::new();
    f.mock().clear_position();
    assert_eq!(
        f.router().try_top_up(&f.holder, &f.services, &10, &10),
        Err(Ok(Error::NoPosition.into()))
    );
    assert_eq!(f.mock().balances(), (0, 0, 0));
}

// 포지션은 있지만 정식 볼트 조회가 실패한 경우를 재현함
#[test]
fn missing_vault_rejects_top_up_and_batch_before_deposit() {
    let f = Fixture::new();
    f.e.as_contract(&f.services, || {
        f.e.storage().instance().set(&MockKey::MissingVault, &true);
    });
    let actions = soroban_sdk::vec![
        &f.e,
        BatchAction::Deposit(f.services.clone(), 10),
        BatchAction::Lock(f.services.clone(), 10)
    ];
    assert_eq!(
        f.router().try_top_up(&f.holder, &f.services, &10, &10),
        Err(Ok(Error::NoCollateral.into()))
    );
    assert_eq!(
        f.router().try_batch(&f.holder, &actions),
        Err(Ok(Error::NoCollateral.into()))
    );
    assert_eq!(f.mock().balances(), (0, 0, 0));
}
