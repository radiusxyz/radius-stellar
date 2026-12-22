//! [유형: Factory 단위·WASM 배포] 실제 MarketFactory 정책과 배포 결과를 검증한다.
//! Registry는 자격·pause 제어용 Mock이고, 생성되는 Market/LendingVault는 실제 WASM이다.
//! 실행: cargo test --manifest-path market_factory/Cargo.toml --locked --offline
use super::*;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Ledger},
};

const MARKET: &[u8] = include_bytes!("../../../artifacts/radius_repo_market.wasm");
const VAULT: &[u8] = include_bytes!("../../../artifacts/radius_lending_vault.wasm");

#[contract]
// pause와 자격 결과만 제어한다. 생성된 Market/LendingVault는 대역이 아니라 실제 WASM이다.
struct RegistryMock;
#[contractimpl]
impl RegistryMock {
    // 이 단위 테스트에서는 Router·ParticipantRegistry·VaultFactory가 한 대역을 공유함
    pub fn set_factory(e: Env, factory: Address) {
        e.storage().instance().set(&"factory", &factory);
    }
    pub fn market_factory(e: Env) -> Address {
        e.storage().instance().get(&"factory").unwrap()
    }
    pub fn router(e: Env) -> Address {
        e.current_contract_address()
    }
    pub fn router_links(e: Env) -> RouterLinks {
        RouterLinks {
            market_factory: Self::market_factory(e.clone()),
            participants: e.current_contract_address(),
            vault_factory: e.current_contract_address(),
        }
    }
    pub fn collateral(e: Env) -> Address {
        e.storage().instance().get(&"nav_asset").unwrap()
    }
    pub fn set_collateral(e: Env, asset: Address) {
        e.storage().instance().set(&"nav_asset", &asset);
    }
    pub fn get_price(_e: Env) -> i128 {
        10_000_000
    }
    pub fn policy(e: Env, paused: bool, eligible: bool) {
        e.storage().instance().set(&"paused", &paused);
        e.storage().instance().set(&"eligible", &eligible);
    }
    pub fn is_lender_eligible(e: Env, lender: Address, cash: Address) -> bool {
        Self::is_eligible(e, lender, cash)
    }
    pub fn can_lend(e: Env, lender: Address, cash: Address) -> Result<(), Error> {
        Self::can_borrow(e, lender, cash)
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
        e.storage().instance().get(&"paused").unwrap_or(false)
    }
    pub fn is_eligible(e: Env, _who: Address, _asset: Address) -> bool {
        e.storage().instance().get(&"eligible").unwrap_or(true)
    }
}
// 실제 Factory, 두 배포용 WASM 해시, 테스트 SAC와 기본 생성 조건을 함께 준비한다.
struct F {
    e: Env,
    factory: Address,
    registry: Address,
    params: MarketTerms,
}
impl F {
    fn new() -> Self {
        let mut e = Env::default();
        e.set_config(soroban_sdk::testutils::EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        e.mock_all_auths();
        e.ledger().set_timestamp(100);
        let registry = e.register(RegistryMock, ());
        let collateral = e
            .register_stellar_asset_contract_v2(Address::generate(&e))
            .address();
        let cash = e
            .register_stellar_asset_contract_v2(Address::generate(&e))
            .address();
        let adapter = registry.clone();
        let pc = e.register(
            radius_protocol_config::ProtocolConfig,
            (Address::generate(&e), 3u32),
        );
        let config = radius_protocol_config::ProtocolConfigClient::new(&e, &pc);
        config.set_max_term(&(365 * 86400));
        config.set_max_apr(&10000);
        config.set_lending_asset(
            &cash,
            &LendingPolicy {
                min_debt: 1,
                day_count_basis: 360,
            },
        );
        config.set_collateral(
            &collateral,
            &CollateralProfile {
                collateral_vault_factory: registry.clone(),
                participants: registry.clone(),
                price_adapter: adapter.clone(),
            },
        );
        RegistryMockClient::new(&e, &registry).set_collateral(&collateral);
        config.set_nav_policy(
            &collateral,
            &NavPolicy {
                adapter: registry.clone(),
                floor: 9_500_000,
            },
        );
        for d in 1..=3 {
            config.set_borrow_ltv(&collateral, &d, &9200);
        }
        let mr = e.register(
            radius_market_registry::MarketRegistry,
            (Address::generate(&e), 60u64),
        );
        let mh = e.deployer().upload_contract_wasm(MARKET);
        let vh = e.deployer().upload_contract_wasm(VAULT);
        let factory = Address::generate(&e);
        RegistryMockClient::new(&e, &registry).set_factory(&factory);
        e.register_at(
            &factory,
            MarketFactory,
            (
                registry.clone(),
                registry.clone(),
                registry.clone(),
                pc.clone(),
                mr.clone(),
                mh,
                vh,
                soroban_sdk::vec![&e, collateral.clone()],
            ),
        );
        radius_market_registry::MarketRegistryClient::new(&e, &mr).bootstrap_factory(&factory);
        let params = MarketTerms {
            collateral_market: None,
            designated_borrower: None,
            lender: Address::generate(&e),
            collateral,
            asset: cash,
            adapter,
            maturity: 1000,
            apr: 1200,
            year_basis_days: 360,
            borrow_ltv: 9200,
            liquidation_ltv: 9500,
            min_first_draw_bps: 1,
        };
        Self {
            e,
            factory,
            registry,
            params,
        }
    }
    fn client(&self) -> MarketFactoryClient<'_> {
        MarketFactoryClient::new(&self.e, &self.factory)
    }
}

