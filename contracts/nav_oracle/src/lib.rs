#![no_std]
//! 고정 주소에서 승인된 NAV 가격원을 선택한다. 가격 직접 입력 기능은 없다.
//! PriceFeedAdapter → NavOracle 배포 후 ProtocolConfig의 NavPolicy.adapter에 Oracle을 지정한다.
//! 이후 생성된 Market/LV는 같은 Oracle 주소로 활성 가격원을 조회한다.
//! 기존 Adapter 직접 참조 마켓은 소급 변경되지 않으므로 새 배포가 필요하다.
use radius_repo_types::upgrade::{self, UpgradePlan};
use radius_repo_types::{bump, NavClient, TTL_EXTEND, TTL_THRESHOLD};
use soroban_sdk::BytesN;
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, Address,
    Env, Executable,
};

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum NavOracleError {
    InvalidSource = 1,
    InvalidDelay = 2,
    InvalidPrice = 3,
    AlreadyApproved = 4,
    AlreadyProposed = 5,
    NotProposed = 6,
    NotReady = 7,
    NotApproved = 8,
    SourceActive = 9,
    RenounceDisabled = 10,
    NoPendingOwner = 11,
    Overflow = 12,
}
pub type Error = NavOracleError;
#[contracttype]
#[derive(Clone)]
enum Key {
    Owner,
    PendingOwner,
    Collateral,
    Delay,
    Active,
    Source(Address),
}
#[contracttype]
#[derive(Clone)]
enum SourceStatus {
    Proposed(u64),
    Approved,
}

#[contractevent]
pub struct SourceProposed {
    #[topic]
    pub source: Address,
    pub ready_at: u64,
}
#[contractevent]
pub struct SourceApproved {
    #[topic]
    pub source: Address,
}
#[contractevent]
pub struct SourceRemoved {
    #[topic]
    pub source: Address,
}
#[contractevent]
pub struct ActiveSourceSet {
    #[topic]
    pub source: Address,
}
#[contractevent]
pub struct OwnershipTransferStarted {
    pub owner: Address,
    pub pending_owner: Option<Address>,
}
#[contractevent]
pub struct OwnershipTransferred {
    pub previous_owner: Address,
    pub owner: Address,
}

