# 마켓과 가격 책정 검증

저장소 루트에서 `make test-market-pricing`을 실행하면 이 디렉터리의 통합 테스트를 실행함
아래 번호는 트랜치 1 체크리스트와 같음. 단위 테스트는 `make test-unit`으로 별도 실행함
차입자 고정은 [RepoRouter](../repo_router/) 테스트에서 검증함

| 번호 | 완료 기준 | 대표 테스트 | 확인 범위와 남은 작업 |
| --- | --- | --- | --- |
| 01 | 거래 쌍별 마켓과 대여 볼트 | 단위 · [`deploys_real_wasm_pair_and_registers_provenance`](../../../../contracts/market_factory/src/test.rs#L155)<br>[`first_successful_borrower_is_sticky_and_failed_open_rolls_back`](../repo_router/opening.rs#L256) | 마켓과 대여 볼트가 함께 배포됨. 차입자를 미지정하면 최초 차입 성공 시 고정됨 |
| 02 | 차입 전 예상 P2와 개설 시 확정액 | [`same_maturity_one_second_apart`](usdc_p2.rs#L73), [RPC 이벤트 검증](../../../../scripts/console/open.test.mjs#L135) | 개설 시각에 따른 확정액과 만기 실납부액을 대조함. 추가 차입의 예상 P2는 기존 채무를 포함한 총액임 |
| 03 | 금리·만기·차입 LTV 고정 | [`protocol_config_wasm_snapshots_policy_and_adapter_per_market`](market_creation.rs#L75)<br>[`creation_apr_limit_and_distinct_designated_borrower`](market_creation.rs#L353) | 전역 정책이 바뀌어도 기존 마켓의 설정이 유지됨 |
| 04 | 청산 조건 고정 | [`maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled`](repayment.rs#L160) | [LLTV 범위와 생성 후 조회](market_creation.rs#L585)는 검증됨. 청산 할인·유예·우선 기간의 고정과 상속은 `market_factory` 단위 테스트에서 검증함. 통지 기간 설정은 미구현 |
| 05 | ACT/360과 만기 상환액 | [`act360_across_terms_and_rates`](usdc_p2.rs#L86)<br>[`configured_day_basis_applies_to_open_and_maturity_repayment`](repayment.rs#L232) | 7자리 테스트 자산으로 금리·기간 16개 조합의 실납부액을 검증함. 360일·365일 기준 상환도 별도로 검증함 |
| 06 | 대여자 지분과 현금 환매 | [`open_and_repay_reconcile_cash_receivables_shares_and_collateral`](wasm_scenarios.rs#L19)<br>[`matured_repayment_returns_collateral_and_redeems_all_lender_shares`](repayment.rs#L67) | 차입·상환 전후 현금과 채권을 대조하고 전체 지분 환매 후 대여자의 잔여 지분이 0인지 확인함 |
| 07 | 이자·수수료·지분 반올림 | [수수료 경계값과 볼트 환산](rounding.rs), [수수료율 고정](repayment.rs#L480), [전액 환매 후 잔액](../../../../contracts/lending_vault/src/test.rs#L920) | 차입 이자는 올림, 이자에 부과하는 프로토콜 수수료는 내림함. 예치와 환매는 내림, 발행과 인출은 올림함 |

### 03 차입 LTV 경계값 검증

- [최소 1bp](market_creation.rs#L308)와 [상한 직전 9,199bp](market_creation.rs#L313)는 각각 독립된 WASM 테스트에서 생성 후 저장된 LTV와 마켓·대여 볼트 양방향 등록을 확인함
- [범위 밖 요청](market_creation.rs#L319)은 `InvalidConfig` 오류와 등록 건수 유지를 검사함
- 2026-12-24 Stellar Testnet에서 모의 USDC·WTGXX 마켓의 1단계 상한 92%, LLTV 95%를 기준으로 검증함
- [0.01%](https://horizon-testnet.stellar.org/transactions/45d4b552fe57261a447cfc68171f594208f99145b0aacb0e645916e7d6c9d9a8) · [80%](https://horizon-testnet.stellar.org/transactions/2eddd2e15813c1497a0dc3f3a98d146d602394a210420c73d1d6b9f65a22dfe3) · [91.99%](https://horizon-testnet.stellar.org/transactions/a8f866c9a9f2044b742c9423bdd1d928f61931edb746754f69f3ab758a133e7c) · [92%](https://horizon-testnet.stellar.org/transactions/e23b222da56e9c5b190627af9495a304e5dd729817ed5d7aa35ec056883518a3)로 마켓을 생성해 등록 건수가 2개에서 6개로 증가함. 각 거래의 설정값과 볼트 연결을 재조회함
- 0%, 92.01%, 95%, 100.01%는 원장 6,412,538 기준 RPC 시뮬레이션에서 모두 `InvalidConfig #101`로 거절되어 제출하지 않음

### 현재 만기 상환 정책

- [만기 경계 테스트](repayment.rs#L160)에서 만기 1초 전 상환은 `NotMatured`로 거절되고 납부자 잔액과 약정 채무가 유지됨
- 만기 정각부터 제3자를 포함한 납부자가 P2 전액을 상환할 수 있음. 만기 이후 이자는 증가하지 않으며 상환하면 해당 마켓의 담보 할당이 해제됨

### Remaining Jobs

- [ ] **08 중도 상환 도입 여부 검토** — 도입하는 경우에만 발생 이자 계산 시점과 해당 대여자의 공동 승인 요건을 정의함. 현행 만기 상환의 완료 기준에서는 제외함
- [ ] **09 실제 NAV 피드 연동 및 장애 검증** — [#47](https://github.com/radiusxyz/repo-market-stellar/issues/47)에서 WTGXX 담보 NAV 출처와 갱신 주기를 확인한 뒤 Testnet 어댑터의 USD 환산값, 최신성, 하한 및 장애 시 동작을 검증함. [로컬 테스트](pricing.rs#L383)는 모의 피드로 예치 차단과 만기 상환을 확인함


## 02 · 05 — USDC 소수점 7자리 기준 P2 검증

- 로컬 WASM에서 테스트 SAC의 `decimals() == 7`을 확인하고 원금 9,000 USDC를 최소 단위 90,000,000,000으로 입력함
- 연 12%, ACT/360, 동일 만기에서 개설 시각만 1초 다르게 설정함. 원금과 이자를 최소 단위로 계산하며 이자만 마지막에 한 번 올림함

| 개설 시 남은 시간 | 확정 P2 및 만기 실납부액 (USDC) | 최소 단위 |
| --- | ---: | ---: |
| 30일 1초 | 9,090.0000348 | 90,900,000,348 |
| 30일 | 9,090.0000000 | 90,900,000,000 |
| 차이 | 0.0000348 | 348 |

- Stellar의 `RepoRouter.open`은 서명한 만기를 검사함. `RepoMarket.open_position`은 차입 실행 시 원장 시각으로 P2를 계산해 `position.due`에 기록함
- [RPC 시뮬레이션](../../../../scripts/console/engine.mjs#L305)은 서명과 제출 없이 `RepoRouter.open`을 실행함. [이벤트 검증](../../../../scripts/console/open.mjs#L19)에서 마켓, 보유자, 원금, 만기가 일치하는 `position_opened` 이벤트가 하나일 때만 `p2`를 반환함
- `node --test --test-name-pattern='예상 P2|추가 차입 시 잠금량|이벤트 누락' scripts/console/open.test.mjs`로 조회 및 오류 처리 테스트를 실행함
- EVM의 [`MarketLens.previewBorrow`](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/MarketLens.sol#L173-L181)는 조회 시각으로 예상 채무를 계산함. [`borrow`](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/modules/MarketBorrowing.sol#L51-L65)는 실제 차입 시각을 반영함

## 07 — 이자, 수수료 및 볼트 환산

[EVM repo-market의 이자 계산](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/libraries/InterestMath.sol#L39-L60)과 [수수료 정책](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/core/MarketLogic.sol#L392-L396)을 따름

| 적용 시점 | 계산 대상 | 처리 |
| --- | --- | --- |
| 개설 및 추가 차입 | 개별 포지션의 이자 | 전체 이자를 한 번 올려 원금과 합산해 P2에 기록함 |
| 상환 전 LendingVault 평가 | 현재까지 발생한 전체 이자 및 수수료 | 전체 이자를 내림하고 해당 이자에 대한 수수료도 내림함 |
| 만기 상환 | `(실제 상환액 − 원금) × fee_bps ÷ 10,000` | 최소 단위로 내림함. 0이면 수수료를 이체하거나 보류하지 않음 |
| 예치 / 환매 | 받는 지분 / 받는 현금 | 내림함 |
| 발행 / 인출 | 납입할 현금 / 소각할 지분 | 올림함 |

7자리 테스트 SAC에서 이자 90 USDC에 1bp를 적용하면 수수료 0.0090000 USDC를 지급하고 대여 볼트에 순이자 89.9910000 USDC가 남음

| 이자 (USDC) | 수수료 (1bp, USDC) |
| ---: | ---: |
| 0.0009999 | 0.0000000 |
| 0.0010000 | 0.0000001 |
| 0.0010001 | 0.0000001 |

- [볼트 환산 테스트](rounding.rs#L82)는 [EVM LendingVault](https://github.com/radiusxyz/repo-market/blob/f16a4e2f397dcabe275375114a00c6a65fb8a6b1/src/market/core/LendingVault.sol#L106-L114)가 사용하는 [ERC-4626의 반올림 방향](https://github.com/OpenZeppelin/openzeppelin-contracts/blob/5fd1781b1454fd1ef8e722282f86f9293cacf256/contracts/token/ERC20/extensions/ERC4626.sol#L174-L191)을 검증함
- 나머지가 없는 경우와 있는 경우 모두 예상량, 실행 반환값, 대여자 현금과 지분 잔액, 총 지분 발행량을 독립 계산값과 대조함
- `cargo test --locked --offline -p radius-integration-tests --lib market_pricing::rounding`으로 실행함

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

## USDC–WTGXX 파일럿

- [로컬 WASM 시나리오](usdc_wtgxx.rs)에서 소수점 7자리 테스트 SAC 두 개로 alice의 현금·담보 각 20개와 bob의 현금 40개를 재현함
- bob이 10 USDC를 공급함. 차입자 KYC와 볼트 승인이 각각 없을 때 개설이 취소되고 잔액·할당·포지션이 유지되는지 검사함
- 승인 후 10 WTGXX를 담보로 8 USDC를 빌림. 만기 1초 전 상환 거절과 30일 만기 8.08 USDC 상환, 담보 전액 회수, 대여 지분 환매를 확인함
- 발행자 승인과 서명은 모의 처리함. 실제 Testnet 거래와 WisdomTree 연동은 별도 검증 대상임

```sh
cargo test --locked -p radius-integration-tests --lib usdc_wtgxx
```

### 만기 경계와 정산 검증 · #63

- [마켓 생성·최초 차입 최소액·만기 전후 1초 검사](maturity_matrix.rs)
- [공개 Testnet 모의 자산 거래와 잔액 대조 결과](../../../../config/maintenance/maturity-testnet.ko.md)
