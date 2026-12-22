# 마켓과 가격 책정 검증

저장소 루트에서 `make test-market-pricing`을 실행하면 이 디렉터리의 통합 테스트를 실행함
아래 번호는 트랜치 1 체크리스트와 같음. 단위 테스트는 `make test-unit`으로 별도 실행함
차입자 고정은 [RepoRouter](../repo_router/) 테스트에서 검증함

| 번호 | 완료 기준 | 대표 테스트 | 확인 범위와 남은 작업 |
| --- | --- | --- | --- |
| 01 | 거래 쌍별 마켓과 대여 볼트 | 단위 · [`deploys_real_wasm_pair_and_registers_provenance`](../../../../contracts/market_factory/src/test.rs#L155)<br>[`first_successful_borrower_is_sticky_and_failed_open_rolls_back`](../repo_router/opening.rs#L256) | 마켓과 대여 볼트가 함께 배포됨. 차입자를 미지정하면 최초 차입 성공 시 고정됨 |
| 02 | 차입 전 P2 보장 | [`debt_query_tracks_elapsed_interest_and_stops_at_maturity`](repayment.rs#L433) | 현재 채무 조회를 검증함. 차입 전 합의한 P2와 실행 시점 P2를 대조하는 기능은 미구현임 |
| 03 | 금리·만기·차입 LTV 고정 | [`protocol_config_wasm_snapshots_policy_and_adapter_per_market`](market_creation.rs#L75)<br>[`creation_apr_limit_and_distinct_designated_borrower`](market_creation.rs#L320) | 전역 정책이 바뀌어도 기존 마켓의 설정이 유지됨 |
| 04 | 청산 조건 고정 | [`maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled`](repayment.rs#L160) | [LLTV 범위와 생성 후 조회](market_creation.rs#L552)는 검증됨. 청산 할인·유예·우선 기간의 고정과 상속은 `market_factory` 단위 테스트에서 검증함. 통지 기간 설정은 미구현 |
| 05 | ACT/360과 만기 상환액 | [`price_and_act360_reference_cases`](pricing.rs#L11)<br>[`configured_day_basis_applies_to_open_and_maturity_repayment`](repayment.rs#L232) | 공용 계산 함수의 금리·기간별 독립 계산과 실제 마켓의 360일·365일 기준 상환을 구분해 검증함 |
| 06 | 대여자 지분과 현금 환매 | [`open_and_repay_reconcile_cash_receivables_shares_and_collateral`](wasm_scenarios.rs#L19)<br>[`matured_repayment_returns_collateral_and_redeems_all_lender_shares`](repayment.rs#L67) | 차입·상환 전후 현금과 채권을 대조하고 전체 지분 환매 후 대여자의 잔여 지분이 0인지 확인함 |
| 07 | 이자·수수료·지분 반올림 | [`maturity_fee_is_floored_paid_immediately_and_snapshotted`](repayment.rs#L482)<br>단위 · [`interest_rounding_directions_and_full_redemption_reconcile_dust`](../../../../contracts/lending_vault/src/test.rs#L920) | 현재 이자는 올림, 프로토콜 수수료는 내림이며 지분 환산 방향은 연산별로 다름. 수수료 내림 허용 기준은 추가 검토 필요 |
| 08 | 발생액 조기 상환과 공동 서명 | [`maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled`](repayment.rs#L160) | 만기 전 거절과 만기부터 제3자 전액 상환을 검증함. 대여자 공동 서명으로 조기 상환하는 경로는 미구현임 |

## Testnet 개설 조건으로 만기 상환 재현

[원장 6375140의 개설 거래](https://stellar.expert/explorer/testnet/tx/da9271b26595c1db07261566c661a0197bb41dbed48fcdc5fb4bc90e34b7afbc)에서 차입 조건과 P2를 가져와 [로컬 WASM 테스트](repayment.rs)에서 대조함
테스트 SAC와 SDK의 `set_timestamp()`를 사용함. 실제 Testnet의 시각과 포지션은 변경하지 않음

```sh
make protocol-build
cargo test --locked --offline -p radius-integration-tests --lib testnet_terms_replayed_locally_at_exact_maturity
```

| 검사 시점 | 기대 결과 |
|---|---|
| 개설 | 담보 100, 원금 80, 연 12%, ACT/360, 잔여 86,330초 기준 P2가 80.0266451임 |
| 만기 1초 전 | `NotMatured`로 상환을 거절하고 현금, 포지션, 담보 할당을 유지함 |
| 만기 정각 | `repay` 호출로 전액 상환 후 채무와 할당이 0이 됨. 차입자가 담보 100을 인출함 |
| 환매 후 | 대여자가 100.0266450을 수령하고 잔여 지분은 0임. 지분 환산으로 현금 최소 단위 1이 볼트에 남음. 중복 상환은 `NoDebt`로 거절됨 |

## 추가 검증 파일

- [pricing_parity.rs](pricing_parity.rs)에서 NAV 유효 기간, 이자 인식, 지분 정밀도를 검증함
- [provider_tests.rs](provider_tests.rs)에서 외부 가격 피드의 응답 형식과 오류 처리를 대역으로 검증함
- [nav_governance.rs](nav_governance.rs)와 [registry_nav.rs](registry_nav.rs)에서 가격 출처 변경 권한과 마켓 등록 시 NAV 설정을 검증함
- [redeem_acceptance.rs](redeem_acceptance.rs)에서 환매 권한과 현금 전송 실패 시 복원을 검증함
