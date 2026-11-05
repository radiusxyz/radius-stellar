// 로컬 SDK 테스트: 각 사례는 별도 테스트 원장에서 조건을 구성하고 assert로 결과를 검사한다.
// MockAuth는 호출 권한을 모의하므로 실제 지갑 서명이나 공개 네트워크 검증을 대신하지 않는다.
// 공급자 컨트랙트는 로컬 대역이다. 이 파일의 통과가 실제 서비스의 자산 지원을 의미하지 않는다.
//! Provider ABIs are exercised locally. These mocks are not deployed providers.
use super::*;
use radius_price_adapter::{providers::*, FeedBinding, OracleAsset, OracleConfig};
use soroban_sdk::{contract, contractimpl, vec, Bytes, BytesN, String, Symbol, I256, U256};

#[contract]
struct ProvidersMock;
#[contractimpl]
impl ProvidersMock {
    pub fn get_ref_data(e: Env, symbols: Vec<Symbol>) -> Vec<BandData> {
        let s = symbols.get(0).unwrap();
        vec![
            &e,
            BandData {
                rate: if s == Symbol::new(&e, "COL") {
                    2_000_000_000
                } else {
                    1_000_000_000
                },
                resolve_time: 1000,
                request_id: 1,
            },
        ]
    }
    pub fn read_oracle_value(e: Env, key: String) -> DiaValue {
        DiaValue(
            if key == String::from_str(&e, "COL/USD") {
                200_000_000
            } else {
                100_000_000
            },
            1000,
        )
    }
    pub fn latest_round(e: Env, data_id: BytesN<32>, decimals: u32) -> ChainlinkRound {
        assert_eq!(decimals, 18);
        let id = data_id.to_array();
        ChainlinkRound {
            answer: I256::from_i128(
                &e,
                if id[0] == 1 {
                    2_000_000_000_000_000_000
                } else {
                    1_000_000_000_000_000_000
                },
            ),
            round_id: 1,
            timestamp: 1000,
        }
    }
    pub fn read_price_data_for_feed(e: Env, id: String) -> RedStoneData {
        RedStoneData {
            price: U256::from_u128(
                &e,
                if id == String::from_str(&e, "COL") {
                    200_000_000
                } else {
                    100_000_000
                },
            ),
            package_timestamp: 1_000_000,
            write_timestamp: 1_000_001,
        }
    }
}
fn provider_config(f: &F, backend: OracleBackend) -> AdapterConfig {
    let e = &f.e;
    let feed = e.register(ProvidersMock, ());
    let (decimals, ids) = match backend {
        OracleBackend::Band => (
            9,
            (
                OracleAsset::Band(Symbol::new(e, "COL")),
                OracleAsset::Band(Symbol::new(e, "CASH")),
            ),
        ),
        OracleBackend::Dia => (
            8,
            (
                OracleAsset::Dia(String::from_str(e, "COL/USD")),
                OracleAsset::Dia(String::from_str(e, "CASH/USD")),
            ),
        ),
        OracleBackend::Chainlink => {
            let mut a = [0u8; 32];
            a[0] = 1;
            let mut b = [0u8; 32];
            b[0] = 2;
            (
                18,
                (
                    OracleAsset::Chainlink(BytesN::from_array(e, &a)),
                    OracleAsset::Chainlink(BytesN::from_array(e, &b)),
                ),
            )
        }
        OracleBackend::RedStone => (
            8,
            (
                OracleAsset::RedStone(String::from_str(e, "COL")),
                OracleAsset::RedStone(String::from_str(e, "CASH")),
            ),
        ),
        _ => panic!("push backend required"),
    };
    AdapterConfig {
        factory: f.factory.clone(),
        mode: PriceMode::Oracle(OracleConfig {
            backend,
            network_id: e.ledger().network_id(),
            feed,
            base: OracleAsset::Other(Symbol::new(e, "USD")),
            decimals,
            max_age: 300,
            bindings: vec![
                e,
                FeedBinding {
                    asset: f.coll.clone(),
                    feed_asset: ids.0,
                },
                FeedBinding {
                    asset: f.cash.clone(),
                    feed_asset: ids.1,
                },
            ],
        }),
    }
}
// 검증: 로컬 공급자 대역으로 ABI별 가격 정밀도와 시각 단위 변환을 확인한다.
#[test]
fn band_dia_chainlink_redstone_wire_formats_normalize_prices_and_time() {
    let f = F::new();
    for backend in [
        OracleBackend::Band,
        OracleBackend::Dia,
        OracleBackend::Chainlink,
        OracleBackend::RedStone,
    ] {
        let cfg = provider_config(&f, backend);
        let a = f.e.register(PriceAdapter, (cfg,));
        let c = PriceAdapterClient::new(&f.e, &a);
        assert_eq!(c.quote(&f.coll, &f.cash, &100), 200);
        assert_eq!(c.amount_for_value(&f.coll, &f.cash, &101), 50);
        f.e.ledger().set_timestamp(1301);
        assert!(c.try_quote(&f.coll, &f.cash, &100).is_err());
        f.e.ledger().set_timestamp(1000);
    }
}
// 검증: 읽기 시에도 오라클 설정의 네트워크와 실행 네트워크가 일치해야 한다.
#[test]
fn provider_policy_is_bound_to_network_at_read_time() {
    let f = F::new();
    let cfg = provider_config(&f, OracleBackend::Band);
    let a = f.e.register(PriceAdapter, (cfg,));
    f.e.ledger().with_mut(|l| l.network_id = [42; 32]);
    assert!(PriceAdapterClient::new(&f.e, &a)
        .try_quote(&f.coll, &f.cash, &100)
        .is_err());
}
// 검증: 공급자 백엔드와 맞지 않는 피드 식별자를 배포 시 거부한다.
#[test]
#[should_panic]
fn mixed_provider_identifier_is_rejected_at_deployment() {
    let f = F::new();
    let mut cfg = provider_config(&f, OracleBackend::Band);
    if let PriceMode::Oracle(ref mut o) = cfg.mode {
        o.bindings.set(
            0,
            FeedBinding {
                asset: f.coll.clone(),
                feed_asset: OracleAsset::Other(Symbol::new(&f.e, "BTC")),
            },
        );
    }
    f.e.register(PriceAdapter, (cfg,));
}

