#![no_std]

use radius_repo_types::{bump, require, Error, TTL_EXTEND, TTL_THRESHOLD};
use soroban_sdk::{contract, contractevent, contractimpl, contracttype, Address, Env, Executable};

#[contracttype]
#[derive(Clone)]
enum Key {
    Updater,
    Approval(Address, Address),
}
#[contractevent]
pub struct ApprovalUpdated {
    pub participant: Address,
    pub asset: Address,
    pub valid_until: u64,
}
// 외부 KYC 결과를 권한 있는 동기화 주체가 기록한다. 외부 API를 직접 조회하지 않는다.
#[contract]
pub struct PermissionAdapter;
#[contractimpl]
impl PermissionAdapter {
    // 동기화 주체는 배포 시 고정한다. SAC 발행자·Registry 관리자와 별도 역할이다.
    pub fn __constructor(e: Env, updater: Address) {
        updater.require_auth();
        e.storage().instance().set(&Key::Updater, &updater);
        bump(&e);
    }
    pub fn updater(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::Updater).unwrap()
    }
    // KYC 승인 만료는 Unix 초. TTL 연장이 승인 유효기간을 늘리지는 않는다.
    pub fn set_approval(e: Env, participant: Address, asset: Address, valid_until: u64) {
        Self::updater(e.clone()).require_auth();
        require(
            &e,
            asset.executable() == Some(Executable::StellarAsset),
            Error::UnsupportedAsset,
        );
        require(
            &e,
            valid_until > e.ledger().timestamp(),
            Error::InvalidConfig,
        );
        let key = Key::Approval(participant.clone(), asset.clone());
        e.storage().persistent().set(&key, &valid_until);
        e.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        ApprovalUpdated {
            participant,
            asset,
            valid_until,
        }
        .publish(&e);
    }
    // 철회는 즉시 적용한다. 미등록 항목 철회도 허용해 동기화 재시도를 단순화한다.
    pub fn revoke(e: Env, participant: Address, asset: Address) {
        Self::updater(e.clone()).require_auth();
        e.storage()
            .persistent()
            .remove(&Key::Approval(participant.clone(), asset.clone()));
        ApprovalUpdated {
            participant,
            asset,
            valid_until: 0,
        }
        .publish(&e);
    }
    /// 참여자와 기초 SAC에 대한 KYC 기록만 조회함
    /// 발행자의 SAC 보유 승인과 신규 진입 중지는 ParticipantRegistry에서 검사함
    pub fn is_address_whitelisted(e: Env, participant: Address, asset: Address) -> bool {
        bump(&e);
        let key = Key::Approval(participant, asset);
        let records = e.storage().persistent();
        let Some(until) = records.get::<_, u64>(&key) else {
            return false;
        };
        records.extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        e.ledger().timestamp() < until
    }
    /// 기존 클라이언트용 조회 함수로 동일한 KYC 기록과 만료 기준을 사용함
    pub fn is_approved(e: Env, participant: Address, asset: Address) -> bool {
        Self::is_address_whitelisted(e, participant, asset)
    }
}

#[cfg(test)]
mod test;
