# Radius Keepers · 운영 자동화

`radius-keepers`는 세 작업을 하나의 Rust 실행 파일로 제공함. 명령 하나가 선택한 작업 하나를 실행함. 기본은 1회 조회이며 `--execute`를 지정한 경우에만 Stellar CLI로 거래를 제출함. Node.js는 필요하지 않음

| 작업 | 제출 조건 | 처리 결과 |
|---|---|---|
| `storage` | 등록한 저장 항목을 찾지 못하거나 남은 원장 수가 설정한 기준 이하임 | 필요한 경우 복원하고 수명을 연장한 뒤 TTL을 다시 확인함 |
| `fee` | 보류 수수료가 양수이고 마켓 생성 시 고정된 수령자가 현금 SAC에서 승인됨 | `RepoMarket.collect_fees()`를 호출함. 보류액이 없으면 제출하지 않음 |
| `liquidation` | 등록된 마켓의 차입자가 설정과 일치하고 Router 견적이 현금·지분 한도와 최소 수령량을 만족함 | `RepoRouter.liquidate()`로 정산함. 청산자가 직접 납부하며 담보는 지정 수령자가 받음 |

## Storage 설정

- [신규 Factory](../../docs/contract-upgrades.ko.md)에서 자동 탐색은 첫 사용 전의 활성 WASM 두 개, 마켓별 배포 기록, 대여 볼트가 참조하는 NAV 어댑터의 현재 코드을 포함함. 제안 승인이나 코드 교체는 실행하지 않음

- [자동 탐색 코드](src/storage/discovery.rs)가 매 점검마다 Registry와 신규 이벤트를 대조하고 점검 대상을 갱신함. `discovery`를 생략하면 명시한 목록만 사용함
- [2026-12-24 모의 Testnet 조회 기록](../../config/maintenance/storage-testnet.ko.md)에서 마켓 6개, 대여 볼트 6개, 담보 볼트 1개를 확인함

- [저장소 설정 예시](../../config/maintenance/storage-keeper.example.json)의 주소와 WASM 해시를 실제 배포 값으로 교체함. [저장소 운영 안내](../../config/maintenance/README.md)에 등록 키 및 실패 시 대응 절차가 있음
- RPC 주소와 네트워크는 해당 JSON으로 지정함. `state.json`은 필요하지 않음. 기존 설정과 `KEEPER_SOURCE` 별칭을 그대로 사용할 수 있음
- 조회 결과를 설정 파일 옆 `.status.json`에 기록함. 점검 중 조치할 항목이 있거나 작업 실패 시 종료 코드 1로 종료됨. 이 경우 `--watch`도 종료하므로 보고서를 확인한 뒤 다시 시작함

```sh
cargo build --locked -p radius-keepers
target/debug/radius-keepers storage config/maintenance/storage-keeper.json
```

## Fee와 Liquidation 설정

- 로컬 노드와 최신 계약이 필요함. RPC는 `http://127.0.0.1:8000/rpc`이며 네트워크는 `Standalone Network ; February 2017`로 고정함
- `STELLAR_LOCAL_STATE_PATH`로 [로컬 배포 스크립트](../../scripts/DEPLOY_LOCAL.sh)의 v2 주소록을 지정함. 배포 완료 여부와 네트워크 ID를 확인하고 Factory·Router 주소를 읽음
- [정책 예제](../../config/maintenance/market-keepers.example.json)를 복사하고 주소와 금액을 실제 로컬 마켓에 맞게 바꿈. 예시 금액은 테스트용임
- `source`는 로컬 Stellar CLI 키 별칭, `account`는 같은 계정의 G 주소임. 비밀키를 정책에 넣지 않음. 실행 시점마다 일치 여부를 확인함
- `markets`에 등록한 마켓만 순차 조회함. `fees: false`면 수수료 작업에서 제외함. `liquidation`을 생략하면 청산 작업에서 제외함
- `holder`는 차입자, `recipient`는 담보 수령자임. 고정 수수료 수령자는 이 설정으로 변경할 수 없음

| 필드 | 허용 범위 | 적용 시점 |
|---|---|---|
| `max_cash` | 0 이상 i128 정수 문자열, 현금 최소 단위 | 청산자가 낼 현금 상한 |
| `max_shares` | 0 이상 i128 정수 문자열, 현재 대여 볼트 지분 최소 단위 | 소각할 지분 상한. 0이면 지분 납부를 사용하지 않음 |
| `min_seized` | 0 이상 i128 정수 문자열, 담보 최소 단위 | 최소 담보 수령량. 0이면 담보가 없어도 전액을 납부할 수 있음 |

- 현금·기초 SAC는 소수점 7자리, 대여 볼트 지분은 13자리임. 재담보 마켓의 수령 단위는 지분임
- 각 한도는 한 마켓의 한 번의 실행에 적용함. 여러 마켓의 누적 지출 한도는 별도로 관리해야 함
- 청산 사유와 유예·우선 기간은 계약의 `preview_liquidation`으로 판단함. 하위 현금 + 지분 납부액 + 현금 납부액이 P2와 일치해야 함
- 제출 시 현금·지분 상한과 최소 담보 수령량을 견적에 맞춰 좁힘. 실제 실행 시 Router가 자격과 조건을 다시 검사함

## 로컬 마켓 실행

저장소 루트에서 실행함. 먼저 조회 결과와 지급 조건을 확인함

```sh
cargo build --locked -p radius-keepers
export STELLAR_LOCAL_STATE_PATH=/absolute/path/to/state.json
mkdir -p out/keepers
cp -n config/maintenance/market-keepers.example.json out/keepers/policy.json
# out/keepers/policy.json에 로컬 계정·마켓·한도를 설정함
target/debug/radius-keepers fee out/keepers/policy.json
target/debug/radius-keepers liquidation out/keepers/policy.json
```

- 마켓 조회 모드에서는 모든 호출에 `--send no`를 사용함. `--watch 60`은 스캔이 끝난 뒤 60초 간격으로 반복함. 종료는 Ctrl+C
- 실제 로컬 제출은 정책 경로 뒤에 `--execute`를 명시함. 자동 실행은 `--execute --watch 60`으로 시작함. 같은 납부 계정의 동시 실행은 피함
- 설정은 시작 시 읽음. 주소록이나 한도가 바뀌면 재시작함. 반복 모드에서는 이후 같은 마켓에 개설되는 적격 포지션도 처리할 수 있음
- `ready`는 조회만 완료한 상태임. `waiting`은 청산 조건 미충족 또는 대여자 우선 기간임. `frozen`은 수수료 수령 승인을 기다리는 상태임
- `collected`와 `liquidated`는 제출 결과임. 오류가 발생하면 나머지 마켓을 확인한 뒤 종료 코드 1로 중단함. 제출 결과가 불분명하면 잔액·포지션·거래 기록을 확인한 뒤 재시작함

## 검증

```sh
make protocol-build
cargo test --locked -p radius-keepers
cargo test --locked -p radius-integration-tests --lib test::keepers
```

[Storage 테스트](src/storage/tests.rs)는 기존 SDK의 키 인코딩, 복원·연장 순서, 처리 후 재조회, 중복 실행 방지, 잘못된 응답과 실패 처리를 검증함

[통합 테스트](../../tests/integration/src/keepers.rs)는 Soroban SDK의 로컬 WASM 계약으로 수수료 보류·복원, 청산 기한, 혼합 납부와 승인 철회 시 롤백을 검증함. CLI 응답 변환과 계정 승인은 테스트 대역을 사용함. 실제 노드·지갑·Testnet 검증은 별도임
