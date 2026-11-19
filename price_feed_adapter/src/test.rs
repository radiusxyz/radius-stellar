use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Symbol,
};
#[contract]
struct FeedMock;
#[contractimpl]
impl FeedMock {
    pub fn base(e: Env) -> FeedAsset {
        FeedAsset::Other(
            e.storage()
                .instance()
                .get(&0u32)
                .unwrap_or(Symbol::new(&e, "USD")),
        )
    }
    pub fn decimals(e: Env) -> u32 {
        e.storage().instance().get(&1u32).unwrap_or(8)
    }
    pub fn lastprice(e: Env, _asset: FeedAsset) -> Option<PriceData> {
        e.storage().instance().get(&2u32)
    }
    pub fn set(e: Env, price: i128, timestamp: u64) {
        e.storage()
            .instance()
            .set(&2u32, &PriceData { price, timestamp });
    }
    pub fn metadata(e: Env, base: Symbol, decimals: u32) {
        e.storage().instance().set(&0u32, &base);
        e.storage().instance().set(&1u32, &decimals);
    }
}
fn setup() -> (Env, Address, Address) {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(1000);
    let asset = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let feed = e.register(FeedMock, ());
    let adapter = e.register(
        PriceFeedAdapter,
        (FeedConfig {
            collateral: asset.clone(),
            feed: feed.clone(),
            feed_asset: FeedAsset::Stellar(asset),
            network_id: e.ledger().network_id(),
            decimals: 8,
            max_age: 60,
        },),
    );
    (e, feed, adapter)
}
// 관측 시각 경계와 USD 소수점 정규화를 검사한다. 임계값과 같은 경과 시간은 허용한다.
#[test]
fn normalized_price_and_freshness_boundary() {
    let (e, feed, adapter) = setup();
    let f = FeedMockClient::new(&e, &feed);
    let c = PriceFeedAdapterClient::new(&e, &adapter);
    f.set(&95_000_009, &940);
    assert_eq!(c.get_price(), 9_500_000);
    e.ledger().set_timestamp(1001);
    assert_eq!(c.try_get_price(), Err(Ok(Error::StalePrice.into())));
}
// 누락·0·음수·시각 누락·미래 시각·오래된 값을 모두 거부한다.
#[test]
fn invalid_observations_fail_closed() {
    let (e, feed, adapter) = setup();
    let f = FeedMockClient::new(&e, &feed);
    let c = PriceFeedAdapterClient::new(&e, &adapter);
    assert!(c.try_get_price().is_err());
    for (price, time) in [
        (0, 1000),
        (-1, 1000),
        (100_000_000, 0),
        (100_000_000, 1001),
        (100_000_000, 939),
        (1, 1000),
    ] {
        f.set(&price, &time);
        assert!(c.try_get_price().is_err());
    }
}
// 공급자가 기준 통화·정밀도를 바꿔도 이전 설정으로 가격을 오인하지 않는다.
#[test]
fn feed_metadata_and_network_must_match() {
    let (e, feed, adapter) = setup();
    let f = FeedMockClient::new(&e, &feed);
    let c = PriceFeedAdapterClient::new(&e, &adapter);
    f.set(&100_000_000, &1000);
    f.metadata(&Symbol::new(&e, "EUR"), &8);
    assert!(c.try_get_price().is_err());
    f.metadata(&Symbol::new(&e, "USD"), &7);
    assert!(c.try_get_price().is_err());
    f.metadata(&Symbol::new(&e, "USD"), &8);
    e.ledger().with_mut(|l| l.network_id = [7; 32]);
    assert!(c.try_get_price().is_err());
}
