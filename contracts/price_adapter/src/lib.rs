#![no_std]

// 고정 비율 또는 지정 오라클로 담보 가치를 계산한다. 배포 후 가격 모드·피드 매핑은 고정된다.
// 오라클 장애·오래된 가격을 고정 가격으로 대체하지 않고 실패시킨다.

use radius_repo_types::{
    bump, require, AssetKind, Error as RepoError, FactoryClient, LendingClient, TTL_EXTEND,
    TTL_THRESHOLD,
};
use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype,
    panic_with_error, token, Address, Bytes, BytesN, Env, Executable, String, Symbol, Vec, U256,
};

pub mod providers;
use providers::{read_source, validate_source, OracleBackend};

/// SEP-40 wire representation. Provider identifiers must be explicitly mapped.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OracleAsset {
    Stellar(Address),
    Other(Symbol),
    Band(Symbol),
    Dia(String),
    Chainlink(BytesN<32>),
    RedStone(String),
    Pyth(u32),
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}
#[contractclient(name = "OracleClient")]
pub trait Oracle {
    fn base(e: Env) -> OracleAsset;
    fn decimals(e: Env) -> u32;
    fn lastprice(e: Env, asset: OracleAsset) -> Option<PriceData>;
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedPrice {
    pub asset: Address,
    pub price: i128,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedBinding {
    pub asset: Address,
    pub feed_asset: OracleAsset,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PriceMode {
    /// All prices use the same quote currency and precision. Ratios cancel precision.
    Fixed(Vec<FixedPrice>),
    Oracle(OracleConfig),
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OracleConfig {
    pub backend: OracleBackend,
    pub network_id: BytesN<32>,
    pub feed: Address,
    pub base: OracleAsset,
    pub decimals: u32,
    pub max_age: u64,
    pub bindings: Vec<FeedBinding>,
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterConfig {
    pub factory: Address,
    pub mode: PriceMode,
}
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidConfig = 200,
    UnsupportedPrice = 201,
    MissingPrice = 202,
    InvalidPrice = 203,
    StalePrice = 204,
    FuturePrice = 205,
    FeedMismatch = 206,
    Arithmetic = 207,
    WrongNetwork = 208,
    InvalidUpdate = 209,
    Replay = 210,
}
#[contracttype]
#[derive(Clone)]
enum Key {
    Config,
    PythPrice(u32),
    PythTime(u32),
}
// 조건이 거짓이면 지정된 가격 어댑터 오류로 호출을 중단한다.
fn check(e: &Env, ok: bool, error: Error) {
    if !ok {
        panic_with_error!(e, error)
    }
}
// 배포 시 고정한 설정을 조회한다.
fn config(e: &Env) -> AdapterConfig {
    bump(e);
    e.storage().instance().get(&Key::Config).unwrap()
}
// 설정된 자산 가격을 찾는다. 오라클 모드에서는 네트워크와 가격 유효기간도 검사한다.
fn price(e: &Env, c: &AdapterConfig, asset: &Address) -> i128 {
    match &c.mode {
        PriceMode::Fixed(prices) => prices
            .iter()
            .find(|p| p.asset == *asset)
            .map(|p| p.price)
            .unwrap_or_else(|| panic_with_error!(e, Error::UnsupportedPrice)),
        PriceMode::Oracle(o) => {
            let binding = o
                .bindings
                .iter()
                .find(|p| p.asset == *asset)
                .unwrap_or_else(|| panic_with_error!(e, Error::UnsupportedPrice));
            check(
                e,
                e.ledger().network_id() == o.network_id,
                Error::WrongNetwork,
            );
            let p = read_source(e, o, &binding.feed_asset);
            validate_price(e, &p, o.max_age);
            p.price
        }
    }
}
// 가격·시각이 양수이고 미래가 아니며 max_age 이내인지 검사한다.
fn validate_price(e: &Env, p: &PriceData, max_age: u64) {
    check(e, p.price > 0 && p.timestamp > 0, Error::InvalidPrice);
    let now = e.ledger().timestamp();
    check(e, p.timestamp <= now, Error::FuturePrice);
    check(e, now - p.timestamp <= max_age, Error::StalePrice);
}
/// One final division prevents repeated rounding losses. Checked U256 arithmetic
/// fails closed for values outside the supported intermediate numeric range.
// 양쪽 가격과 토큰 소수 자릿수를 함께 반영하여 한 번의 최종 나눗셈으로 환산한다.
fn exchange(e: &Env, c: &AdapterConfig, from: &Address, to: &Address, amount: i128) -> i128 {
    let pf = price(e, c, from);
    let pt = price(e, c, to);
    let df = token::Client::new(e, from).decimals();
    let dt = token::Client::new(e, to).decimals();
    check(e, df <= 18 && dt <= 18, Error::InvalidConfig);
    let a = U256::from_u128(e, amount as u128);
    let numerator = a
        .checked_mul(&U256::from_u128(e, pf as u128))
        .and_then(|n| n.checked_mul(&U256::from_u128(e, 10u128.pow(dt))))
        .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic));
    let denominator = U256::from_u128(e, pt as u128)
        .checked_mul(&U256::from_u128(e, 10u128.pow(df)))
        .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic));
    numerator
        .div(&denominator)
        .to_u128()
        .and_then(|v| i128::try_from(v).ok())
        .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic))
}
#[contractevent]
pub struct PriceUpdated {
    pub feed_id: u32,
    pub price: i128,
    pub timestamp: u64,
}
#[contract]
pub struct PriceAdapter;
#[contractimpl]
impl PriceAdapter {
    // 가격 목록·자산 출처·중복·네트워크·피드 메타데이터를 검사하고 가격 정책을 고정한다.
    pub fn __constructor(e: Env, config: AdapterConfig) {
        match &config.mode {
            PriceMode::Fixed(prices) => {
                check(
                    &e,
                    !prices.is_empty() && prices.len() <= 16,
                    Error::InvalidConfig,
                );
                for (i, p) in prices.iter().enumerate() {
                    check(
                        &e,
                        p.price > 0 && p.asset.executable() == Some(Executable::StellarAsset),
                        Error::InvalidConfig,
                    );
                    for prior in prices.iter().take(i) {
                        check(&e, prior.asset != p.asset, Error::InvalidConfig);
                    }
                }
            }
            PriceMode::Oracle(o) => {
                check(
                    &e,
                    matches!(o.feed.executable(), Some(Executable::Wasm(_)))
                        && o.decimals <= 18
                        && o.max_age > 0
                        && !o.bindings.is_empty()
                        && o.bindings.len() <= 16,
                    Error::InvalidConfig,
                );
                for (i, p) in o.bindings.iter().enumerate() {
                    check(
                        &e,
                        p.asset.executable() == Some(Executable::StellarAsset),
                        Error::InvalidConfig,
                    );
                    for prior in o.bindings.iter().take(i) {
                        check(&e, prior.asset != p.asset, Error::InvalidConfig);
                    }
                }
                check(
                    &e,
                    e.ledger().network_id() == o.network_id,
                    Error::WrongNetwork,
                );
                validate_source(&e, o);
            }
        }
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    /// Permissionless submission, accepted only after the pinned Pyth verifier
    /// verifies and parses the signed update. Older per-feed timestamps cannot overwrite.
    // 누구나 Pyth 서명 payload를 제출할 수 있으나 고정 verifier의 검증을 통과해야 한다.
    // 채널·시각·유효기간을 검사하고 이전보다 새 데이터만 피드별 캐시에 저장한다.
    pub fn update_prices(e: Env, payload: Bytes) -> u32 {
        let c = config(&e);
        let o = match c.mode {
            PriceMode::Oracle(o) => o,
            _ => panic_with_error!(&e, Error::InvalidConfig),
        };
        check(
            &e,
            e.ledger().network_id() == o.network_id,
            Error::WrongNetwork,
        );
        let expected = match o.backend {
            OracleBackend::Pyth(channel) => channel,
            _ => panic_with_error!(&e, Error::InvalidConfig),
        };
        check(&e, payload.len() <= 65536, Error::InvalidUpdate);
        let update = pyth_lazer_stellar_sdk::PythLazerClient::new(&e, &o.feed)
            .verify_update(&payload)
            .unwrap_or_else(|_| panic_with_error!(&e, Error::InvalidUpdate));
        let channel = match update.channel {
            pyth_lazer_stellar_sdk::Channel::RealTime => 0,
            pyth_lazer_stellar_sdk::Channel::FixedRate50ms => 1,
            pyth_lazer_stellar_sdk::Channel::FixedRate200ms => 2,
            pyth_lazer_stellar_sdk::Channel::FixedRate1000ms => 3,
        };
        check(&e, channel == expected, Error::InvalidUpdate);
        let mut count = 0;
        let mut processed = Vec::new(&e);
        for binding in o.bindings.iter() {
            if let OracleAsset::Pyth(id) = binding.feed_asset {
                if processed.contains(&id) {
                    continue;
                }
                processed.push_back(id);
                if let Some(feed) = update.feeds.iter().find(|f| f.feed_id == id) {
                    let raw = feed
                        .price
                        .unwrap_or_else(|| panic_with_error!(&e, Error::InvalidUpdate));
                    let exp = feed
                        .exponent
                        .unwrap_or_else(|| panic_with_error!(&e, Error::InvalidUpdate))
                        as i32;
                    let micros = feed
                        .feed_update_timestamp
                        .unwrap_or_else(|| panic_with_error!(&e, Error::InvalidUpdate));
                    check(
                        &e,
                        micros <= e.ledger().timestamp().saturating_mul(1_000_000),
                        Error::FuturePrice,
                    );
                    let scaled = providers::normalize_pyth(&e, raw, exp, o.decimals);
                    let p = PriceData {
                        price: scaled,
                        timestamp: micros / 1_000_000,
                    };
                    validate_price(&e, &p, o.max_age);
                    let old: u64 = e
                        .storage()
                        .persistent()
                        .get(&Key::PythTime(id))
                        .unwrap_or(0);
                    // 같거나 과거인 피드 시각은 재전송으로 거부한다. 검증된 최신 가격을 오래된 값으로 덮어쓰지 않는다.
                    check(&e, micros > old, Error::Replay);
                    e.storage().persistent().set(&Key::PythPrice(id), &p);
                    e.storage().persistent().set(&Key::PythTime(id), &micros);
                    e.storage().persistent().extend_ttl(
                        &Key::PythPrice(id),
                        TTL_THRESHOLD,
                        TTL_EXTEND,
                    );
                    e.storage().persistent().extend_ttl(
                        &Key::PythTime(id),
                        TTL_THRESHOLD,
                        TTL_EXTEND,
                    );
                    PriceUpdated {
                        feed_id: id,
                        price: p.price,
                        timestamp: p.timestamp,
                    }
                    .publish(&e);
                    count += 1;
                }
            }
        }
        check(&e, count > 0, Error::InvalidUpdate);
        count
    }
    // 배포 시 고정한 설정을 조회한다.
    pub fn config(e: Env) -> AdapterConfig {
        config(&e)
    }
    // 담보 수량을 현금 자산의 최소 단위로 환산한다. 지분은 기초 현금으로 먼저 환산한다.
    // 기초 SAC와 현금 SAC의 소수 자릿수는 모두 7자리임
    pub fn base_ratio(e: Env, asset: Address, cash: Address) -> (i128, i128) {
        let c = config(&e);
        check(
            &e,
            asset.executable() == Some(Executable::StellarAsset)
                && cash.executable() == Some(Executable::StellarAsset),
            Error::InvalidConfig,
        );
        let from = price(&e, &c, &asset);
        let to = if asset == cash {
            from
        } else {
            price(&e, &c, &cash)
        };
        (from, to)
    }

    pub fn quote(e: Env, asset: Address, cash: Address, amount: i128) -> i128 {
        require(
            &e,
            amount >= 0 && cash.executable() == Some(Executable::StellarAsset),
            RepoError::InvalidAmount,
        );
        let c = config(&e);
        let cfg = FactoryClient::new(&e, &c.factory)
            .asset_config(&asset)
            .unwrap_or_else(|| panic_with_error!(&e, RepoError::UnsupportedAsset));
        match cfg.kind {
            AssetKind::BaseSac => exchange(&e, &c, &asset, &cash, amount),
            AssetKind::LendingShare => {
                let l = LendingClient::new(&e, &asset);
                exchange(
                    &e,
                    &c,
                    &l.query_asset(),
                    &cash,
                    l.convert_to_assets(&amount),
                )
            }
        }
    }
    // 현금 가치에 대응하는 담보 수량을 내림 계산한다. 지분도 같은 가치 상한을 검사한다.
    pub fn amount_for_value(e: Env, asset: Address, cash: Address, value: i128) -> i128 {
        require(
            &e,
            value >= 0 && cash.executable() == Some(Executable::StellarAsset),
            RepoError::InvalidAmount,
        );
        let c = config(&e);
        let cfg = FactoryClient::new(&e, &c.factory)
            .asset_config(&asset)
            .unwrap_or_else(|| panic_with_error!(&e, RepoError::UnsupportedAsset));
        match cfg.kind {
            AssetKind::BaseSac => exchange(&e, &c, &cash, &asset, value),
            AssetKind::LendingShare => {
                let l = LendingClient::new(&e, &asset);
                let underlying = l.query_asset();
                let target = exchange(&e, &c, &cash, &underlying, value);
                let shares = l.convert_to_shares(&target);
                require(
                    &e,
                    Self::quote(e.clone(), asset, cash, shares) <= value,
                    RepoError::InvalidAmount,
                );
                shares
            }
        }
    }
}

#[cfg(test)]
mod test;