fn check(e: &Env, ok: bool, error: Error) {
    if !ok {
        panic_with_error!(e, error);
    }
}
fn admin(e: &Env) {
    NavOracle::owner(e.clone()).require_auth();
}
fn source_status(e: &Env, source: &Address) -> Option<SourceStatus> {
    bump(e);
    let key = Key::Source(source.clone());
    let value = e.storage().persistent().get(&key);
    if value.is_some() {
        e.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
    }
    value
}
fn store_source(e: &Env, source: &Address, status: SourceStatus) {
    let key = Key::Source(source.clone());
    e.storage().persistent().set(&key, &status);
    e.storage()
        .persistent()
        .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
}
fn validate_source(e: &Env, source: &Address, collateral: &Address) {
    check(
        e,
        *source != e.current_contract_address()
            && matches!(source.executable(), Some(Executable::Wasm(_))),
        Error::InvalidSource,
    );
    // Stellar는 담보별 Oracle을 재사용하므로 다른 담보의 피드가 연결되는 것도 막는다.
    check(
        e,
        matches!(NavClient::new(e, source).try_collateral(), Ok(Ok(asset)) if asset == *collateral),
        Error::InvalidSource,
    );
}
#[contract]
pub struct NavOracle;
#[contractimpl]
impl NavOracle {
    // 초기 가격원은 승인·활성화하되 가격 최신성을 요구하지 않는다(repo-market bootstrap 정책).
    pub fn __constructor(
        e: Env,
        owner: Address,
        collateral: Address,
        initial_source: Address,
        source_delay: u64,
    ) {
        check(&e, source_delay > 0, Error::InvalidDelay);
        check(
            &e,
            collateral.executable() == Some(Executable::StellarAsset),
            Error::InvalidSource,
        );
        validate_source(&e, &initial_source, &collateral);
        e.storage().instance().set(&Key::Owner, &owner);
        e.storage().instance().set(&Key::Collateral, &collateral);
        e.storage().instance().set(&Key::Delay, &source_delay);
        e.storage().instance().set(&Key::Active, &initial_source);
        store_source(&e, &initial_source, SourceStatus::Approved);
        bump(&e);
        SourceApproved {
            source: initial_source.clone(),
        }
        .publish(&e);
        ActiveSourceSet {
            source: initial_source,
        }
        .publish(&e);
    }
    pub fn pending_upgrade(e: Env) -> Option<UpgradePlan> {
        upgrade::pending(&e)
    }
    pub fn propose_upgrade(e: Env, wasm_hash: BytesN<32>) {
        upgrade::propose(
            &e,
            Self::owner(e.clone()),
            wasm_hash,
            Self::source_delay(e.clone()),
        );
    }
    pub fn cancel_upgrade(e: Env) {
        upgrade::cancel(&e, Self::owner(e.clone()));
    }
    pub fn execute_upgrade(e: Env, wasm_hash: BytesN<32>) {
        upgrade::execute(&e, Self::owner(e.clone()), wasm_hash);
    }
    pub fn owner(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::Owner).unwrap()
    }
    pub fn pending_owner(e: Env) -> Option<Address> {
        bump(&e);
        e.storage().instance().get(&Key::PendingOwner)
    }
    pub fn collateral(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::Collateral).unwrap()
    }
    pub fn source_delay(e: Env) -> u64 {
        bump(&e);
        e.storage().instance().get(&Key::Delay).unwrap()
    }
    pub fn active_source(e: Env) -> Address {
        bump(&e);
        e.storage().instance().get(&Key::Active).unwrap()
    }
    pub fn is_approved(e: Env, source: Address) -> bool {
        matches!(source_status(&e, &source), Some(SourceStatus::Approved))
    }
    pub fn proposed_ready_at(e: Env, source: Address) -> Option<u64> {
        match source_status(&e, &source) {
            Some(SourceStatus::Proposed(at)) => Some(at),
            _ => None,
        }
    }
    pub fn get_price(e: Env) -> i128 {
        let source = Self::active_source(e.clone());
        // 활성 승인 키도 유지한다. 보관 누락을 신규 승인이나 임의의 가격으로 대체하지 않는다.
        check(
            &e,
            Self::is_approved(e.clone(), source.clone()),
            Error::NotApproved,
        );
        let price = NavClient::new(&e, &source).get_price();
        check(&e, price > 0, Error::InvalidPrice);
        price
    }
    pub fn is_above_floor(e: Env, floor: i128) -> bool {
        let source = Self::active_source(e.clone());
        Self::is_approved(e.clone(), source.clone())
            && matches!(NavClient::new(&e, &source).try_get_price(), Ok(Ok(price)) if price > 0 && price >= floor)
    }
    pub fn propose_source(e: Env, source: Address) {
        admin(&e);
        validate_source(&e, &source, &Self::collateral(e.clone()));
        match source_status(&e, &source) {
            Some(SourceStatus::Approved) => panic_with_error!(&e, Error::AlreadyApproved),
            Some(SourceStatus::Proposed(_)) => panic_with_error!(&e, Error::AlreadyProposed),
            None => (),
        }
        check(
            &e,
            matches!(NavClient::new(&e, &source).try_get_price(), Ok(Ok(price)) if price > 0),
            Error::InvalidPrice,
        );
        let ready_at = e
            .ledger()
            .timestamp()
            .checked_add(Self::source_delay(e.clone()))
            .unwrap_or_else(|| panic_with_error!(&e, Error::Overflow));
        store_source(&e, &source, SourceStatus::Proposed(ready_at));
        SourceProposed { source, ready_at }.publish(&e);
    }
    pub fn approve_source(e: Env, source: Address) {
        admin(&e);
        let ready_at = Self::proposed_ready_at(e.clone(), source.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NotProposed));
        check(&e, e.ledger().timestamp() >= ready_at, Error::NotReady);
        store_source(&e, &source, SourceStatus::Approved);
        SourceApproved { source }.publish(&e);
    }
    pub fn set_active_source(e: Env, source: Address) {
        admin(&e);
        check(
            &e,
            Self::is_approved(e.clone(), source.clone()),
            Error::NotApproved,
        );
        // 승인된 가격원 전환에는 대기·가격 재검사가 없다. 조회 시 최신성을 검증한다.
        e.storage().instance().set(&Key::Active, &source);
        ActiveSourceSet { source }.publish(&e);
    }
    pub fn remove_source(e: Env, source: Address) {
        admin(&e);
        check(
            &e,
            source != Self::active_source(e.clone()),
            Error::SourceActive,
        );
        check(&e, source_status(&e, &source).is_some(), Error::NotApproved);
        e.storage()
            .persistent()
            .remove(&Key::Source(source.clone()));
        SourceRemoved { source }.publish(&e);
    }
    // None은 소유권 이전 제안 취소이며, 현재 소유권 포기는 아니다.
    pub fn transfer_ownership(e: Env, new_owner: Option<Address>) {
        admin(&e);
        match &new_owner {
            Some(owner) => e.storage().instance().set(&Key::PendingOwner, owner),
            None => e.storage().instance().remove(&Key::PendingOwner),
        }
        OwnershipTransferStarted {
            owner: Self::owner(e.clone()),
            pending_owner: new_owner,
        }
        .publish(&e);
    }
    pub fn accept_ownership(e: Env) {
        let next = Self::pending_owner(e.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NoPendingOwner));
        // 새 소유자는 이전 소유자의 코드 제안을 승계하지 않음
        if upgrade::pending(&e).is_some() {
            upgrade::cancel(&e, next.clone());
        } else {
            next.require_auth();
        }
        let previous_owner = Self::owner(e.clone());
        e.storage().instance().set(&Key::Owner, &next);
        e.storage().instance().remove(&Key::PendingOwner);
        OwnershipTransferred {
            previous_owner,
            owner: next,
        }
        .publish(&e);
    }
    pub fn renounce_ownership(e: Env) {
        admin(&e);
        panic_with_error!(&e, Error::RenounceDisabled);
    }
    // Keeper는 알고 있는 가격원 목록을 넘겨 비활성 승인·제안 키도 유지한다.
    pub fn keep_alive(e: Env, sources: soroban_sdk::Vec<Address>) {
        bump(&e);
        source_status(&e, &Self::active_source(e.clone()));
        for source in sources {
            source_status(&e, &source);
        }
    }
}
#[cfg(test)]
mod test;
