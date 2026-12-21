// 공급자별 반환 타입을 공통 PriceData로 바꾼다. 실제 가격 유효기간 검사는 상위 어댑터가 수행한다.
//! Wire ABIs from the providers' official sources; configured source and network
//! are immutable. No user-supplied price can bypass these read/verify boundaries.
use super::*;
use soroban_sdk::{vec, I256};
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OracleBackend {
    Sep40,
    Band,
    Dia,
    Chainlink,
    RedStone,
    Pyth(u32),
}
#[contracttype]
#[derive(Clone)]
pub struct BandData {
    pub rate: u64,
    pub resolve_time: u64,
    pub request_id: u64,
}
#[contractclient(name = "BandClient")]
pub trait Band {
    fn get_ref_data(e: Env, symbols: Vec<Symbol>) -> Vec<BandData>;
}
#[contracttype]
#[derive(Clone)]
pub struct DiaValue(pub u128, pub u128);
#[contractclient(name = "DiaClient")]
pub trait Dia {
    fn read_oracle_value(e: Env, key: String) -> DiaValue;
}
#[contracttype]
#[derive(Clone)]
pub struct ChainlinkRound {
    pub answer: I256,
    pub round_id: u64,
    pub timestamp: u64,
}
#[contractclient(name = "ChainlinkClient")]
pub trait Chainlink {
    fn latest_round(e: Env, data_id: BytesN<32>, decimals: u32) -> ChainlinkRound;
}
#[contracttype]
#[derive(Clone)]
pub struct RedStoneData {
    pub price: U256,
    pub package_timestamp: u64,
    pub write_timestamp: u64,
}
#[contractclient(name = "RedStoneClient")]
pub trait RedStone {
    fn read_price_data_for_feed(e: Env, feed_id: String) -> RedStoneData;
}
// 백엔드에 맞는 기준 통화·정밀도·피드 식별자 종류를 검사한다.
pub(super) fn validate_source(e: &Env, o: &OracleConfig) {
    let usd = OracleAsset::Other(Symbol::new(e, "USD"));
    match o.backend {
        OracleBackend::Sep40 => {
            let feed = OracleClient::new(e, &o.feed);
            check(
                e,
                feed.base() == o.base && feed.decimals() == o.decimals,
                Error::FeedMismatch,
            );
        }
        OracleBackend::Band => check(e, o.decimals == 9 && o.base == usd, Error::InvalidConfig),
        OracleBackend::Dia | OracleBackend::RedStone => {
            check(e, o.decimals == 8 && o.base == usd, Error::InvalidConfig)
        }
        OracleBackend::Chainlink => {
            check(e, o.decimals == 18 && o.base == usd, Error::InvalidConfig)
        }
        OracleBackend::Pyth(channel) => check(
            e,
            channel <= 3 && o.decimals == 18 && o.base == usd,
            Error::InvalidConfig,
        ),
    }
    for b in o.bindings.iter() {
        let valid = matches!(
            (&o.backend, &b.feed_asset),
            (
                OracleBackend::Sep40,
                OracleAsset::Stellar(_) | OracleAsset::Other(_)
            ) | (OracleBackend::Band, OracleAsset::Band(_))
                | (OracleBackend::Dia, OracleAsset::Dia(_))
                | (OracleBackend::Chainlink, OracleAsset::Chainlink(_))
                | (OracleBackend::RedStone, OracleAsset::RedStone(_))
                | (OracleBackend::Pyth(_), OracleAsset::Pyth(_))
        );
        check(e, valid, Error::InvalidConfig);
    }
}
// 지정 공급자 ABI로 읽거나 Pyth 검증 캐시를 읽어 공통 가격·초 단위 시각으로 변환한다.
pub(super) fn read_source(e: &Env, o: &OracleConfig, id: &OracleAsset) -> PriceData {
    match (&o.backend, id) {
        (OracleBackend::Sep40, OracleAsset::Stellar(_) | OracleAsset::Other(_)) => {
            let feed = OracleClient::new(e, &o.feed);
            check(
                e,
                feed.base() == o.base && feed.decimals() == o.decimals,
                Error::FeedMismatch,
            );
            feed.lastprice(id)
                .unwrap_or_else(|| panic_with_error!(e, Error::MissingPrice))
        }
        (OracleBackend::Band, OracleAsset::Band(s)) => {
            let r = BandClient::new(e, &o.feed).get_ref_data(&vec![e, s.clone()]);
            check(e, r.len() == 1, Error::MissingPrice);
            let p = r.get(0).unwrap();
            PriceData {
                price: p.rate as i128,
                timestamp: p.resolve_time,
            }
        }
        (OracleBackend::Dia, OracleAsset::Dia(s)) => {
            let p = DiaClient::new(e, &o.feed).read_oracle_value(s);
            PriceData {
                price: i128::try_from(p.0)
                    .unwrap_or_else(|_| panic_with_error!(e, Error::Arithmetic)),
                timestamp: u64::try_from(p.1)
                    .unwrap_or_else(|_| panic_with_error!(e, Error::Arithmetic)),
            }
        }
        (OracleBackend::Chainlink, OracleAsset::Chainlink(id)) => {
            let p = ChainlinkClient::new(e, &o.feed).latest_round(id, &18);
            check(e, p.round_id > 0, Error::MissingPrice);
            PriceData {
                price: p
                    .answer
                    .to_i128()
                    .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic)),
                timestamp: p.timestamp,
            }
        }
        (OracleBackend::RedStone, OracleAsset::RedStone(id)) => {
            let p = RedStoneClient::new(e, &o.feed).read_price_data_for_feed(id);
            check(
                e,
                p.package_timestamp <= e.ledger().timestamp().saturating_mul(1000),
                Error::FuturePrice,
            );
            PriceData {
                price: p
                    .price
                    .to_u128()
                    .and_then(|v| i128::try_from(v).ok())
                    .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic)),
                timestamp: p.package_timestamp / 1000,
            }
        }
        (OracleBackend::Pyth(_), OracleAsset::Pyth(id)) => {
            let k = Key::PythPrice(*id);
            let p = e
                .storage()
                .persistent()
                .get(&k)
                .unwrap_or_else(|| panic_with_error!(e, Error::MissingPrice));
            e.storage()
                .persistent()
                .extend_ttl(&k, TTL_THRESHOLD, TTL_EXTEND);
            p
        }
        _ => panic_with_error!(e, Error::InvalidConfig),
    }
}
// Pyth 가격의 지수와 목표 소수 자릿수를 결합하여 정수 가격을 만든다. 범위 초과는 거부한다.
pub(super) fn normalize_pyth(e: &Env, raw: i64, exp: i32, decimals: u32) -> i128 {
    check(e, raw > 0, Error::InvalidPrice);
    let shift = exp + decimals as i32;
    check(e, (-38..=38).contains(&shift), Error::Arithmetic);
    let n = raw as i128;
    if shift >= 0 {
        n.checked_mul(10i128.pow(shift as u32))
            .unwrap_or_else(|| panic_with_error!(e, Error::Arithmetic))
    } else {
        n / 10i128.pow((-shift) as u32)
    }
}
