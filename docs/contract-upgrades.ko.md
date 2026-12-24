# 다음 배포의 컨트랙트 변경 권한

**기존 마켓의 약정과 자산을 보관하는 코드는 고정함**
새 배포에서 외부 연동 두 곳만 같은 주소로 코드를 교체할 수 있음. 이전 배포에는 이 기능이 추가되지 않음

| 대상 | 승인 주체 | 최소 대기 | 적용 범위 |
|---|---|---|---|
| PermissionAdapter | 배포 시 지정한 `upgrade_admin` | 24시간 | 같은 주소를 조회하는 Registry의 KYC/KYB 판정 |
| NavOracle | 현재 `owner` | 24시간과 `source_delay` 중 긴 값 | 이 주소를 참조하는 마켓과 볼트의 NAV 조회 |
| MarketFactory | 배포 시 지정한 `code_admin` | 24시간 | 활성화 이후 생성한 RepoMarket과 LendingVault의 WASM 쌍 |
| RepoMarket · LendingVault · CollateralVault | 교체 권한 없음 | 해당 없음 | 인스턴스별 코드 고정 |
| MarketFactory · CollateralVaultFactory 자체 | 교체 권한 없음 | 해당 없음 | Factory의 로직과 담보 볼트 배포용 해시 고정 |

## 최초 배포

- 모의 배포 스크립트의 `STELLAR_CODE_ADMIN`, 콘솔 초기 설정 JSON의 `codeAdmin`에 관리자 공개 주소를 지정함
- G 계정 또는 권한을 행사할 수 있는 C 컨트랙트 주소를 사용함. 생략하면 모의 자산 발행자 계정을 사용함
- 배포 도구는 이 주소를 두 코드 관리자와 NavOracle 소유자로 사용함. KYC 기록 담당자 `updater`는 발행자 계정으로 유지함
- 운영 배포 전에는 별도 다중서명 관리자와 복구 절차를 준비함. 다중서명은 컨트랙트에서 강제하지 않음. 고정 관리자 주소는 계정 내부 서명자 교체가 가능하도록 선택함
- 새 콘솔 배포 형식은 v5임. 기존 v4 마켓은 이전 생성 함수를 계속 사용함. 콘솔 형식과 Factory의 코드 버전은 별도임
- 신규 배포는 별도 경로에 기록함. 기존 주소록, 미상환 포지션, KYC 기록은 자동 이전되지 않음

## 어댑터의 코드 교체

1. 대상 네트워크에 새 WASM을 업로드하고 반환된 해시를 검토한 빌드의 SHA-256과 대조함
2. 관리자가 `propose_upgrade(wasm_hash)`에 서명함. 빈 해시, 현재 해시, 중복 제안은 거절됨
3. `pending_upgrade()`에서 해시와 실행 가능 시각 `ready_at`을 확인함. 원장 시각 기준 Unix 초를 사용함
4. 관리자가 `cancel_upgrade()`로 취소하거나, 대기 후 같은 해시로 `execute_upgrade(wasm_hash)`에 다시 서명함. NavOracle 소유권 인수가 완료되면 이전 제안은 취소됨
5. 실행 뒤 같은 주소의 코드 해시, 제안 소멸, KYC 만료 시각, 활성 가격원과 NAV를 확인함. 제안·취소·실행 이벤트는 각각 `UpgradeProposed`, `UpgradeCancelled`, `UpgradeExecuted`임

[Soroban SDK의 코드 교체 함수](https://docs.rs/soroban-sdk/29.0.1/soroban_sdk/deploy/struct.Deployer.html#method.update_current_contract)는 같은 컨트랙트의 실행 코드를 바꿈. 생성자를 다시 호출하지 않음

- 교체 전 저장 키·자료형, 공개 함수, 권한 검사와 다음 교체 경로의 호환성을 확인함. 자동 데이터 변환과 자동 복구는 제공하지 않음
- 공유 어댑터가 바뀌면 기존 마켓의 자격·가격 조회 결과도 달라질 수 있음. 교체 전 신규 차입, 상환, 인출, 청산에 미치는 영향을 확인함
- 일상적인 KYC 등록·철회에는 `set_approval`과 `revoke`를 사용함. 가격원만 바꿀 때는 기존 가격원 제안·승인·활성화 절차를 사용함

## 새 마켓의 코드 버전

1. `active_code()`로 현재 버전과 두 해시를 확인함. 최초 버전은 1임
2. `propose_code(code)`에 `version = 현재 버전 + 1`, `market_hash`, `vault_hash`를 함께 전달함. 두 해시는 서로 달라야 하며 최소 하나가 바뀌어야 함
3. `pending_code()`의 두 해시와 `ready_at`을 확인함. 두 WASM의 원장 등록 여부와 생성자 서명, 마켓 생성·만기 상환 테스트를 확인함
4. 관리자가 `cancel_code()`로 취소하거나 대기 후 제안과 동일한 값으로 `activate_code(code)`를 호출함
5. 대여자가 `create_market_at_version(request, version)`에 서명함. 실행 시 버전이 바뀌면 거절됨. 기존 `create_market(request)` 호출은 실행 시점의 활성 버전을 사용함
6. `market_code(market)`의 생성 당시 버전과 해시를 실제 두 주소의 실행 코드와 대조함. Storage Keeper의 자동 탐색은 활성 코드와 마켓별 `DeployedCode` 기록을 관리함

**실패 대응**
Factory는 활성화할 때 두 WASM의 업로드 여부나 ABI 호환성을 보증하지 않음. 잘못된 조합이면 신규 생성이 실패할 수 있으며 배포와 등록은 함께 취소됨. 해시만 누락된 경우 일치하는 코드를 업로드함. 잘못된 조합은 검증된 이전 해시 쌍을 다음 버전으로 제안하고 대기 후 활성화함. 이미 생성한 인스턴스의 코드는 그대로 유지됨

## 검증 범위

- [WASM 통합 테스트](../tests/integration/src/upgrades.rs)에서 관리자 권한, 시간 경계, 소유권 이전, 미등록 해시, 버전 불일치, 생성 실패 복구와 기존 대출의 상환·환매를 확인함
- 테스트용 새 WASM은 같은 구현에 별도 메타데이터를 추가해 해시를 변경함. 실제 업무 로직이 달라지는 릴리스와 저장 구조 이전은 해당 버전별로 검증해야 함
- [콘솔 테스트](../scripts/console/deployment.test.mjs)에서 빌드한 13개 WASM의 코드 교체 호스트 함수 포함 여부와 생성자 인자를 검사함

```sh
make build
cargo test --locked --offline -p radius-integration-tests --lib test::upgrades
cargo test --locked --offline -p radius-keepers
npm run console:test
```
