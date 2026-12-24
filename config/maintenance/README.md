# Storage Keeper · 원장 데이터 유지보수

`instance`·`persistent` 데이터를 보존하고, TTL 연장 및 아카이브 복원으로 사용 가능한 상태를 유지합니다. 무한 TTL이나 비용·장애와 무관한 영구 가용성을 보장하는 기능은 아닙니다.

## 구현된 기능

- ProtocolConfig의 `keep_alive(asset)`: 등록된 자산 정책·단계별 LTV와 instance TTL 연장. 관리자 승인 없이 호출 가능하며 값·설정 버전은 변경하지 않습니다.
- [Rust Storage Keeper](../../crates/keepers/src/storage.rs)는 RPC로 TTL을 조회하고, 필요한 항목만 Stellar CLI로 복원·연장한 뒤 RPC로 결과를 확인함
- 계약 인스턴스, WASM 코드, 명시한 persistent 키를 각각 관리합니다. 같은 코드/키는 중복 처리하지 않습니다.
- 일부 항목 실패 시 다른 항목을 계속 처리하고 종료 코드 1 및 JSON 보고서를 남깁니다.
- 기본은 읽기 전용입니다. `--execute`에서만 트랜잭션과 비용이 발생합니다.
- 정책 삭제는 관리자 의도에 따른 삭제입니다. TTL 복원으로 삭제된 값을 재생성하지 않습니다.

## 관리 목록 작성

`storage-keeper.example.json`을 별도 JSON 파일로 복사하고 실제 배포 값을 입력합니다. 예제의 자리표시자는 실행할 수 없습니다.

| 필드 | 내용 |
|---|---|
| `rpc_url`, `network_passphrase` | 같은 네트워크의 RPC와 passphrase. 실행 전 일치 검사 |
| `threshold` | 이 값 이하로 남으면 연장할 원장 수 |
| `extend_to` | 연장 후 목표 잔여 원장 수. 네트워크 최대 TTL 이내로 설정 |
| `contracts[].id` | 관리할 배포 계약 주소 |
| `wasm_hash` | 해당 계약이 사용하는 실제 배포 WASM 해시. 로컬 파일명이나 새 빌드 해시로 대체하지 않음 |
| `lending_assets` | ProtocolConfig에 실제 등록한 대출 SAC 주소 목록 |
| `collateral_assets` | ProtocolConfig의 기초 담보 SAC와 실제 등록한 LTV 단계 목록 |
| `keys_xdr` | 그 외 persistent 키의 ScVal XDR(base64) 목록. LedgerKey 전체 XDR 아님 |

- `collateral_assets[].nav`와 `lltv_cap`은 직접 등록한 정책 키를 필수 관리 대상으로 지정함. 할인율로 LLTV 상한을 계산하면 `lltv_cap`을 false로 유지함
- 직접 지정한 키는 미조회 시 실행 모드에서 복원을 시도함. 철회·정산으로 삭제된 키는 목록에서 제거함
- 인스턴스 내부의 Admin·Policy 등은 별도 키로 등록하지 않음. Temporary 지분 위임 한도는 관리하지 않음

## Registry와 이벤트 기반 자동 등록

예제의 `discovery`에 같은 배포본의 MarketRegistry·MarketFactory·CollateralVaultFactory 주소를 입력함. `from_ledger`는 RPC 이벤트 보관 범위 안에 있는 최초 배포 원장 번호로 교체함. 기존 수동 목록으로만 실행하려면 이 블록 전체를 생략함

