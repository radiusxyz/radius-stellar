#![no_std]

// 참여 자격은 자체 명단 대신 SAC 승인 상태에서 읽는다.
// 관리자의 신규 개시 중지와 참여자의 대리인 등록을 별도로 관리한다.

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
    // 관리자 승인을 받고 관리자·팩토리를 고정한다. 초기 신규 개시 중지 상태는 false이다.
    pub fn __constructor(e: Env, admin: Address, factory: Address) {
        admin.require_auth();
        e.storage().instance().set(&Key::Admin, &admin);
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Paused, &false);
        bump(&e);
    }
    // 해당 자산 또는 지분의 기초 SAC에서 보유 승인 상태를 조회한다.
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
    // 신규 시장 생성·대출 개시 중지 상태를 조회한다.
    pub fn openings_paused(e: Env) -> bool {
        bump(&e);
        e.storage().instance().get(&Key::Paused).unwrap()
    }
    // 관리자만 신규 개시 중지 상태를 바꿀 수 있다. SAC 승인이나 잔고를 바꾸지는 않는다.
    pub fn pause_openings(e: Env, paused: bool) {
        let admin: Address = e.storage().instance().get(&Key::Admin).unwrap();
        admin.require_auth();
        e.storage().instance().set(&Key::Paused, &paused);
        bump(&e);
        OpeningsPaused { paused }.publish(&e);
    }
    // 참여자 자신의 승인으로 대리인 권한을 부여하거나 철회하고 이벤트를 남긴다.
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
    // 참여자가 해당 주소를 대리인으로 등록했는지 조회한다.
    pub fn is_delegate(e: Env, participant: Address, agent: Address) -> bool {
        let k = Key::Delegate(participant, agent);
        if e.storage().persistent().has(&k) {
            e.storage().persistent().extend_ttl(&k, 100_000, 500_000);
        }
        bump(&e);
        e.storage().persistent().get(&k).unwrap_or(false)
    }
}

#[cfg(test)]
mod test;
