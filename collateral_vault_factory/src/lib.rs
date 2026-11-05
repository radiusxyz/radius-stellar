#![no_std]
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, xdr::ToXdr, Address,
    BytesN, ContractExecutable, Env,
};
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
        env.storage().instance().extend_ttl(100_000, 500_000);
    }
    pub fn wasm_hash(env: Env) -> BytesN<32> {
        env.storage().instance().get(&Key::Wasm).unwrap()
    }
    pub fn router(env: Env) -> Address {
        env.storage().instance().get(&Key::Router).unwrap()
    }
    pub fn market_factory(env: Env) -> Address {
        env.storage().instance().get(&Key::MarketFactory).unwrap()
    }
    pub fn salt_for(env: Env, owner: Address, asset: Address) -> BytesN<32> {
        env.crypto().sha256(&(owner, asset).to_xdr(&env)).into()
    }
    pub fn compute_address(env: Env, owner: Address, asset: Address) -> Address {
        let salt = Self::salt_for(env.clone(), owner, asset);
        env.deployer()
            .with_current_contract(salt)
            .deployed_address()
    }
    pub fn vault_address(env: Env, owner: Address, asset: Address) -> Address {
        Self::compute_address(env, owner, asset)
    }
    pub fn vault_identity(env: Env, vault: Address) -> Option<(Address, Address)> {
        let key = Key::Identity(vault);
        if env.storage().persistent().has(&key) {
            env.storage()
                .persistent()
                .extend_ttl(&key, 100_000, 500_000);
        }
        env.storage().persistent().get(&key)
    }
    pub fn vault_of(env: Env, owner: Address, asset: Address) -> Option<Address> {
        let key = Key::Vault(owner, asset);
        if env.storage().persistent().has(&key) {
            env.storage()
                .persistent()
                .extend_ttl(&key, 100_000, 500_000);
        }
        env.storage().persistent().get(&key)
    }
    pub fn deploy(env: Env, owner: Address, asset: Address) -> Result<Address, Error> {
        owner.require_auth();
        if Self::vault_of(env.clone(), owner.clone(), asset.clone()).is_some() {
            return Err(Error::AlreadyDeployed);
        }
        let salt = Self::salt_for(env.clone(), owner.clone(), asset.clone());
        let vault = env
            .deployer()
            .with_current_contract(salt.clone())
            .deploy_contract(
                ContractExecutable::Wasm(Self::wasm_hash(env.clone())),
                (
                    owner.clone(),
                    asset.clone(),
                    Self::router(env.clone()),
                    Self::market_factory(env.clone()),
                ),
            );
        let identity = Key::Identity(vault.clone());
        env.storage()
            .persistent()
            .set(&identity, &(owner.clone(), asset.clone()));
        env.storage()
            .persistent()
            .extend_ttl(&identity, 100_000, 500_000);
        let key = Key::Vault(owner.clone(), asset.clone());
        env.storage().persistent().set(&key, &vault);
        env.storage()
            .persistent()
            .extend_ttl(&key, 100_000, 500_000);
        env.storage().instance().extend_ttl(100_000, 500_000);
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
