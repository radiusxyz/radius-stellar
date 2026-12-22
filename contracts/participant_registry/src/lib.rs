#![no_std]

// 대여는 현금 SAC 승인, 차입은 기초 담보 SAC 승인과 별도 KYC/KYB 기록을 요구함
// 관리자의 신규 개시 중지와 참여자의 대리인 등록을 별도로 관리한다.

use radius_repo_types::{
    bump, require, Error, FactoryClient, PermissionAdapterClient, TTL_EXTEND, TTL_THRESHOLD,
};
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, token, Address, Env, Executable,
};
#[contracttype]
#[derive(Clone)]
enum Key {
    Admin,
    Factory,
    PermissionAdapter,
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
fn sac_authorized(e: &Env, who: &Address, asset: &Address) -> bool {
    asset.executable() == Some(Executable::StellarAsset)
        && matches!(
            token::StellarAssetClient::new(e, asset).try_authorized(who),
            Ok(Ok(true))
        )
}

#[contract]
pub struct ParticipantRegistry;
#[contractimpl]
impl ParticipantRegistry {
    // 관리자 승인을 받고 관리자·팩토리를 고정한다. 초기 신규 개시 중지 상태는 false이다.
    pub fn __constructor(e: Env, admin: Address, factory: Address, permission_adapter: Address) {
        admin.require_auth();
        // 고정된 자격 공급자 계약만 연결한다. 잘못된 인터페이스는 조회 시 거절된다.
        require(
            &e,
            matches!(permission_adapter.executable(), Some(Executable::Wasm(_))),
            Error::InvalidConfig,
        );
        e.storage()
            .instance()
            .set(&Key::PermissionAdapter, &permission_adapter);
        e.storage().instance().set(&Key::Admin, &admin);
        e.storage().instance().set(&Key::Factory, &factory);
        e.storage().instance().set(&Key::Paused, &false);
        bump(&e);
    }
    // 마켓의 현금 자산 등록 여부는 Factory에서 검사함. 지분 수령은 개설 중지와 별개임
    pub fn is_lender_eligible(e: Env, lender: Address, cash: Address) -> bool {
        bump(&e);
        sac_authorized(&e, &lender, &cash)
    }
    // 정식 볼트 주소는 호출자가 Factory에서 조회함. 볼트에는 차입자 KYC를 적용하지 않음
    pub fn is_vault_authorized(e: Env, vault: Address, collateral: Address) -> bool {
        bump(&e);
        sac_authorized(&e, &vault, &collateral)
    }
    // 신규 마켓 생성 시 대여자의 현금 SAC만 확인하며 PermissionAdapter를 호출하지 않음
    pub fn can_lend(e: Env, lender: Address, cash: Address) -> Result<(), Error> {
        if Self::openings_paused(e.clone()) {
            return Err(Error::Paused);
        }
        if !Self::is_lender_eligible(e, lender, cash) {
            return Err(Error::Ineligible);
        }
        Ok(())
    }
    // 기존 호출자의 자격 요건은 차입과 동일하게 유지함
    pub fn can_enter(e: Env, participant: Address, asset: Address) -> Result<(), Error> {
        Self::can_borrow(e, participant, asset)
    }
    // 지정 차입자와 최초·추가 차입은 항상 기초 담보 SAC와 KYC/KYB를 함께 검사함
    pub fn can_borrow(e: Env, participant: Address, asset: Address) -> Result<(), Error> {
        if Self::openings_paused(e.clone()) {
            return Err(Error::Paused);
        }
        if !Self::is_eligible(e, participant, asset) {
            return Err(Error::Ineligible);
        }
        Ok(())
    }
    // 해당 자산 또는 지분의 기초 SAC에서 보유 승인 상태를 조회한다.
    pub fn is_eligible(e: Env, who: Address, asset: Address) -> bool {
        bump(&e);
        let base = if asset.executable() == Some(Executable::StellarAsset) {
            asset
        } else {
            let f: Address = e.storage().instance().get(&Key::Factory).unwrap();
            match FactoryClient::new(&e, &f).asset_config(&asset) {
                Some(c) => c.base_asset,
                None => return false,
            }
        };
        if !sac_authorized(&e, &who, &base) {
            return false;
        }
        let adapter = Self::permission_adapter(e.clone());
        // 공급자 오류·미구현·거절은 모두 자격 없음으로 처리한다.
        matches!(
            PermissionAdapterClient::new(&e, &adapter).try_is_address_whitelisted(&who, &base),
            Ok(Ok(true))
        )
    }
    pub fn market_factory(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::Factory).unwrap()
    }
    // 배포 시 고정된 자격 공급자 주소를 조회한다.
    pub fn permission_adapter(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::PermissionAdapter).unwrap()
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
        e.storage()
            .persistent()
            .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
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
            e.storage()
                .persistent()
                .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
        }
        bump(&e);
        e.storage().persistent().get(&k).unwrap_or(false)
    }
}

#[cfg(test)]
mod test;
