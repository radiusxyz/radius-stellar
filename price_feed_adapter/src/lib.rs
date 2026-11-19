#![no_std]
//! SEP-40 온체인 USD 피드 전용 NAV 조회. HTTP·수동 가격 입력·고정값 대체 기능은 없다.
use radius_repo_types::{bump, mul_div};
use soroban_sdk::{
    contract, contractclient, contracterror, contractimpl, contracttype, panic_with_error, Address,
    BytesN, Env, Executable, Symbol,
};
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FeedAsset {
    Stellar(Address),
    Other(Symbol),
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}
#[contractclient(name = "FeedClient")]
pub trait Feed {
    fn base(e: Env) -> FeedAsset;
    fn decimals(e: Env) -> u32;
    fn lastprice(e: Env, asset: FeedAsset) -> Option<PriceData>;
}
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedConfig {
    pub collateral: Address,
    pub feed: Address,
    pub feed_asset: FeedAsset,
    pub network_id: BytesN<32>,
    // 토큰 소수점과 다른 피드 가격 정밀도. USD 7자리로 정규화한다.
    pub decimals: u32,
    pub max_age: u64,
}
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidConfig = 1,
    FeedUnavailable = 2,
    InvalidPrice = 3,
    StalePrice = 4,
    FuturePrice = 5,
    FeedMismatch = 6,
}
#[contracttype]
#[derive(Clone)]
enum Key {
    Config,
}
fn check(e: &Env, ok: bool, err: Error) {
    if !ok {
        panic_with_error!(e, err);
    }
}
fn metadata(e: &Env, c: &FeedConfig) {
    check(
        e,
        e.ledger().network_id() == c.network_id,
        Error::FeedMismatch,
    );
    let feed = FeedClient::new(e, &c.feed);
    check(
        e,
        matches!(feed.try_base(), Ok(Ok(base)) if base == FeedAsset::Other(Symbol::new(e, "USD"))),
        Error::FeedMismatch,
    );
    check(
        e,
        matches!(feed.try_decimals(), Ok(Ok(n)) if n == c.decimals),
        Error::FeedMismatch,
    );
}
#[contract]
pub struct PriceFeedAdapter;
#[contractimpl]
impl PriceFeedAdapter {
    // 가격원·식별자·네트워크·최대 경과 시간은 배포 후 고정된다.
    pub fn __constructor(e: Env, config: FeedConfig) {
        check(
            &e,
            config.collateral.executable() == Some(Executable::StellarAsset)
                && matches!(config.feed.executable(), Some(Executable::Wasm(_)))
                && config.decimals <= 18
                && config.max_age > 0,
            Error::InvalidConfig,
        );
        metadata(&e, &config);
        e.storage().instance().set(&Key::Config, &config);
        bump(&e);
    }
    pub fn config(e: Env) -> FeedConfig {
        bump(&e);
        e.storage().instance().get(&Key::Config).unwrap()
    }
    pub fn collateral(e: Env) -> Address {
        Self::config(e).collateral
    }
    // USD/담보 1토큰, 7자리 정수. 값 없음·실패·오래된 시각을 모두 거부한다.
    pub fn get_price(e: Env) -> i128 {
        let c = Self::config(e.clone());
        metadata(&e, &c);
        let data = match FeedClient::new(&e, &c.feed).try_lastprice(&c.feed_asset) {
            Ok(Ok(Some(data))) => data,
            _ => panic_with_error!(&e, Error::FeedUnavailable),
        };
        check(
            &e,
            data.price > 0 && data.timestamp > 0,
            Error::InvalidPrice,
        );
        let now = e.ledger().timestamp();
        check(&e, data.timestamp <= now, Error::FuturePrice);
        check(&e, now - data.timestamp <= c.max_age, Error::StalePrice);
        let price = mul_div(&e, data.price, 10_000_000, 10i128.pow(c.decimals), false);
        check(&e, price > 0, Error::InvalidPrice);
        price
    }
}
#[cfg(test)]
mod test;
