// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
use super::*;
use radius_collateral_vault::{AssetConfig, AssetKind};
use soroban_sdk::{
    testutils::{Address as _, IssuerFlags, MockAuth, MockAuthInvoke},
    token, IntoVal,
};
mod vault {
    soroban_sdk::contractimport!(file = "../artifacts/radius_collateral_vault.wasm");
}
#[contract]
struct Registry;
#[contractimpl]
impl Registry {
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
struct Router;
#[contractimpl]
impl Router {
    pub fn lock(env: Env, vault: Address, market: Address, owner: Address, amount: i128) {
        owner.require_auth();
        vault::Client::new(&env, &vault).lock(&market, &amount);
    }
}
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
    (env, owner, asset, router, registry, factory)
}
// 검증: 예상 볼트 주소에 미리 SAC 승인을 부여하고 정확한 소유자 승인으로 배포한다.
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
// 검증: 소유자 또는 생성자에 필요한 승인이 없으면 볼트 배포를 거부한다.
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
// 검증: 지원하지 않는 자산으로 배포하면 볼트 생성과 팩토리 등록이 모두 롤백되는지 확인한다.
#[test]
fn unsupported_asset_rolls_back_deployment_and_factory_mapping() {
    let (env, owner, _, _, _, factory) = setup();
    let asset = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let f = CollateralVaultFactoryClient::new(&env, &factory);
    assert!(f.try_deploy(&owner, &asset).is_err());
    assert_eq!(f.vault_of(&owner, &asset), None);
    assert!(!f.compute_address(&owner, &asset).exists());
}
// 검증: 소유자·자산 조합별 예상 주소가 결정적이며 서로 구분되는지 확인한다.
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

// 검증: WASM 볼트의 10개 시장 배정과 clawback 동기화 자원 사용량을 측정한다.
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
    assert_eq!(c.allocations().iter().map(|a| a.amount).sum::<i128>(), 667);
}
