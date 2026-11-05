#![no_std]
use radius_repo_types::{bump, FactoryClient};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, token, Address, Env, Executable,
};
#[contracttype]
#[derive(Clone)]
enum Key {
    Admin,
    Factory,
    Paused,
    Delegate(Address, Address),
}
#[contractevent]
pub struct OpeningsPaused {
    pub paused: bool,
}
#[contractevent]
pub struct DelegateSet {
    pub participant: Address,
    pub agent: Address,
    pub allowed: bool,
}
#[contract]
pub struct ParticipantRegistry;
#[contractimpl]
impl ParticipantRegistry {
    pub fn __constructor(e: Env, admin: Address, factory: Address) {
        admin.require_auth();
        e.storage().instance().set(&Key::Admin, &admin);
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Paused, &false);
        bump(&e);
    }
    pub fn is_eligible(e: Env, who: Address, asset: Address) -> bool {
        let base = if asset.executable() == Some(Executable::StellarAsset) {
            asset
        } else {
            let f: Address = e.storage().instance().get(&Key::Factory).unwrap();
            match FactoryClient::new(&e, &f).asset_config(&asset) {
                Some(c) => c.base_asset,
                None => return false,
            }
        };
        if base.executable() != Some(Executable::StellarAsset) {
            return false;
        }
        token::StellarAssetClient::new(&e, &base).authorized(&who)
    }
    pub fn openings_paused(e: Env) -> bool {
        bump(&e);
        e.storage().instance().get(&Key::Paused).unwrap()
    }
    pub fn pause_openings(e: Env, paused: bool) {
        let admin: Address = e.storage().instance().get(&Key::Admin).unwrap();
        admin.require_auth();
        e.storage().instance().set(&Key::Paused, &paused);
        bump(&e);
        OpeningsPaused { paused }.publish(&e);
    }
    pub fn set_delegate(e: Env, participant: Address, agent: Address, allowed: bool) {
        participant.require_auth();
        let k = Key::Delegate(participant.clone(), agent.clone());
        e.storage().persistent().set(&k, &allowed);
        e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        bump(&e);
        DelegateSet {
            participant,
            agent,
            allowed,
        }
        .publish(&e);
    }
    pub fn is_delegate(e: Env, participant: Address, agent: Address) -> bool {
        let k = Key::Delegate(participant, agent);
        if e.storage().persistent().has(&k) {
            e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        }
        bump(&e);
        e.storage().persistent().get(&k).unwrap_or(false)
    }
}