// [유형: 배포·출처]
// 검증 대상: Market/LV를 원자적으로 배포하고 지분 출처·깊이·불변 설정을 등록한다.
// 사전 조건: 실제 MarketFactory와 Market/LendingVault WASM 해시를 준비한다.
// 실행: 조건으로 마켓·현금 볼트를 배포하고 같은 조건을 다시 요청한다.
// 기대 결과: 쌍의 주소·설정·지분 출처·깊이가 등록되고 동일 조건의 중복 배포는 거부된다.
#[test]
fn deploys_real_wasm_pair_and_registers_provenance() {
    let f = F::new();
    let (market, vault) = f
        .client()
        .create_market(&radius_repo_types::MarketRequest::from(&f.params));
    let info = f.client().market_info(&market).unwrap();
    assert_eq!(info.lending_vault, vault);
    assert_eq!(info.collateral, f.params.collateral);
    assert_eq!(f.client().depth_of(&market), 1);
    assert_eq!(f.client().share_market(&vault), Some(market.clone()));
    let cfg = f.client().asset_config(&vault).unwrap();
    assert_eq!(cfg.kind, AssetKind::LendingShare);
    assert_eq!(cfg.base_asset, f.params.collateral);
    let c = MarketClient::new(&f.e, &market).config();
    assert_eq!(c.params, f.params);
    assert_eq!(c.lending_vault, vault);
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&f.params)),
        Err(Ok(Error::AlreadyCreated.into()))
    );
}

// [유형: 권한]
// 검증 대상: 고정 대여자의 승인이 없으면 계약 배포를 시작하지 않는다.
// 사전 조건: 정상 생성 파라미터에서 승인 대역을 비운다.
// 실행: 대여자 승인 없이 create_market을 호출한다.
// 기대 결과: 실제 WASM 배포를 시작하기 전에 요청이 거부된다.
#[test]
fn missing_lender_authorization_rejects_creation() {
    let f = F::new();
    f.e.mock_auths(&[]);
    assert!(f
        .client()
        .try_create_market(&radius_repo_types::MarketRequest::from(&f.params))
        .is_err());
}

// [유형: 진입 정책]
// 검증 대상: pause와 자격 거부를 구분하고 정책 복원 후 정상 생성된다.
// 사전 조건: 자격·pause를 제어하는 Registry Mock을 연결한다.
// 실행: pause, 자격 거부, 정책 복원 상태에서 마켓 생성을 시도한다.
// 기대 결과: 각 거부 원인을 구분하고 정책 복원 후 같은 정상 조건으로 생성할 수 있다.
#[test]
fn pause_and_issuer_eligibility_gate_new_markets() {
    let f = F::new();
    let r = RegistryMockClient::new(&f.e, &f.registry);
    r.policy(&true, &true);
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&f.params)),
        Err(Ok(Error::Paused.into()))
    );
    r.policy(&false, &false);
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&f.params)),
        Err(Ok(Error::Ineligible.into()))
    );
    r.policy(&false, &true);
    f.client()
        .create_market(&radius_repo_types::MarketRequest::from(&f.params));
}

