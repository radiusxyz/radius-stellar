#![no_std]

use radius_repo_types::{
    bump, LendingClient, MarketClient, MarketRecord, RegisteredMarket, TTL_EXTEND, TTL_THRESHOLD,
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, Address,
    Env, Executable, Vec,
};

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// 주소·연결·기간이 올바르지 않다.
    InvalidConfig = 1,
    /// 최초 승인을 이미 사용했다.
    AlreadyBootstrapped = 2,
    /// 이미 승인되었거나 제안된 Factory다.
    AlreadyFactory = 3,
    /// 승인 제안이 없다.
    NotProposed = 4,
    /// 승인 대기 시간이 지나지 않았다.
    DelayNotElapsed = 5,
    /// 승인되지 않은 Factory다.
    NotFactory = 6,
    /// 이미 등록된 마켓 또는 LV다.
    AlreadyRegistered = 7,
    /// 하위 마켓이 등록되지 않았다.
    UnknownMarket = 8,
    /// 시간·단계·목록 인덱스가 범위를 벗어났다.
    Overflow = 9,
}
#[contracttype]
#[derive(Clone)]
enum Key {
    Admin,
    Delay,
    Bootstrapped,
    Factory(Address),
    Proposal(Address),
    Market(Address),
    Share(Address),
    Count,
    Index(u32),
}
#[contractevent]
pub struct FactoryStatus {
    pub factory: Address,
    pub approved: bool,
}
#[contractevent]
pub struct FactoryProposal {
    pub factory: Address,
    pub ready_at: u64,
}
#[contractevent]
pub struct MarketRegistered {
    pub market: Address,
    pub factory: Address,
    pub lending_vault: Address,
    pub depth: u32,
}
fn check(e: &Env, ok: bool, err: Error) {
    if !ok {
        panic_with_error!(e, err);
    }
}
fn admin(e: &Env) {
    bump(e);
    e.storage()
        .instance()
        .get::<_, Address>(&Key::Admin)
        .unwrap()
        .require_auth();
}
fn read<T: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(e: &Env, k: &Key) -> Option<T> {
    bump(e);
    if e.storage().persistent().has(k) {
        e.storage()
            .persistent()
            .extend_ttl(k, TTL_THRESHOLD, TTL_EXTEND);
    }
    e.storage().persistent().get(k)
}
fn write<T: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(e: &Env, k: &Key, value: &T) {
    e.storage().persistent().set(k, value);
    e.storage()
        .persistent()
        .extend_ttl(k, TTL_THRESHOLD, TTL_EXTEND);
}
fn add_factory(e: &Env, factory: &Address) {
    check(
        e,
        matches!(factory.executable(), Some(Executable::Wasm(_))),
        Error::InvalidConfig,
    );
    check(
        e,
        !MarketRegistry::is_factory(e.clone(), factory.clone()),
        Error::AlreadyFactory,
    );
    write(e, &Key::Factory(factory.clone()), &true);
    e.storage()
        .persistent()
        .remove(&Key::Proposal(factory.clone()));
    e.storage().instance().set(&Key::Bootstrapped, &true);
    FactoryStatus {
        factory: factory.clone(),
        approved: true,
    }
    .publish(e);
}
#[contract]
pub struct MarketRegistry;
#[contractimpl]
impl MarketRegistry {
    // Registry를 먼저 배포한 뒤 실제 배포된 Factory 주소를 승인한다.
    pub fn __constructor(e: Env, admin_address: Address, factory_delay: u64) {
        admin_address.require_auth();
        check(&e, factory_delay > 0, Error::InvalidConfig);
        e.storage().instance().set(&Key::Admin, &admin_address);
        e.storage().instance().set(&Key::Delay, &factory_delay);
        e.storage().instance().set(&Key::Bootstrapped, &false);
        e.storage().instance().set(&Key::Count, &0u32);
        bump(&e);
    }
    pub fn factory_delay(e: Env) -> u64 {
        bump(&e);
        e.storage().instance().get(&Key::Delay).unwrap()
    }
    pub fn is_factory(e: Env, factory: Address) -> bool {
        read(&e, &Key::Factory(factory)).unwrap_or(false)
    }
    pub fn proposed_ready_at(e: Env, factory: Address) -> Option<u64> {
        read(&e, &Key::Proposal(factory))
    }
    // 최초 1회만 대기 없이 승인한다. 취소 후에는 재사용할 수 없다.
    pub fn bootstrap_factory(e: Env, factory: Address) {
        admin(&e);
        check(
            &e,
            !e.storage()
                .instance()
                .get::<_, bool>(&Key::Bootstrapped)
                .unwrap(),
            Error::AlreadyBootstrapped,
        );
        add_factory(&e, &factory);
    }
    pub fn propose_factory(e: Env, factory: Address) {
        admin(&e);
        check(
            &e,
            matches!(factory.executable(), Some(Executable::Wasm(_))),
            Error::InvalidConfig,
        );
        check(
            &e,
            !Self::is_factory(e.clone(), factory.clone())
                && Self::proposed_ready_at(e.clone(), factory.clone()).is_none(),
            Error::AlreadyFactory,
        );
        let ready = e
            .ledger()
            .timestamp()
            .checked_add(Self::factory_delay(e.clone()))
            .unwrap_or_else(|| panic_with_error!(&e, Error::Overflow));
        write(&e, &Key::Proposal(factory.clone()), &ready);
        FactoryProposal {
            factory,
            ready_at: ready,
        }
        .publish(&e);
    }
    pub fn cancel_factory_proposal(e: Env, factory: Address) {
        admin(&e);
        check(
            &e,
            Self::proposed_ready_at(e.clone(), factory.clone()).is_some(),
            Error::NotProposed,
        );
        e.storage()
            .persistent()
            .remove(&Key::Proposal(factory.clone()));
        FactoryProposal {
            factory,
            ready_at: 0,
        }
        .publish(&e);
    }
    pub fn accept_factory(e: Env, factory: Address) {
        admin(&e);
        let ready = Self::proposed_ready_at(e.clone(), factory.clone())
            .unwrap_or_else(|| panic_with_error!(&e, Error::NotProposed));
        check(&e, e.ledger().timestamp() >= ready, Error::DelayNotElapsed);
        add_factory(&e, &factory);
    }
    // 신규 등록만 중단한다. 이미 등록된 마켓과 상환·환매 경로는 유지한다.
    pub fn revoke_factory(e: Env, factory: Address) {
        admin(&e);
        check(
            &e,
            Self::is_factory(e.clone(), factory.clone()),
            Error::NotFactory,
        );
        write(&e, &Key::Factory(factory.clone()), &false);
        FactoryStatus {
            factory,
            approved: false,
        }
        .publish(&e);
    }
    // Factory 직접 호출 권한과 현재 승인을 재확인하고 배포된 계약의 정보를 읽는다.
    pub fn register(e: Env, factory: Address, market: Address) {
        factory.require_auth();
        check(
            &e,
            Self::is_factory(e.clone(), factory.clone()),
            Error::NotFactory,
        );
        check(
            &e,
            Self::record(e.clone(), market.clone()).is_none(),
            Error::AlreadyRegistered,
        );
        let c = MarketClient::new(&e, &market).config();
        check(
            &e,
            c.market_factory == factory && c.params.valid_ltv(),
            Error::InvalidConfig,
        );
        let lv = LendingClient::new(&e, &c.lending_vault);
        // 지분 평가용 금리·일수·수수료도 Market의 불변 조건과 같아야 한다.
        let terms = lv.terms();
        check(
            &e,
            lv.market() == market
                && lv.query_asset() == c.params.asset
                && lv.maturity() == c.params.maturity
                && lv.lender() == c.params.lender
                && terms.apr == c.params.apr
                && terms.year_basis_days == c.params.year_basis_days
                && terms.fee_bps == c.protocol_policy.fee_bps,
            Error::InvalidConfig,
        );
        check(
            &e,
            Self::share_market(e.clone(), c.lending_vault.clone()).is_none(),
            Error::AlreadyRegistered,
        );
        let depth = match &c.params.collateral_market {
            None => {
                check(
                    &e,
                    c.params.collateral.executable() == Some(Executable::StellarAsset),
                    Error::InvalidConfig,
                );
                1
            }
            Some(lower) => {
                let r = Self::record(e.clone(), lower.clone())
                    .unwrap_or_else(|| panic_with_error!(&e, Error::UnknownMarket));
                check(
                    &e,
                    r.info.lending_vault == c.params.collateral,
                    Error::InvalidConfig,
                );
                // 등록 단계에서도 하위 시장의 거래 조건을 재검사한다.
                let lower_config = MarketClient::new(&e, lower).config();
                check(
                    &e,
                    lv.nav_policy() == LendingClient::new(&e, &r.info.lending_vault).nav_policy()
                        && c.router == lower_config.router
                        && c.params.asset == lower_config.params.asset
                        && c.params.maturity == lower_config.params.maturity
                        && c.params.borrow_ltv > 0
                        && c.params.borrow_ltv < lower_config.params.borrow_ltv,
                    Error::InvalidConfig,
                );
                // 공식 하위 LV를 담보로 연결하므로 기초 담보 출처는 해당 체인에서 상속한다.
                r.info
                    .depth
                    .checked_add(1)
                    .unwrap_or_else(|| panic_with_error!(&e, Error::Overflow))
            }
        };
        check(&e, c.depth == depth, Error::InvalidConfig);
        let info = MarketRecord {
            lending_vault: c.lending_vault.clone(),
            collateral: c.params.collateral,
            cash: c.params.asset,
            depth,
            maturity: c.params.maturity,
        };
        let record = RegisteredMarket {
            info,
            factory: factory.clone(),
            collateral_market: c.params.collateral_market,
        };
        let count = Self::market_count(e.clone());
        let next = count
            .checked_add(1)
            .unwrap_or_else(|| panic_with_error!(&e, Error::Overflow));
        write(&e, &Key::Market(market.clone()), &record);
        write(&e, &Key::Share(c.lending_vault.clone()), &market);
        write(&e, &Key::Index(count), &market);
        e.storage().instance().set(&Key::Count, &next);
        MarketRegistered {
            market,
            factory,
            lending_vault: c.lending_vault,
            depth,
        }
        .publish(&e);
    }
    pub fn record(e: Env, market: Address) -> Option<RegisteredMarket> {
        read(&e, &Key::Market(market))
    }
    pub fn is_market(e: Env, market: Address) -> bool {
        Self::record(e, market).is_some()
    }
    pub fn market_info(e: Env, market: Address) -> Option<MarketRecord> {
        Self::record(e, market).map(|r| r.info)
    }
    pub fn share_market(e: Env, share: Address) -> Option<Address> {
        read(&e, &Key::Share(share))
    }
    pub fn market_count(e: Env) -> u32 {
        bump(&e);
        e.storage().instance().get(&Key::Count).unwrap()
    }
    pub fn market_at(e: Env, index: u32) -> Option<Address> {
        read(&e, &Key::Index(index))
    }
    // 호출 자원 제한을 위해 페이지당 최대 100개를 반환한다.
    pub fn markets_slice(e: Env, offset: u32, limit: u32) -> Vec<Address> {
        let mut result = Vec::new(&e);
        let end = offset
            .saturating_add(limit.min(100))
            .min(Self::market_count(e.clone()));
        for i in offset..end {
            result.push_back(Self::market_at(e.clone(), i).unwrap());
        }
        result
    }
    // Keeper가 알려진 키를 갱신한다. 주기 실행·비용 지급은 외부 운영이 필요하다.
    pub fn keep_alive(e: Env, factory: Address, market: Address) {
        Self::is_factory(e.clone(), factory.clone());
        Self::proposed_ready_at(e.clone(), factory);
        if let Some(r) = Self::record(e.clone(), market) {
            Self::share_market(e, r.info.lending_vault);
        }
    }
}
#[cfg(test)]
mod test;
