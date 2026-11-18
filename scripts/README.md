# 실행 스크립트 사용법

저장소 루트에서 실행합니다. 기존 `make protocol-test`는 SDK 로컬 테스트입니다.
mock Testnet 배포·실거래 검증은 `console/` 스크립트와 [구현·호출 흐름](../docs/protocol-implementation.ko.html)를 사용합니다. Mainnet 자동 배포는 지원하지 않습니다.

[Notion 사용 설명서](https://app.notion.com/p/40f0727039a6812395fce0d9957973fb)

| 명령 | 실행 내용 | 네트워크 거래 제출 |
| --- | --- | --- |
| `make build` / `make protocol-build` | `build_protocol.sh`: 9종 WASM을 `artifacts/`에 빌드 | 없음 |
| `make test` / `make protocol-test` | `verify_protocol.py`: 빌드, Rust·Python 테스트, 증빙 JSON·HTML 생성 | 없음 |
| `make protocol-report` | `render_protocol_html.py`: 마지막 증빙으로 HTML 재생성 | 없음 |
| `python3 scripts/oracle_profiles.py validate --network testnet` | Testnet 오라클 카탈로그 설정 검사 | 없음 |
| `python3 scripts/oracle_profiles.py validate --network mainnet` | Mainnet 오라클 카탈로그 설정 검사 | 없음 |
| `python3 scripts/probe_oracles.py --network both` | 공개 RPC의 인터페이스·필수 함수명·네트워크 정보 조회 | 없음 |
| `KEY_WALLET=로컬별칭 bash scripts/testnet-redstone.sh BTC` | 별도 BTC 데모 피드 읽기 전용 시뮬레이션 | 없음 |

`testnet-redstone.sh`는 WTGX 가격이나 Radius 배포를 검증하지 않습니다.
오라클 조회에는 네트워크 접근이 필요합니다. ABI 함수명 확인은 실제 가격 지원·최신성 확인과 다릅니다.
`oracle_profiles.py prepare`는 자산별 실제 지원 증빙과 설정이 완성되어야 성공합니다.

## 전체 WASM 흐름만 재실행

먼저 `make build`를 실행합니다. 의존성 캐시가 준비된 환경에서는:

```sh
CARGO_TARGET_DIR=collateral_vault/target cargo test \
  --manifest-path integration_tests/Cargo.toml --locked --offline \
  grace_period_boundaries_keep_repayment_available_and_liquidation_disabled -- --nocapture
```

이는 테스트 원장 안에서 예치·대출·상환·부도·청산을 검증합니다.
공개 네트워크에 영속 주소를 생성하지 않습니다.

## 정리한 구형 파일

`hello_world/`, `sac_vault/`, `mock_kyc/` Rust 예제와 구형 P0 설정·도구·전용 테스트,
`testnet-vault.sh`, `testnet-onboarding.sh`는 현재 프로토콜에 맞지 않아 삭제했습니다.
`docs`에는 HTML과 연결된 Markdown만 유지합니다. 생성되는 검증 JSON은 `out/`에 저장합니다.
웹 데모가 사용하는 `packages/hello_world/` TypeScript 바인딩은 유지합니다.
현재 테스트 수는 구형 테스트 삭제 후 재생성되는 `out/protocol-verification/protocol-validation.json`을 기준으로 합니다.

## 실제 Repo 자산 피드 지원·가격 검사

`node scripts/check_repo_feeds.mjs --network mainnet --max-age 86400`은 정확한 WTGXX·USDM1 SAC를 SEP-40 피드에서 읽기 전용으로 확인합니다. Reflector는 `--provider reflector --dataset stellar_dex`로 선택합니다. 미지원·누락은 종료 코드 2이며 자동 가격 대체는 없습니다. 생성된 조회 결과는 `out/oracles/`에서 확인하세요.

## 조기 상환 및 콘솔 6~11번 공개 Testnet 검증

```sh
node scripts/console/testnet-flows.mjs
```

이 명령은 **실제 Testnet 거래를 제출**합니다. 먼저 최신 9종 WASM을 `artifacts/`에 빌드합니다. 기존 콘솔과 다른 발행자·참여 계정·모의 자산·계약을 만들고, 상태·로컬 키·체크포인트·거래 및 상태 검증 증빙을 `out/testnet-flows-v2/`에 저장합니다. 키는 Git 추적 대상이 아니며 출력하지 않습니다. `report.json`은 공개 주소·거래·검증 결과만 포함합니다. 완료한 단계는 재실행 시 건너뛰며, 미확정 거래는 먼저 재조회합니다. 실제 원장 시각으로 만기·통지·우선 기간·치유 기한을 기다립니다. 이 실행기를 동시에 두 번 실행하지 않습니다.

검증 범위: 대여자 공동 승인 발생 이자 조기 상환, 청구권자·제3자 청산과 수령자 승인 철회 시 거부, 공유 Vault 격리, 동결·상환·복원, 회수·치유·미치유 부도·소진 정산, 3단계 재담보·4단계 거부·Step-in 권한 승계, 전체 지분 환매와 인출 한도입니다. 예상 거부는 거래를 제출하지 않은 시뮬레이션·서명 정책 단계로 구분합니다.

## 실행 흐름 Implementation Guide

[구현·호출 흐름 HTML](../docs/protocol-implementation.ko.html)에서 시장 생성·예치·개시·상환·인출 흐름을 확인하세요.

## 2026-11-13 고정 가격 설계

- 기본 배포 9종은 `price_adapter` 대신 `fixed_price_adapter`를 사용한다. 외부 피드는 호출하지 않는다.
- 빌드는 구 가격 계약도 별도 회귀 테스트용으로 생성한다.
- 기존 콘솔 상태는 자동 마이그레이션하지 않는다. 신규 배포 시 `CONSOLE_DIRECTORY`와 `CONSOLE_DEPLOYMENT_NAMESPACE`를 지정한다.
- [구현 구조·호출 흐름](../docs/protocol-implementation.ko.html)을 참고한다.
- `scripts/console/testnet-flows.mjs`의 새 상태는 `out/testnet-flows-fixed-v1`이다. 과거 v2 실거래 기록은 보존한다.

## 문서 요구사항별 Cargo 테스트 유형

각 테스트의 바로 위 한국어 `[유형: ...]` 주석에서 실행 환경과 검증 목적을 확인한다.
`MockAuth`는 승인 대역이며 실제 지갑 서명을 검증하는 도구가 아니다.

| 유형 | 실행 명령 | 확인하는 내용 |
| --- | --- | --- |
| 모든 계약별 단위·연동 | `make test-unit` | 기본 9종 계약, 공통 계산, 별도 가격 어댑터의 개별 테스트 전체 |
| Mock 호출 검사 | `make test-mock` | 실제 RepoRouter가 Mock 의존 계약의 필수 검사·예치·잠금·개시를 정해진 순서로 호출하는지, 조건부 생략·실패 전파 |
| 전체 WASM 통합 | `make test-wasm` | 공용 계약까지 WASM으로 연결한 거래·권한·회계·롤백·재담보·승계·치유 |
| 권한 | `make test-auth` | WASM 무권한 진입 거부와 기존 정확한 보유자 승인 트리 검증 |
| 회계 | `make test-accounting` | P1/P2, 현금+채권 장부값, 지분 공급량, 부분 청산·잔여 할당 |
| 실패·롤백 | `make test-rollback` | 개시 6개 실패 지점 및 청산금 수납 후 담보 전송 실패의 업무 상태 복원 |
| 지분 반환 회귀 | `make test-regression` | 기초 담보 승인 철회 후에도 현금 자격을 가진 고정 대여자가 자기 LV 지분을 반환받는지 검증 |
| 속성·상태 전이 | `make test-properties` | 볼트 1,000개 무작위 시퀀스의 I-1/I-2와 계산 반올림·단조성 |
| 전체 검증 | `make protocol-test` | WASM 빌드, 단위·Mock·통합·기존 오라클 회귀·Python 설정 검사, JSON·HTML 보고서 생성 |

전체 WASM 테스트의 신규 코드는 `integration_tests/src/wasm_scenarios.rs`,
Mock 검사 코드는 `repo_router/src/test.rs`에 있다. 기존 혼합 통합 테스트는
`integration_tests/src/test.rs`, 오라클 대역 회귀는 `provider_tests.rs`에서 구분한다.

한 번 빌드한 뒤 같은 WASM을 사용해 특정 유형만 빠르게 실행하려면 다음 명령을 사용한다.
계약 소스를 수정했다면 먼저 다시 빌드한다.

```sh
make protocol-build

# Mock 검사 호출·순서·실패 전파
CARGO_TARGET_DIR=collateral_vault/target cargo test --manifest-path repo_router/Cargo.toml --locked --offline

# 실제 전체 WASM 거래 흐름·권한·회계·롤백
CARGO_TARGET_DIR=collateral_vault/target cargo test --manifest-path integration_tests/Cargo.toml --locked --offline wasm_scenarios

# 아래 필터 중 하나를 wasm_scenarios 대신 사용하면 세부 유형만 실행된다.
# wasm_scenarios::authority / wasm_scenarios::accounting / wasm_scenarios::rollback / wasm_scenarios::scenarios
```

`make test-unit`도 일부 Factory·표준 볼트 테스트에서 WASM을 사용하므로 먼저 빌드한다.
`make test-mock`은 실제 자산 회계를 검증하지 않는다. 전체 WASM도 로컬 SDK 원장 검증이며 공개 네트워크 거래를 제출하지 않는다.
롤백 비교는 업무 잔고·지분·채권·포지션·할당을 대상으로 하며 TTL·실행 비용 자체의 동일성은 주장하지 않는다.
고정 대여자의 지분 반환 테스트 통과를 모든 수령자에 대한 설계 P-5 충족으로 해석하지 않는다.

### 2026-11-16 계약별 test.rs 보완

모든 기본 계약과 공통 타입·별도 가격 어댑터에 `src/test.rs`와 `#[cfg(test)] mod test`가 연결되어 있다.
계약별로 아래 명령을 사용할 수 있다. 실행 전에 `make protocol-build`로 WASM을 준비한다.

| 경로 | 개별 테스트 수 | 주된 검증 |
| --- | ---: | --- |
| `collateral_vault` | 16 | 할당 격리·회수·롤백·TTL·상태 전이 |
| `collateral_vault_factory` | 5 | 결정적 주소·소유자 승인·배포 실패 복원 |
| `lending_vault` | 13 | 현금·채권·지분·수령 정책·표준 WASM 인터페이스 |
| `repo_router` | 8 | Mock 검사 호출 순서·실패 전파·보충 경로 |
| `market_factory` | 6 | 실제 Market/LV WASM 배포·출처·중복·조건·깊이·만기 |
| `maturity_controller` | 6 | 만기·통지 경계·대리 권한·미치유/치유 재확인 |
| `participant_registry` | 5 | 실제 SAC 자격·지분 출처·관리자/참여자 승인·대리인 TTL |
| `fixed_price_adapter` | 5 | SAC 1:1·지분 환산·미등록 자산·음수·잘못된 정책 거부 |
| `repo_market` | 6 | P1/P2·상환·치유 기한·사다리·권한·포지션별 TTL |
| `repo_types` | 6 | 독립 ACT/360·365 계산·반올림·입력·오버플로 |
| `price_adapter` | 2 | 기본 배포와 분리된 고정 비율 계산·정책 보존 회귀 |

```sh
# 해당 계약만 실행하려면 경로만 바꾼다.
CARGO_TARGET_DIR=collateral_vault/target cargo test --manifest-path market_factory/Cargo.toml --locked --offline
CARGO_TARGET_DIR=collateral_vault/target cargo test --manifest-path maturity_controller/Cargo.toml --locked --offline

# 개별 테스트를 모두 실행: 통합 묶음은 별도다.
make test-unit

# 전체 계약별 테스트 + 67개 통합 테스트 + Python 설정 검사 + 보고서
make protocol-test
```

테스트 수는 현재 소스 기준이며, 새 테스트를 추가하면 실행 결과를 우선한다.
전체 검증은 실행된 테스트가 0개인 크레이트를 실패로 처리하여 모듈 연결 누락을 발견한다.
Mock으로 정책만 검증한 결과를 실제 토큰 회계 또는 공개 네트워크 검증으로 해석하지 않는다.

## V1 저장소 Keeper

`storage_keeper.mjs`는 등록한 코드·인스턴스·persistent 키의 TTL을 점검하고, `--execute`에서 복원·연장합니다. [설정 및 실행 안내](../config/maintenance/README.md)를 참고하세요. `make test-storage-keeper`로 단위·대역 테스트를 실행합니다.
