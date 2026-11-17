//! [유형: 공통 계산 단위] 계약 의존성 없이 정수 연산과 ACT/일수 기준을 독립 참조값과 비교한다.
//! 실행: cargo test --manifest-path repo_types/Cargo.toml --locked --offline
use super::*;

// [유형: 반올림]
// 검증 대상: 내림·올림의 차이는 나머지가 있을 때만 1이며 큰 중간 곱도 안전해야 한다.
// 사전 조건: 여러 수량·분자·분모 조합과 i128 최대값을 준비한다.
// 실행: mul_div의 내림·올림 결과를 독립 정수 계산과 비교한다.
// 기대 결과: 나머지 유무에 맞는 반올림과 넓은 중간값 계산을 보장한다.
#[test]
fn mul_div_rounding_and_large_intermediates_match_integer_reference() {
    let e = Env::default();
    for x in [0, 1, 7, 12345] {
        for n in [0, 1, 3, 10000] {
            for d in [1, 2, 17, 10000] {
                assert_eq!(mul_div(&e, x, n, d, false), x * n / d);
                assert_eq!(mul_div(&e, x, n, d, true), (x * n + d - 1) / d);
            }
        }
    }
    assert_eq!(
        mul_div(&e, i128::MAX, i128::MAX, i128::MAX, false),
        i128::MAX
    );
}

// [유형: ACT/360·ACT/365 Fixed 참조 계산]
// 검증 대상: 기간·금리별 상환액과 초 단위 경과 이자를 독립적으로 계산한다.
// 사전 조건: 360·365일 기준, 네 기간, 다섯 금리 및 0초·1초 경계를 준비한다.
// 실행: 독립 계산한 원금+올림 이자와 accrued 결과를 비교한다.
// 기대 결과: 각 조합에서 기준값과 일치하고 0초에는 이자가 없으며 소액의 양수 이자는 올림한다.
#[test]
fn accrual_matches_independent_reference_for_rates_tenors_and_day_bases() {
    let e = Env::default();
    for basis in [360i128, 365] {
        for days in [1i128, 7, 30, 365] {
            for rate in [0u32, 1, 100, 1200, 10000] {
                let principal = 123456789;
                let numerator = principal * rate as i128 * days;
                let denominator = 10000 * basis;
                let expected = principal + (numerator + denominator - 1) / denominator;
                assert_eq!(
                    accrued(&e, principal, rate, days as u64 * 86400, basis as u32),
                    expected
                );
            }
        }
    }
    assert_eq!(accrued(&e, 100, 1, 0, 360), 100);
    assert_eq!(accrued(&e, 100, 1, 1, 360), 101);
}

// [유형: 유효성 거부]
// 검증 대상: 나눗셈 분모 0은 명시적으로 실패한다.
// 사전 조건: 분모가 0인 곱셈·나눗셈을 준비한다.
// 실행: mul_div를 실행한다.
// 기대 결과: 나눗셈을 진행하지 않고 실패한다. should_panic은 실패해야 통과한다는 표시다.
#[test]
#[should_panic]
fn zero_divisor_is_rejected() {
    mul_div(&Env::default(), 1, 1, 0, false);
}

// [유형: 유효성 거부]
// 검증 대상: 연간 일수 기준 0으로 이자를 계산할 수 없다.
// 사전 조건: 연간 일수 분모를 0으로 지정한다.
// 실행: 발생 이자를 계산한다.
// 기대 결과: 유효하지 않은 금리 계산 기준을 거부한다.
#[test]
#[should_panic]
fn zero_day_basis_is_rejected() {
    accrued(&Env::default(), 100, 100, 86400, 0);
}

// [유형: 오버플로 거부]
// 검증 대상: 최종 결과가 i128 범위를 벗어나면 잘린 값 대신 실패한다.
// 사전 조건: i128 최대값의 두 배가 필요한 계산을 준비한다.
// 실행: mul_div로 최종 결과를 구한다.
// 기대 결과: 범위를 넘는 결과를 잘라내거나 음수로 돌리지 않고 실패한다.
#[test]
#[should_panic]
fn overflowing_result_is_rejected() {
    mul_div(&Env::default(), i128::MAX, 2, 1, false);
}

// [유형: 시간 오버플로]
// 검증 대상: 만기와 기간의 합이 u64 범위를 벗어나면 기한이 역전되지 않게 거부한다.
// 사전 조건: u64 최대 시각에 기간 1을 더하는 입력을 준비한다.
// 실행: time_add를 실행한다.
// 기대 결과: 오버플로로 과거 기한이 만들어지지 않게 실패한다.
#[test]
#[should_panic]
fn overflowing_deadline_is_rejected() {
    time_add(&Env::default(), u64::MAX, 1);
}

