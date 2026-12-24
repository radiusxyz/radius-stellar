use super::*;
use soroban_sdk::panic_with_error;

/// 신규 시장에 사용할 두 코드만 묶어서 변경함. Factory 자체에는 코드 교체 경로가 없음
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketCode {
    pub version: u32,
    pub market_hash: BytesN<32>,
    pub vault_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketCodeProposal {
    pub code: MarketCode,
    pub ready_at: u64,
}

#[contractevent]
pub struct MarketCodeProposed {
    pub proposal: MarketCodeProposal,
}
#[contractevent]
pub struct MarketCodeCancelled {
    pub code: MarketCode,
}
#[contractevent]
pub struct MarketCodeActivated {
    pub code: MarketCode,
}

fn validate(e: &Env, code: &MarketCode) {
    let zero = BytesN::from_array(e, &[0; 32]);
    require(
        e,
        code.market_hash != zero && code.vault_hash != zero && code.market_hash != code.vault_hash,
        Error::InvalidConfig,
    );
}

pub(super) fn activate(e: &Env, code: MarketCode) {
    validate(e, &code);
    e.storage().instance().set(&Key::ActiveCode, &code);
    MarketCodeActivated { code }.publish(e);
}

#[contractimpl]
impl MarketFactory {
    pub fn code_admin(e: Env) -> Address {
        addr(&e, Key::CodeAdmin)
    }
    pub fn active_code(e: Env) -> MarketCode {
        bump(&e);
        e.storage().instance().get(&Key::ActiveCode).unwrap()
    }
    pub fn pending_code(e: Env) -> Option<MarketCodeProposal> {
        bump(&e);
        e.storage().instance().get(&Key::PendingCode)
    }
    pub fn propose_code(e: Env, code: MarketCode) {
        Self::code_admin(e.clone()).require_auth();
        require(
            &e,
            Self::pending_code(e.clone()).is_none(),
            Error::UpgradePending,
        );
        validate(&e, &code);
        let old = Self::active_code(e.clone());
        require(
            &e,
            old.version.checked_add(1) == Some(code.version)
                && (old.market_hash != code.market_hash || old.vault_hash != code.vault_hash)
                && old.market_hash != code.vault_hash
                && old.vault_hash != code.market_hash,
            Error::InvalidConfig,
        );
        let proposal = MarketCodeProposal {
            code,
            ready_at: time_add(&e, e.ledger().timestamp(), upgrade::CODE_DELAY),
        };
        e.storage().instance().set(&Key::PendingCode, &proposal);
        MarketCodeProposed { proposal }.publish(&e);
    }
    pub fn cancel_code(e: Env) {
        Self::code_admin(e.clone()).require_auth();
        let proposal = Self::pending_code(e.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NoUpgrade));
        e.storage().instance().remove(&Key::PendingCode);
        MarketCodeCancelled {
            code: proposal.code,
        }
        .publish(&e);
    }
    // 서명에 버전과 해시 두 개를 모두 포함해 다른 제안의 실행을 막음
    pub fn activate_code(e: Env, code: MarketCode) {
        Self::code_admin(e.clone()).require_auth();
        let proposal = Self::pending_code(e.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NoUpgrade));
        require(&e, code == proposal.code, Error::UpgradeMismatch);
        require(
            &e,
            e.ledger().timestamp() >= proposal.ready_at,
            Error::UpgradeNotReady,
        );
        e.storage().instance().remove(&Key::PendingCode);
        activate(&e, code);
    }
    pub fn market_code(e: Env, market: Address) -> Option<MarketCode> {
        bump(&e);
        let key = Key::DeployedCode(market);
        let code = e.storage().persistent().get(&key);
        if code.is_some() {
            e.storage()
                .persistent()
                .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND);
        }
        code
    }
}
