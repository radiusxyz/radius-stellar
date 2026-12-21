# 트랜치 1 통합 테스트

각 디렉터리의 README에서 완료 기준 번호, 대표 테스트 함수, 검증 결과의 범위를 대조할 수 있음
둘 이상의 계약을 거치는 테스트는 주된 검증 대상에 한 번만 배치하고 다른 영역에서는 링크로 연결함

| 산출물 | 저장소 루트 실행 명령 | 세부 실행 명령 |
| --- | --- | --- |
| [Vault Connector](src/vault_connector/) | `make test-vault-connector` | `make test-shared-vault` |
| [RepoRouter와 참여 자격](src/repo_router/) | `make test-repo-router` | `make test-opening`, `make test-permissions` |
| [마켓과 가격 책정](src/market_pricing/) | `make test-market-pricing` | `make test-market-creation`, `make test-pricing`, `make test-repayment` |

- `make test-integration`은 WASM을 빌드한 뒤 세 영역의 모든 통합 테스트를 실행함
- `make test-wasm`은 각 디렉터리의 `wasm_scenarios.rs`만 실행함
- `make test-vault-checklist`는 Vault Connector 통합 테스트와 담보 볼트·팩토리 단위 테스트를 함께 실행함
- `make test-unit`은 계약별 단위 테스트와 공통 계산 테스트를 실행함
- [test.rs](src/test.rs)에서 공통 원장과 계정을 준비하고 [snapshot.rs](src/snapshot.rs)에서 실패 전후의 자산과 포지션을 비교함
- 로컬 SDK에서 승인과 원장 시각을 구성하므로 실제 지갑 서명이나 공개 Testnet 연동은 별도 검증이 필요함

## 테스트 하나만 실행하기

저장소 루트에서 `make protocol-build`로 WASM을 준비한 뒤 실행함
다른 사례는 첫 명령의 목록에서 함수 경로를 찾아 두 번째 명령의 `--exact` 뒤에 지정함

```sh
cargo test -p radius-integration-tests --locked --offline -- --list
cargo test -p radius-integration-tests --locked --offline -- --exact test::vault_connector::shared_vault::distinct_lenders_repay_only_a
```
