//! [유형: 기존 가격 어댑터 계산 단위] 기본 배포에서 제외한 Fixed/Oracle 공용 코드의 회귀 검사다.
//! 제공자별 실제 ABI·서명 검증은 integration_tests/src/provider_tests.rs에서 별도로 검증한다.
//! 실행: cargo test --manifest-path price_adapter/Cargo.toml --locked --offline
use super::*;
use soroban_sdk::testutils::Address as _;

// [유형: 고정 비율 계산]
// 검증 대상: 같은 소수점의 두 SAC를 명시된 2:1 가격으로 환산하며 내림한다.
// 사전 조건: 기존 PriceAdapter에 가격 2와 1인 두 SAC를 지정한다.
// 실행: 수량 101을 양방향 환산한다.
// 기대 결과: 2:1 방향은 202, 역방향은 50으로 계산되어 최종 나눗셈에서 내림한다.
#[test]
fn explicit_fixed_ratio_exchange_uses_one_final_rounding() {
    let e = Env::default();
    let a = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let b = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let c = AdapterConfig {
        factory: Address::generate(&e),
        mode: PriceMode::Fixed(soroban_sdk::vec![
            &e,
            FixedPrice {
                asset: a.clone(),
                price: 2
            },
            FixedPrice {
                asset: b.clone(),
                price: 1
            }
        ]),
    };
    assert_eq!(exchange(&e, &c, &a, &b, 101), 202);
    assert_eq!(exchange(&e, &c, &b, &a, 101), 50);
}

// [유형: 설정 유지]
// 검증 대상: 배포한 고정 가격 정책은 조회 시 원래 설정 그대로 반환한다.
// 사전 조건: 기존 PriceAdapter의 고정 가격 목록과 Factory 주소를 준비한다.
// 실행: 계약을 배포한 뒤 config를 읽는다.
// 기대 결과: 저장한 정책이 원래 설정과 정확히 같다.
#[test]
fn deployed_fixed_policy_retains_exact_configuration() {
    let e = Env::default();
    let asset = e
        .register_stellar_asset_contract_v2(Address::generate(&e))
        .address();
    let cfg = AdapterConfig {
        factory: Address::generate(&e),
        mode: PriceMode::Fixed(soroban_sdk::vec![&e, FixedPrice { asset, price: 1 }]),
    };
    let id = e.register(PriceAdapter, (cfg.clone(),));
    assert_eq!(PriceAdapterClient::new(&e, &id).config(), cfg);
}
