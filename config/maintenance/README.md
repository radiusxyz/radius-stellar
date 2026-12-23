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

ProtocolConfig 자산 목록에서 `Lending`, `Collateral`, `Ltv` enum 키를 자동 인코딩합니다. 다른 계약은 해당 계약의 **실제 저장 키**를 `keys_xdr`로 등록해야 합니다. 인스턴스 내부의 Admin·Policy 등은 별도 키로 등록하지 않습니다.

**계약 안에서 전체 persistent 키를 열거하는 기능은 없습니다. 이 Keeper도 미등록 키를 자동 발견하지 않습니다.** 전체 프로토콜 운영 시 Factory·Market·Vault·Router·Registry·Controller·Adapter를 모두 등록하고, 신규 Market/Vault 및 포지션·지분·할당·대리인 키가 생성될 때 배포/인덱싱 과정에서 목록을 갱신해야 합니다. 보관할 키 목록과 배포 메타데이터는 버전 관리·백업합니다. 현재 코드에는 자동 인덱서가 포함되지 않습니다.

RPC에 없는 항목은 아카이브/삭제/오타를 조회만으로 구별할 수 없습니다. 복원을 시도한 뒤 실제 존재와 TTL을 확인하며, 복원할 수 없으면 실패로 보고합니다. 임의 기본값을 넣어 손실을 숨기지 않습니다. 테스트넷 자체 초기화로 삭제된 데이터는 TTL 복원으로 되살릴 수 없습니다.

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

실제 배포 주소·키 목록·비용 지급 계정이 아직 설정되지 않았으므로 저장소 변경만으로 운영 Keeper가 시작되지는 않습니다. 위 명령의 성공과 잔액을 확인한 뒤 상시 실행 서버에서 주기 실행을 설정합니다. 네트워크 최대 TTL은 배포 대상의 현재 설정으로 확인합니다.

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

Rust 테스트는 TTL보다 긴 기간 동안 반복 유지 호출 후 값·버전이 보존되는지 검사합니다. 실제 WASM 테스트도 같은 유지 경로를 실행합니다. [Rust Keeper 테스트](../../crates/keepers/src/storage/tests.rs)는 RPC·CLI 대역으로 복원 순서, 연장, 재검증, 일부 실패와 네트워크 불일치를 검사함 **공개 네트워크에서 실제 아카이브를 만든 뒤 복원하는 운영 검증은 아직 실행하지 않았습니다.**