// Verifier mock accepts only byte-for-byte fixture bytes stored at construction.
// This tests the trust boundary and parser, not the provider's cryptography.
#[contract]
struct VerifierMock;
#[contractimpl]
impl VerifierMock {
    pub fn __constructor(e: Env, accepted: Bytes) {
        e.storage().instance().set(&0u32, &accepted);
    }
    pub fn verify_update(e: Env, data: Bytes) -> Bytes {
        let accepted: Bytes = e.storage().instance().get(&0u32).unwrap();
        assert_eq!(data, accepted);
        accepted
    }
}
fn payload(e: &Env, stamp: u64, channel: u8) -> Bytes {
    let mut data = std::vec::Vec::new();
    data.extend_from_slice(&2479346549u32.to_le_bytes());
    data.extend_from_slice(&stamp.to_le_bytes());
    data.push(channel);
    data.push(2);
    for (id, price) in [(1u32, 200000000i64), (2u32, 100000000i64)] {
        data.extend_from_slice(&id.to_le_bytes());
        data.push(3);
        data.push(0);
        data.extend_from_slice(&price.to_le_bytes());
        data.push(4);
        data.extend_from_slice(&(-8i16).to_le_bytes());
        data.push(12);
        data.push(1);
        data.extend_from_slice(&stamp.to_le_bytes());
    }
    Bytes::from_slice(e, &data)
}
fn pyth_adapter(f: &F, stamp: u64, channel: u8) -> (Address, Bytes) {
    let e = &f.e;
    let bytes = payload(e, stamp, channel);
    let verifier = e.register(VerifierMock, (bytes.clone(),));
    let cfg = AdapterConfig {
        factory: f.factory.clone(),
        mode: PriceMode::Oracle(OracleConfig {
            backend: OracleBackend::Pyth(2),
            network_id: e.ledger().network_id(),
            feed: verifier,
            base: OracleAsset::Other(Symbol::new(e, "USD")),
            decimals: 18,
            max_age: 300,
            bindings: vec![
                e,
                FeedBinding {
                    asset: f.coll.clone(),
                    feed_asset: OracleAsset::Pyth(1),
                },
                FeedBinding {
                    asset: f.cash.clone(),
                    feed_asset: OracleAsset::Pyth(2),
                },
            ],
        }),
    };
    // Exercise the actual adapter WASM and SDK parser.
    (e.register(ADAPTER, (cfg,)), bytes)
}
// 검증: Pyth verifier 대역을 통해 검증 후 캐시 저장, 미검증·재전송·만료 데이터 거부를 확인한다.
#[test]
fn pyth_verifies_then_caches_and_rejects_unsigned_replayed_or_stale_updates() {
    let f = F::new();
    let (a, p) = pyth_adapter(&f, 1_000_000_000, 3);
    let c = PriceAdapterClient::new(&f.e, &a);
    assert!(c.try_quote(&f.coll, &f.cash, &100).is_err());
    assert!(c
        .try_update_prices(&Bytes::from_slice(&f.e, b"unsigned"))
        .is_err());
    assert_eq!(c.update_prices(&p), 2);
    assert_eq!(c.quote(&f.coll, &f.cash, &100), 200);
    assert!(c.try_update_prices(&p).is_err());
    f.e.ledger().set_timestamp(1301);
    assert!(c.try_quote(&f.coll, &f.cash, &100).is_err());
}
// 검증: 잘못된 Pyth 채널과 미래·오래된 피드 시각을 거부한다.
#[test]
fn pyth_rejects_wrong_channel_future_and_stale_feed_time() {
    let f = F::new();
    for (stamp, ch) in [(1_000_000_000, 1), (1_000_000_001, 3), (699_000_000, 3)] {
        let (a, p) = pyth_adapter(&f, stamp, ch);
        assert!(PriceAdapterClient::new(&f.e, &a)
            .try_update_prices(&p)
            .is_err());
    }
}

// 검증: 같은 Pyth 피드에 중복 매핑된 자산들이 캐시를 한 번만 갱신하는지 확인한다.
#[test]
fn pyth_duplicate_feed_bindings_update_one_cache_entry() {
    let f = F::new();
    let (a, p) = pyth_adapter(&f, 1_000_000_000, 3);
    let mut cfg = PriceAdapterClient::new(&f.e, &a).config();
    if let PriceMode::Oracle(ref mut o) = cfg.mode {
        o.bindings.set(
            1,
            FeedBinding {
                asset: f.cash.clone(),
                feed_asset: OracleAsset::Pyth(1),
            },
        );
    }
    let b = f.e.register(ADAPTER, (cfg,));
    assert_eq!(PriceAdapterClient::new(&f.e, &b).update_prices(&p), 1);
}
