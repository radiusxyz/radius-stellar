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
  all_nine_wasm_contracts_open_repay_and_default_liquidate -- --nocapture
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
