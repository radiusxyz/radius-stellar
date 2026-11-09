# 실행 스크립트 사용법

저장소 루트에서 실행합니다. 기존 `make protocol-test`는 SDK 로컬 테스트입니다.
mock Testnet 배포·실거래 검증은 `console/` 스크립트와 [Testnet 실행 안내](../docs/testnet-console.ko.md)를 사용합니다. Mainnet 자동 배포는 지원하지 않습니다.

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
과거 공개 배포 결과 JSON은 이력으로 보존했으며 현재 배포 증빙으로 사용하지 않습니다.
웹 데모가 사용하는 `packages/hello_world/` TypeScript 바인딩은 유지합니다.
현재 테스트 수는 구형 테스트 삭제 후 재생성되는 `docs/protocol-validation.json`을 기준으로 합니다.

## 실제 Repo 자산 피드 지원·가격 검사

`node scripts/check_repo_feeds.mjs --network mainnet --max-age 86400`은 정확한 WTGXX·USDM1 SAC를 SEP-40 피드에서 읽기 전용으로 확인합니다. Reflector는 `--provider reflector --dataset stellar_dex`로 선택합니다. 미지원·누락은 종료 코드 2이며 자동 가격 대체는 없습니다. [현재 결과와 연결 절차](../docs/real-asset-feed-readiness.ko.md)를 참고하세요.