// [유형: 파라미터 경계]
// 검증 대상: 허용 범위를 넘는 금리와 미래가 아닌 만기를 거부한다.
// 사전 조건: 정상 마켓 파라미터의 복사본들을 준비한다.
// 실행: 허용 범위를 넘은 APR과 이미 도달한 만기를 지정한다.
// 기대 결과: 각 설정은 InvalidConfig로 거부되고 정상 배포 주소를 선점하지 않는다.
#[test]
fn invalid_parameter_matrix_rejects_before_deployment() {
    let f = F::new();
    for case in 0..2 {
        let mut p = f.params.clone();
        match case {
            0 => p.apr = 10001,
            _ => p.maturity = 100,
        }
        assert_eq!(
            f.client()
                .try_create_market(&radius_repo_types::MarketRequest::from(&p)),
            Err(Ok(Error::InvalidConfig.into()))
        );
    }
    // 거부된 호출들이 정상 조건의 결정적 배포 주소를 선점하지 않았음을 확인한다.
    f.client()
        .create_market(&radius_repo_types::MarketRequest::from(&f.params));
}

// [생성 만기 경계] 현재 시각·과거·최대 기간 초과는 거부하고 max_term 경계는 허용한다.
#[test]
fn creation_requires_future_maturity_within_max_term() {
    let f = F::new();
    let now = f.e.ledger().timestamp();
    let max_term = 365 * 86400;
    let mut request = MarketRequest::from(&f.params);
    for maturity in [now - 1, now, now + max_term + 1] {
        request.maturity = maturity;
        assert_eq!(
            f.client().try_create_market(&request),
            Err(Ok(Error::InvalidConfig.into()))
        );
    }
    request.maturity = now + max_term;
    let (market, _) = f.client().create_market(&request);
    let client = MarketClient::new(&f.e, &market);
    assert_eq!(client.config().params.maturity, request.maturity);
    assert!(!client.isMatured());
    f.e.ledger().set_timestamp(request.maturity);
    assert!(client.isMatured());
}

// [유형: 재담보 경계]
// 검증 대상: 직하위보다 늦은 만기와 4단계 생성은 거부하고 3단계까지 허용한다.
// 사전 조건: 기초 마켓의 지분으로 다음 마켓을 만드는 체인을 준비한다.
// 실행: 하위보다 늦은 만기, 정상 2·3단계, 4단계 생성을 순서대로 시도한다.
// 기대 결과: 상위 만기 제한과 최대 깊이 3을 강제한다.
#[test]
fn lower_maturity_and_three_level_depth_limits_are_enforced() {
    let f = F::new();
    let (_, lv1) = f
        .client()
        .create_market(&radius_repo_types::MarketRequest::from(&f.params));
    let mut p = f.params.clone();
    p.collateral = lv1;
    p.collateral_market = f.client().share_market(&p.collateral);
    p.maturity += 1;
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&p)),
        Err(Ok(Error::Maturity.into()))
    );
    p.maturity -= 2;
    assert!(f
        .client()
        .try_create_market(&MarketRequest::from(&p))
        .is_err());
    p.maturity = f.params.maturity;
    p.borrow_ltv = 9100;
    let (_, lv2) = f
        .client()
        .create_market(&radius_repo_types::MarketRequest::from(&p));
    p.collateral = lv2;
    p.collateral_market = f.client().share_market(&p.collateral);
    p.borrow_ltv -= 100;
    let (m3, lv3) = f
        .client()
        .create_market(&radius_repo_types::MarketRequest::from(&p));
    assert_eq!(f.client().depth_of(&m3), 3);
    p.collateral = lv3;
    p.collateral_market = f.client().share_market(&p.collateral);
    p.borrow_ltv -= 100;
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&p)),
        Err(Ok(Error::Depth.into()))
    );
}