1. 매 회차 Registry의 Count, Index, Market, Share를 읽고 지정한 Factory 소속 마켓과 LendingVault의 양방향 연결을 확인함
2. [getEvents](https://developers.stellar.org/docs/data/apis/rpc/api-reference/methods/getEvents)에서 시장 생성·볼트 배포·지분 이동·참여 승인 이벤트를 조회함. 마켓 생성 결과는 Registry와 대조하고 담보 볼트는 소유자·자산·역방향 등록을 검증함
3. 실행 코드 해시와 인스턴스, 마켓별 장부, 지분, 승인과 정책 키를 수동 목록에 합쳐 같은 원장 키를 한 번만 관리함. [getLedgerEntries](https://developers.stellar.org/docs/data/apis/rpc/api-reference/methods/getLedgerEntries)는 최대 200개씩 조회함
4. `max_markets`는 Registry 전체 마켓 수, `max_targets`는 중복 제거한 필수·선택 후보 수의 상한임. 초과하거나 주소 연결이 다르면 거래 제출 전에 중단함. XLM 수수료 한도는 별도로 관리해야 함

| 관리 대상 | 등록 및 해제 기준 |
|---|---|
| RepoMarket | 미상환 채무가 있으면 지정 또는 최초 차입자의 Position·PrincipalTimesStart·LastDraw를 등록함 |
| LendingVault | Cash·Debt·Accrual을 유지함. 채무가 있을 때 Position·HolderAccrual도 유지함. 지분 잔액·총공급량·보류 수수료는 존재할 때 관리함 |
| CollateralVault | Accounting에 자유 지분과 시장별 할당이 함께 저장됨. 공유 볼트는 한 번만 점검함 |
| PermissionAdapter | 승인 기록의 TTL만 관리함. valid_until을 바꾸거나 철회된 승인을 새로 만들지 않음 |
| ProtocolConfig | 1단계 담보의 Nav·LltvCap이 있으면 자동 추가함. Lending·Collateral·Ltv와 별도 정책은 설정 파일에 명시함 |

- 상환 후 다음 점검에서 차입자 채권 키를 제외함. 잔여 지분·보류 수수료와 마켓·볼트 인스턴스는 계속 점검함
- `.discovery.json`에 다음 시작 원장과 발견한 주소·키 수명 정보를 보존함. 재시작 시 같은 네트워크와 주소를 사용함. 설정 파일과 함께 백업함
- 최초 조회 이전의 지분 이동, 등록되지 않은 사용자 키, RPC 보관 범위 밖의 이벤트는 자동 탐색으로 보장되지 않음. 누락분은 검증된 원장 키를 `keys_xdr`로 보완함. 이벤트 시작 원장이 너무 오래되거나 탐색에 필요한 등록 정보가 보관된 경우 탐색이 중단됨. 이때 별도 수동 목록으로 필수 키를 먼저 복원하고 다시 점검함
- `optional_missing`은 미생성·정산·철회 등으로 조회되지 않은 선택 키의 수임. 직전 관측 이후 만료 경계를 지난 선택 키가 사라지면 `review_missing`에 기록하고 실패로 보고함. 삭제와 보관을 확인한 뒤 수동 복원 여부를 결정함
- 실제 Keeper는 TTL을 RPC와 CLI로 관리함. 별도 온체인 `keep_alive(holder)` 경로도 보완했으며 변경된 동작은 새 Wasm을 배포한 인스턴스에 적용됨

## 실행

저장소 루트에서 [통합 Rust 바이너리](../../crates/keepers/README.md)를 빌드함. 기존 JSON 설정과 CLI 키 별칭을 유지하고 실행 명령을 교체함. 조회는 Rust로 직접 수행하며 실제 거래 제출에 Stellar CLI가 필요함

```sh
cargo build --release --locked -p radius-keepers

# 읽기 전용 점검. 복원/연장이 필요하면 종료 코드 1
target/release/radius-keepers storage config/maintenance/storage-keeper.json

# CLI에 등록된 전용 비용 지급 계정의 별칭만 지정. 관리자 키는 필요하지 않음
export KEEPER_SOURCE=storage-keeper
target/release/radius-keepers storage config/maintenance/storage-keeper.json --execute
```

설정 파일을 작성해도 운영 Keeper가 자동 시작되지는 않음. 위 명령의 성공과 잔액을 확인한 뒤 상시 실행 서버에서 주기 실행을 설정합니다. 네트워크 최대 TTL은 배포 대상의 현재 설정으로 확인합니다.

## 주기 실행과 장애 대응

6시간마다 실행하려면 아래 cron 예시 또는 `--execute --watch 21600` 중 하나를 사용함. cron의 PATH에 `stellar` 경로가 필요함. 설정은 시작 시 읽으며 조치가 필요하거나 실패하면 반복을 중단함

```cron
0 */6 * * * cd /ABSOLUTE/PATH/radius-stellar && KEEPER_SOURCE=storage-keeper target/release/radius-keepers storage config/maintenance/storage-keeper.json --execute >> /ABSOLUTE/PATH/storage-keeper.log 2>&1
```

- 설정 파일 옆 `.status.json`의 `ok`, `checked_at`을 감시합니다. 실패뿐 아니라 보고서 갱신이 주기 이상 중단된 경우도 운영 알림 대상으로 연결합니다. 외부 알림 서비스 연결은 별도입니다.
- 잔액 부족·RPC 오류·네트워크 한도·키 목록 누락을 해결한 뒤 재실행합니다. 아직 아카이브되지 않은 항목은 연장하고, 아카이브된 항목은 복원합니다.
- `.lock` 파일로 동일 목록의 중복 실행을 막습니다. 강제 종료 후 lock이 남았다면 해당 프로세스가 종료되었는지 확인하고 lock만 삭제합니다. 실행 중에는 삭제하지 않습니다.
- 비용 지급 계정 하나에 여러 Keeper를 동시에 실행하지 않습니다. 비용 지급 계정에는 운영에 필요한 XLM을 유지합니다.
- 개별 실패는 보고서의 `failed` 대상과 CLI/RPC 수동 점검으로 확인합니다. CLI 실행 출력은 키 노출을 방지하기 위해 보고서에 기록하지 않습니다.

## 검증 범위

```sh
make test-storage-keeper
make protocol-test
```

Rust 테스트는 TTL보다 긴 기간 동안 반복 유지 호출 후 값·버전이 보존되는지 검사합니다. 실제 WASM 테스트도 같은 유지 경로를 실행합니다. [Rust Keeper 테스트](../../crates/keepers/src/storage/tests.rs)는 RPC·CLI 대역으로 복원 순서, 연장, 재검증, 일부 실패와 네트워크 불일치를 검사함

[12월 24일 Testnet 실행 기록](storage-testnet.ko.md)에서 실제 연장과 11월 모의 거래의 보관 항목 복원 결과를 확인할 수 있음

## 모의 Testnet · macOS 운영

- [설치 스크립트](install-testnet-macos.sh)가 검증된 설정·탐색 기록과 release 실행 파일을 사용자별 디렉터리에 복사함. 파일을 변경하거나 Git에서 업데이트해도 실행 중인 배포는 그대로임. 기존 설치를 덮어쓰지 않음
- 사용자 LaunchAgent가 로그인 시와 시스템 현지 시각 03시·09시·15시·21시 05분에 [실행 스크립트](run-testnet.sh)를 시작함. `--watch`와 cron을 함께 실행하지 않음. 로그아웃이나 전원 종료 중에는 동작하지 않음
- 모의 배포 전용 계정 `radius-ttl-testnet`은 관리자 권한 없이 TTL 거래만 제출함. 비밀키는 로컬 Stellar CLI에만 보관함. 운영 담당은 설치한 Mac의 로그인 사용자임
- 설정은 공개 Testnet RPC와 네트워크 패스프레이즈를 고정함. 신규 배포 1개에 한정하고 최대 12개 마켓과 300개 후보 키를 허용함. 이전 배포의 자동 유지는 포함하지 않음
- 연장 기준 100,000개는 원장당 5초 가정 시 약 5.8일임. 6시간 주기로 점검하고 7시간 이상 성공 기록이 없으면 다음 실행에서 경고함. 연장 목표는 500,000개임
- 계정의 초기 10,000 Testnet XLM에서 점검 시작 시 9,000 미만이면 중단함. 잔액 기준이며 개별 거래의 최대 비용을 제한하지 않음. 자동 충전하지 않음. 잔액 저하 시 담당자가 지출 내역과 대상 수를 확인함
- 실패 시 로컬 시스템 로그와 `incident.log`에 기록함. 60초와 120초 뒤에 원장부터 재조회함. 최종 실패 시 담당자가 RPC·잔액·누락 키와 잠금을 확인함. 다음 예약 시각에는 새로 실행함. 외부 알림과 별도 서버는 설정하지 않음
- `storage.json`과 `storage.json.discovery.json`을 함께 보존함. 원장 초기화 시 기존 키 복원을 중단하고 새 배포로 다시 확인함. 외부 SAC 잔액과 승인, 오라클 제공자의 데이터는 자동 등록 범위 밖임. 의도적으로 삭제한 키와 만료된 임시 항목은 복원하지 않음

설치한 Mac에서 실행 결과를 확인함. 대기 중에는 프로세스가 종료된 상태가 정상임

```sh
launchctl print "gui/$(id -u)/xyz.radius.storage-testnet"
cd "$HOME/Library/Application Support/xyz.radius.storage-testnet"
tail -5 runs.jsonl
jq '{ok, checked_at, discovery}' last-success.json
```

정기 실행을 중지하려면 아래 명령으로 서비스를 해제하고 다음 로그인 때 자동으로 등록되지 않도록 설정함. 설정과 키는 유지됨

```sh
launchctl disable "gui/$(id -u)/xyz.radius.storage-testnet"
launchctl bootout "gui/$(id -u)/xyz.radius.storage-testnet"
```

저장된 공개 증거의 복원 대상, 원장 키, TTL, 장부 및 승인 만료 결과를 오프라인에서 대조함

```sh
node --test config/maintenance/testnet-evidence.test.mjs
```
