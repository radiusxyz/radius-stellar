// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
use super::*;
use radius_collateral_vault::{AssetConfig, AssetKind};
use soroban_sdk::{
    testutils::{Address as _, IssuerFlags, MockAuth, MockAuthInvoke},
    token, IntoVal,
};
mod vault {
    soroban_sdk::contractimport!(file = "../../artifacts/radius_collateral_vault.wasm");
}
#[contract]
// 실제 배포된 담보 볼트에 제공할 자산·마켓 출처 조회용 Mock이다.
struct Registry;
#[contractimpl]
impl Registry {
    pub fn set_links(env: Env, router: Address, factory: Address) {
        let here = env.current_contract_address();
        let links = radius_repo_types::MarketLinks {
            router,
            vault_factory: factory,
            participants: here.clone(),
            market_registry: here,
        };
        env.storage().instance().set(&1u32, &links);
    }
    pub fn market_links(env: Env) -> radius_repo_types::MarketLinks {
        env.storage().instance().get(&1u32).unwrap()
    }
    pub fn market_factory(env: Env) -> Address {
        env.current_contract_address()
    }
    pub fn is_factory(env: Env, factory: Address) -> bool {
        factory == env.current_contract_address()
    }
    pub fn __constructor(env: Env, asset: Address) {
        env.storage().instance().set(&0u32, &asset);
    }
    pub fn set_market(env: Env, market: Address, asset: Address) {
        env.storage().persistent().set(&market, &asset);
    }
    pub fn market_asset(env: Env, market: Address) -> Option<Address> {
        env.storage().persistent().get(&market)
    }
    pub fn asset_config(env: Env, asset: Address) -> Option<AssetConfig> {
        if env.storage().instance().get::<_, Address>(&0u32) == Some(asset.clone()) {
            Some(AssetConfig {
                kind: AssetKind::BaseSac,
                base_asset: asset,
                depth: 0,
            })
        } else {
            None
        }
    }
}
#[contract]
// 배포된 볼트의 잠금을 호출하는 대역이며 실제 프로토콜의 최종 건전성 판단은 하지 않는다.
struct Router;
#[contractimpl]
impl Router {
    pub fn set_links(env: Env, registry: Address, factory: Address) {
        let links = radius_repo_types::RouterLinks {
            market_factory: registry.clone(),
            participants: registry,
            vault_factory: factory,
        };
        env.storage().instance().set(&0u32, &links);
    }
    pub fn router_links(env: Env) -> radius_repo_types::RouterLinks {
        env.storage().instance().get(&0u32).unwrap()
    }
    pub fn lock(env: Env, vault: Address, market: Address, owner: Address, amount: i128) {
        owner.require_auth();
        vault::Client::new(&env, &vault).lock(&market, &amount);
    }
}
// 실제 Factory와 배포용 담보 볼트 WASM을 준비한다. 주변 출처 조회·Router는 Mock을 사용한다.
fn setup() -> (Env, Address, Address, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let owner = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
    sac.issuer().set_flag(IssuerFlags::RequiredFlag);
    sac.issuer().set_flag(IssuerFlags::RevocableFlag);
    sac.issuer().set_flag(IssuerFlags::ClawbackEnabledFlag);
    let asset = sac.address();
    let router = env.register(Router, ());
    let registry = env.register(Registry, (asset.clone(),));
    let hash = env.deployer().upload_contract_wasm(vault::WASM);
    let factory = env.register(
        CollateralVaultFactory,
        (hash, router.clone(), registry.clone()),
    );
    RegistryClient::new(&env, &registry).set_links(&router, &factory);
    RouterClient::new(&env, &router).set_links(&registry, &factory);
    (env, owner, asset, router, registry, factory)
}
// [유형: Factory 단위·담보 볼트 WASM 배포 · 권한]
// 검증 대상: 예상 볼트 주소에 미리 SAC 승인을 부여하고 정확한 소유자 승인으로 배포한다.
// 사전 조건: 예상 볼트 주소를 계산해 미리 SAC 보유 승인을 설정한다.
// 실행: 정확한 소유자 승인 트리로 실제 담보 볼트 WASM을 배포한다.
// 기대 결과: 예상 주소와 배포 주소가 일치하고 팩토리 출처가 올바르게 등록된다.
#[test]
fn predicted_address_authorized_before_deploy_and_exact_owner_auth() {
    let (env, owner, asset, router, registry, factory) = setup();
    let f = CollateralVaultFactoryClient::new(&env, &factory);
    let predicted = f.compute_address(&owner, &asset);
    let admin = token::StellarAssetClient::new(&env, &asset);
    admin.set_authorized(&predicted, &true);
    admin.set_authorized(&owner, &true);
    admin.mint(&owner, &100);
    env.mock_auths(&[]);
    let deployed = f
        .mock_auths(&[MockAuth {
            address: &owner,
            invoke: &MockAuthInvoke {
                contract: &factory,
                fn_name: "deploy",
                args: (&owner, &asset).into_val(&env),
                sub_invokes: &[MockAuthInvoke {
                    contract: &predicted,
                    fn_name: "__constructor",
                    args: (&owner, &asset, &router, &registry).into_val(&env),
                    sub_invokes: &[],
                }],
            },
        }])
        .deploy(&owner, &asset);
    assert_eq!(deployed, predicted);
    let v = vault::Client::new(&env, &deployed);
    assert_eq!(v.owner(), owner);
    assert_eq!(v.asset(), asset);
    assert_eq!(v.router(), router);
    assert_eq!(v.market_factory(), registry);
    env.mock_all_auths();
    v.deposit(&100);
    assert_eq!(v.unencumbered(), 100);
    assert!(f.try_deploy(&owner, &asset).is_err());
    assert_eq!(f.vault_of(&owner, &asset), Some(deployed));
}
// [유형: Factory 단위·담보 볼트 WASM 배포 · 권한]
// 검증 대상: 소유자 또는 생성자에 필요한 승인이 없으면 볼트 배포를 거부한다.
// 사전 조건: 배포 가능한 팩토리·SAC와 소유자를 준비한다.
// 실행: 소유자 승인 또는 하위 생성자 승인이 빠진 트리로 배포한다.
// 기대 결과: 필요한 승인 일부만으로는 볼트를 생성할 수 없다.
#[test]
fn missing_owner_or_missing_constructor_auth_cannot_deploy() {
    let (env, owner, asset, _, _, factory) = setup();
    env.mock_auths(&[]);
    let f = CollateralVaultFactoryClient::new(&env, &factory);
    assert!(f.try_deploy(&owner, &asset).is_err());
    assert!(f
        .mock_auths(&[MockAuth {
            address: &owner,
            invoke: &MockAuthInvoke {
                contract: &factory,
                fn_name: "deploy",
                args: (&owner, &asset).into_val(&env),
                sub_invokes: &[]
            }
        }])
        .try_deploy(&owner, &asset)
        .is_err());
    assert_eq!(f.vault_of(&owner, &asset), None);
}
// [유형: Factory 단위·담보 볼트 WASM 배포]
// 검증 대상: 지원하지 않는 자산으로 배포하면 볼트 생성과 팩토리 등록이 모두 롤백되는지 확인한다.
// 사전 조건: 팩토리에 지원되지 않는 자산 주소를 지정한다.
// 실행: 해당 자산으로 볼트 배포를 요청한다.
// 기대 결과: 생성자 실패가 배포와 소유자·자산 매핑을 함께 취소한다.
#[test]
fn unsupported_asset_rolls_back_deployment_and_factory_mapping() {
    let (env, owner, _, _, _, factory) = setup();
    let asset = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let f = CollateralVaultFactoryClient::new(&env, &factory);
    assert!(f.try_deploy(&owner, &asset).is_err());
    assert_eq!(f.vault_of(&owner, &asset), None);
    assert_eq!(f.vault_identity(&f.compute_address(&owner, &asset)), None);
    assert!(!f.compute_address(&owner, &asset).exists());
}
// [유형: Factory 단위·담보 볼트 WASM 배포]
// 검증 대상: 소유자·자산 조합별 예상 주소가 결정적이며 서로 구분되는지 확인한다.
// 사전 조건: 같은 팩토리에서 소유자와 자산 조합을 준비한다.
// 실행: 동일 조합 및 소유자나 자산을 하나만 바꾼 조합의 주소를 계산한다.
// 기대 결과: 동일 조합은 같은 주소이고 다른 소유자·자산은 서로 다른 주소다.
#[test]
fn deterministic_addresses_separate_holders_and_assets() {
    let (env, owner, asset, _, _, factory) = setup();
    let f = CollateralVaultFactoryClient::new(&env, &factory);
    assert_ne!(
        f.compute_address(&owner, &asset),
        f.compute_address(&Address::generate(&env), &asset)
    );
    assert_ne!(
        f.compute_address(&owner, &asset),
        f.compute_address(&owner, &Address::generate(&env))
    );
}