// 지원하지 않는 366일 기준은 계산 전에 거부한다.
#[test]
#[should_panic]
fn unsupported_day_basis_is_rejected() {
    accrued(&Env::default(), 100, 100, 86400, 366);
}

// Ethereum repo-market/src/vault/libraries/InterestMath.sol의 debt/_interest 참조식.
// 생산 코드 accrued·mul_div를 재사용하지 않고 Rust u128 정수 연산으로 비교한다.
// 단일 대출이므로 ps = 원금 × 개시 시각이다. APR은 WAD(1e18), YEAR은 360일이다.
// 테스트 입력은 u128 중간값 범위 안으로 제한한다. Solidity 실행 자체를 대신하지 않는다.
fn ethereum_single_draw_debt(p: u128, apr_wad: u128, opened: u64, now: u64, maturity: u64) -> u128 {
    let u = now.min(maturity) as u128;
    let ps = p.checked_mul(opened as u128).unwrap();
    let weighted = p.checked_mul(u).unwrap().checked_sub(ps).unwrap();
    let numerator = apr_wad.checked_mul(weighted).unwrap();
    let denominator = 1_000_000_000_000_000_000u128 * 360 * 86400;
    let interest = numerator / denominator + u128::from(numerator % denominator != 0);
    p.checked_add(interest).unwrap()
}

// [유형: Ethereum 수식 비교 · 단위 변환·반올림·만기 경계]
// 사전 조건: 같은 토큰 최소 단위, 단일 대출, bps로 정확히 표현 가능한 연이율을 사용한다.
// 실행: 5개 원금 × 5개 금리 × 4개 기간 × 7개 평가 시점(700개)을 비교한다.
// 기대 결과: WAD/bps 변환 후 개별 채무가 일치하며 만기 후에는 증가하지 않는다.
// 주의: 공통 함수는 기간만 받는다. 여기서는 Market처럼 기간을 만기로 제한해 전달한다.
// Ethereum의 추가 차입·부분 상환·총채무 내림까지 동일하다는 검증은 아니다.
#[test]
fn act_360_matches_ethereum_interest_math_single_draw_reference() {
    let e = Env::default();
    let opened = 1_700_000_000u64;
    for principal in [0u128, 1, 100, 123456789, 1_000_000_000_000] {
        for rate_bps in [0u32, 1, 100, 1200, 10000] {
            let apr_wad = rate_bps as u128 * 100_000_000_000_000;
            for tenor in [1u64, 86400, 30 * 86400, 360 * 86400] {
                let maturity = opened + tenor;
                for now in [
                    opened,
                    opened + 1,
                    opened + tenor / 2,
                    maturity - 1,
                    maturity,
                    maturity + 1,
                    maturity + 365 * 86400,
                ] {
                    let expected =
                        ethereum_single_draw_debt(principal, apr_wad, opened, now, maturity);
                    let actual = accrued(
                        &e,
                        principal as i128,
                        rate_bps,
                        now.min(maturity) - opened,
                        360,
                    );
                    assert_eq!(
                        actual as u128, expected,
                        "principal={principal}, bps={rate_bps}, tenor={tenor}, now={now}"
                    );
                }
            }
        }
    }
}

// [유형: 독립 고정 기대값]
// 검증 대상: 연 12%·30일은 원금의 1%, 한 해는 12%, 1초의 양수 소액 이자는 1로 올림한다.
// 기대값을 계산 함수로 만들지 않아 참조 함수와 생산 코드가 같은 오류를 공유하는 것을 방지한다.
#[test]
fn act_360_known_amounts_match_ethereum_reference_and_stellar() {
    let e = Env::default();
    for (principal, bps, seconds, expected) in [
        (9000u128, 1200u32, 30 * 86400u64, 9090u128),
        (1_000_000, 1200, 360 * 86400, 1_120_000),
        (100, 1, 1, 101),
        (100, 1200, 0, 100),
        (100, 0, 86400, 100),
    ] {
        assert_eq!(
            ethereum_single_draw_debt(
                principal,
                bps as u128 * 100_000_000_000_000,
                1000,
                1000 + seconds,
                1000 + seconds
            ),
            expected
        );
        assert_eq!(
            accrued(&e, principal as i128, bps, seconds, 360),
            expected as i128
        );
    }
}
