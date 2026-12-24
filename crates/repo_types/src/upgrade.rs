//! PermissionAdapter와 NavOracle에만 노출하는 지연된 코드 교체 절차
use crate::{bump, require, time_add, Error};
use soroban_sdk::{contractevent, contracttype, Address, BytesN, Env, Executable};

/// 초 단위 최소 검토 기간. 마켓 코드 쌍 변경에도 같은 하한을 적용함
pub const CODE_DELAY: u64 = 86_400;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpgradePlan {
    pub wasm_hash: BytesN<32>,
    pub ready_at: u64,
}

#[contracttype]
enum UpgradeKey {
    PendingCodeUpgrade,
}

#[contractevent]
pub struct UpgradeProposed {
    pub plan: UpgradePlan,
}
#[contractevent]
pub struct UpgradeCancelled {
    pub wasm_hash: BytesN<32>,
}
#[contractevent]
pub struct UpgradeExecuted {
    pub previous_hash: BytesN<32>,
    pub wasm_hash: BytesN<32>,
}

pub fn pending(e: &Env) -> Option<UpgradePlan> {
    bump(e);
    e.storage().instance().get(&UpgradeKey::PendingCodeUpgrade)
}

fn current_hash(e: &Env) -> BytesN<32> {
    match e.current_contract_address().executable() {
        Some(Executable::Wasm(hash)) => hash,
        _ => soroban_sdk::panic_with_error!(e, Error::InvalidConfig),
    }
}

pub fn propose(e: &Env, authority: Address, wasm_hash: BytesN<32>, delay: u64) {
    authority.require_auth();
    require(e, pending(e).is_none(), Error::UpgradePending);
    require(
        e,
        wasm_hash != BytesN::from_array(e, &[0; 32]) && wasm_hash != current_hash(e),
        Error::InvalidConfig,
    );
    let plan = UpgradePlan {
        wasm_hash,
        ready_at: time_add(e, e.ledger().timestamp(), delay.max(CODE_DELAY)),
    };
    e.storage()
        .instance()
        .set(&UpgradeKey::PendingCodeUpgrade, &plan);
    UpgradeProposed { plan }.publish(e);
}

fn take(e: &Env) -> UpgradePlan {
    let plan = pending(e).unwrap_or_else(|| soroban_sdk::panic_with_error!(e, Error::NoUpgrade));
    e.storage()
        .instance()
        .remove(&UpgradeKey::PendingCodeUpgrade);
    plan
}

pub fn cancel(e: &Env, authority: Address) {
    authority.require_auth();
    UpgradeCancelled {
        wasm_hash: take(e).wasm_hash,
    }
    .publish(e);
}

pub fn execute(e: &Env, authority: Address, wasm_hash: BytesN<32>) {
    authority.require_auth();
    let plan = take(e);
    require(e, plan.wasm_hash == wasm_hash, Error::UpgradeMismatch);
    require(
        e,
        e.ledger().timestamp() >= plan.ready_at,
        Error::UpgradeNotReady,
    );
    let previous_hash = current_hash(e);
    // 미업로드 해시 등 호스트 실패 시 제안 삭제와 이벤트도 원자적으로 취소됨
    e.deployer()
        .update_current_contract(soroban_sdk::ContractExecutable::Wasm(wasm_hash.clone()));
    UpgradeExecuted {
        previous_hash,
        wasm_hash,
    }
    .publish(e);
}
