#![no_std]

// 소유자·자산 조합별로 담보 볼트 하나를 결정적 주소에 배포한다.
// 예상 주소를 미리 구할 수 있으므로 실제 발행자에게 배포 전 SAC 보유 승인을 요청할 수 있다.

use radius_repo_types::{FactoryClient, MarketRegistryClient};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, xdr::ToXdr, Address,
    BytesN, ContractExecutable, Env,
};
// 컨트랙트 WASM에 다른 컨트랙트 크레이트를 링크하지 않으려고 CollateralVault와 같은 값을 따로 둔다.
const TTL_THRESHOLD: u32 = 100_000;
const TTL_EXTEND: u32 = 500_000;
#[contracttype]
#[derive(Clone)]
enum Key {
    Wasm,
    Identity(Address),
    Router,
    MarketFactory,
    Vault(Address, Address),
}
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyDeployed = 1,
    InvalidConfig = 2,
}
#[contractevent]
pub struct VaultDeployed {
    #[topic]
    pub owner: Address,
    #[topic]
    pub asset: Address,
    pub vault: Address,
    pub salt: BytesN<32>,
}
#[contract]
pub struct CollateralVaultFactory;
#[contractimpl]
impl CollateralVaultFactory {
    // 배포할 볼트 WASM 해시와 Router·MarketFactory 주소를 고정한다.
    pub fn __constructor(
        env: Env,
        wasm_hash: BytesN<32>,
        router: Address,
        market_factory: Address,
    ) {
        env.storage().instance().set(&Key::Wasm, &wasm_hash);
        env.storage().instance().set(&Key::Router, &router);
        env.storage()
            .instance()
            .set(&Key::MarketFactory, &market_factory);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
    }
    // 새 볼트 배포에 사용할 WASM 코드 해시를 반환한다.
    pub fn wasm_hash(env: Env) -> BytesN<32> {
        env.storage().instance().get(&Key::Wasm).unwrap()
    }
    // 배포 시 연결한 Router 주소를 반환한다.
    pub fn router(env: Env) -> Address {
        env.storage().instance().get(&Key::Router).unwrap()
    }
    // 자산·시장 출처를 확인하는 MarketFactory 주소를 반환한다.
    pub fn market_factory(env: Env) -> Address {
        env.storage().instance().get(&Key::MarketFactory).unwrap()
    }
    // 소유자와 자산을 XDR로 직렬화하고 해시하여 동일 조합에 동일 salt를 만든다.
    pub fn salt_for(env: Env, owner: Address, asset: Address) -> BytesN<32> {
        env.crypto().sha256(&(owner, asset).to_xdr(&env)).into()
    }
    // 소유자·자산에서 유도한 salt로 배포 전 볼트 주소를 계산한다.
    pub fn compute_address(env: Env, owner: Address, asset: Address) -> Address {
        let salt = Self::salt_for(env.clone(), owner, asset);
        env.deployer()
            .with_current_contract(salt)
            .deployed_address()
    }
    // 주소 사전 승인에 사용할 예상 볼트 주소를 반환한다. 아직 배포하지 않는다.
    pub fn vault_address(env: Env, owner: Address, asset: Address) -> Address {
        Self::compute_address(env, owner, asset)
    }
    // 이 팩토리가 만든 볼트의 소유자와 보관 자산을 조회한다.
    pub fn vault_identity(env: Env, vault: Address) -> Option<(Address, Address)> {
        let key = Key::Identity(vault);
        if env.storage().persistent().has(&key) {
            env.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        }
        env.storage().persistent().get(&key)
    }
    // 소유자·자산 조합으로 이미 배포된 볼트를 조회한다. 없으면 None이다.
    pub fn vault_of(env: Env, owner: Address, asset: Address) -> Option<Address> {
        let key = Key::Vault(owner, asset);
        if env.storage().persistent().has(&key) {
            env.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        }
        env.storage().persistent().get(&key)
    }
    // 소유자 승인을 검사하고 중복 배포를 거부한다. 볼트 배포 후 정방향·역방향 출처 정보를 저장한다.
    // 이 함수가 SAC 발행자 승인을 자동 부여하는 것은 아니다.
    pub fn deploy(env: Env, owner: Address, asset: Address) -> Result<Address, Error> {
        owner.require_auth();
        if Self::vault_of(env.clone(), owner.clone(), asset.clone()).is_some() {
            return Err(Error::AlreadyDeployed);
        }
        // 배포 전 설정만 순차 조회함. 사용자 자격과 신규 개설 중지는 차입 시 검사함
        let router = Self::router(env.clone());
        let factory = Self::market_factory(env.clone());
        let links = FactoryClient::new(&env, &factory).market_links();
        if links.vault_factory != env.current_contract_address()
            || links.router != router
            || !links.matches_router_and_registry(&env, &factory)
            || !MarketRegistryClient::new(&env, &links.market_registry).is_factory(&factory)
        {
            return Err(Error::InvalidConfig);
        }
        let salt = Self::salt_for(env.clone(), owner.clone(), asset.clone());
        let vault = env
            .deployer()
            .with_current_contract(salt.clone())
            .deploy_contract(
                ContractExecutable::Wasm(Self::wasm_hash(env.clone())),
                (owner.clone(), asset.clone(), router, factory),
            );
        let identity = Key::Identity(vault.clone());
        env.storage()
            .persistent()
            .set(&identity, &(owner.clone(), asset.clone()));
        env.storage()
            .persistent()
            .extend_ttl(&identity, TTL_THRESHOLD, TTL_EXTEND);
        let key = Key::Vault(owner.clone(), asset.clone());
        env.storage().persistent().set(&key, &vault);
        env.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        VaultDeployed {
            owner,
            asset,
            vault: vault.clone(),
            salt,
        }
        .publish(&env);
        Ok(vault)
    }
}
#[cfg(test)]
mod test;