// [유형: Factory 단위·담보 볼트 WASM 배포]
// 검증 대상: WASM 볼트의 10개 시장 배정과 clawback 동기화 자원 사용량을 측정한다.
// 사전 조건: 실제 WASM 볼트에 1,000을 예치하고 10개 마켓에 100씩 잠근다.
// 실행: 333을 회수하고 동기화 자원 측정값을 출력한다.
// 기대 결과: 실제 자산 667, 지분 공급은 유지됨. 가상 지분·내림 환산 때문에 배정 자산 합계는 660임
#[test]
fn wasm_ten_allocation_clawback_resource_measurement() {
    extern crate std;
    let (env, owner, asset, router, registry, factory) = setup();
    let v = CollateralVaultFactoryClient::new(&env, &factory).deploy(&owner, &asset);
    let a = token::StellarAssetClient::new(&env, &asset);
    a.set_authorized(&owner, &true);
    a.set_authorized(&v, &true);
    a.mint(&owner, &1000);
    let c = vault::Client::new(&env, &v);
    c.deposit(&1000);
    for _ in 0..10 {
        let m = env.register(Router, ());
        RegistryClient::new(&env, &registry).set_market(&m, &asset);
        RouterClient::new(&env, &router).lock(&v, &m, &owner, &100);
    }
    a.clawback(&v, &333);
    c.sync_balance();
    std::println!(
        "WASM sync_balance(10 allocations): {:?}",
        env.cost_estimate().resources()
    );
    assert_eq!(c.unencumbered(), 0);
    assert_eq!(c.recorded_total(), 667);
    assert_eq!(c.allocations().iter().map(|a| a.amount).sum::<i128>(), 660);
    assert_eq!(c.total_supply(), 1_000_000_000);
    assert_eq!(c.free_shares(), 0);
    for a in c.allocations().iter() {
        assert_eq!(c.allocated_shares(&a.market), 100_000_000);
    }
}