// [유형: 자산 출처]
// 검증 대상: 미등록 담보와 SAC가 아닌 현금 주소를 거부한다.
// 사전 조건: 정상 Factory 조건에서 담보·현금 주소만 바꾼다.
// 실행: 미등록 담보와 SAC가 아닌 계약을 현금으로 지정한다.
// 기대 결과: 둘 다 UnsupportedAsset으로 거부된다.
#[test]
fn unsupported_collateral_and_non_sac_cash_are_rejected() {
    let f = F::new();
    let mut p = f.params.clone();
    p.collateral = Address::generate(&f.e);
    p.collateral_market = f.client().share_market(&p.collateral);
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&p)),
        Err(Ok(Error::UnsupportedAsset.into()))
    );
    p = f.params.clone();
    p.asset = f.registry.clone();
    assert_eq!(
        f.client()
            .try_create_market(&radius_repo_types::MarketRequest::from(&p)),
        Err(Ok(Error::UnsupportedAsset.into()))
    );
}

// 등록 실패를 주입하는 대역. 배포 뒤 등록에서 실패하도록 한다.
#[contract]
struct RejectRegistration;
#[contractimpl]
impl RejectRegistration {
    pub fn is_factory(_e: Env, _factory: Address) -> bool {
        true
    }
    pub fn market_info(_e: Env, _market: Address) -> Option<MarketRecord> {
        None
    }
    pub fn register(e: Env, _factory: Address, _market: Address) {
        soroban_sdk::panic_with_error!(&e, Error::InvalidConfig);
    }
}
// [유형: 원자성] 최종 등록 실패 후 같은 주소로 재배포가 가능해야 Market/LV 배포도 취소된 것이다.
#[test]
fn registration_failure_rolls_back_both_deployments() {
    let f = F::new();
    let registry = f.client().market_registry();
    f.e.register_at(&registry, RejectRegistration, ());
    let request = MarketRequest::from(&f.params);
    assert!(f.client().try_create_market(&request).is_err());
    f.e.register_at(
        &registry,
        radius_market_registry::MarketRegistry,
        (Address::generate(&f.e), 60u64),
    );
    let central = radius_market_registry::MarketRegistryClient::new(&f.e, &registry);
    assert!(central.is_factory(&f.factory));
    let (market, lv) = f.client().create_market(&request);
    assert_eq!(central.market_count(), 1);
    assert_eq!(central.share_market(&lv), Some(market));
}

// [유형: 내부 출처 방어] 다른 Router 또는 잘못된 기초 담보 메타데이터를 가진 체인은 거부한다.
#[test]
fn lower_router_and_base_asset_must_match() {
    let f = F::new();
    let (_, lv) = f.client().create_market(&MarketRequest::from(&f.params));
    let mut req = MarketRequest::from(&f.params);
    req.collateral = lv.clone();
    req.collateral_market = f.client().share_market(&lv);
    req.borrow_ltv = 9100;
    let router = f.e.as_contract(&f.factory, || addr(&f.e, Key::Router));
    f.e.as_contract(&f.factory, || {
        f.e.storage()
            .instance()
            .set(&Key::Router, &Address::generate(&f.e))
    });
    assert_eq!(
        f.client().try_create_market(&req),
        Err(Ok(Error::InvalidConfig.into()))
    );
    f.e.as_contract(&f.factory, || {
        f.e.storage().instance().set(&Key::Router, &router)
    });
    let pc_address =
        f.e.as_contract(&f.factory, || addr(&f.e, Key::ProtocolConfig));
    let pc = radius_protocol_config::ProtocolConfigClient::new(&f.e, &pc_address);
    pc.set_collateral(
        &f.params.asset,
        &pc.collateral_profile(&f.params.collateral).unwrap(),
    );
    pc.set_borrow_ltv(&f.params.asset, &2, &9200);
    let original = f.client().asset_config(&lv).unwrap();
    let mut incorrect = original.clone();
    incorrect.base_asset = f.params.asset.clone();
    f.e.as_contract(&f.factory, || {
        f.e.storage()
            .persistent()
            .set(&Key::Asset(lv.clone()), &incorrect)
    });
    assert_eq!(
        f.client().try_create_market(&req),
        Err(Ok(Error::InvalidConfig.into()))
    );
    f.e.as_contract(&f.factory, || {
        f.e.storage()
            .persistent()
            .set(&Key::Asset(lv.clone()), &original)
    });
    f.client().create_market(&req);
}
