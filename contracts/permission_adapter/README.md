# PermissionAdapter

**`is_address_whitelisted(participant, asset) -> bool`** 은 참여자와 기초 Stellar Asset Contract(SAC)의 조합에 유효한 KYC 승인이 있는지 반환함

[repo-market의 WisdomTreePermissionAdapter](https://github.com/radiusxyz/repo-market/blob/f9eee05ac91d3ffbcde9a289353c1365923e3615/src/permissions/WisdomTreePermissionAdapter.sol#L86-L91)는 토큰에 `isAddressWhitelisted(who, who, 0)`을 호출해 한 주소를 검사함. Stellar에서는 전송 없이 `participant` 한 명을 조회하며, 여러 자산을 하나의 어댑터가 관리하므로 `asset`으로 기초 SAC를 지정함

```text
외부 KYC 공급자 → 오프체인 동기화 주체
  → set_approval(participant, asset, valid_until) / revoke(participant, asset)
ParticipantRegistry → is_address_whitelisted(participant, 기초 SAC)
```

## 판정 기준

| 조회 함수 | 허용 조건 | 적용 시점 |
|---|---|---|
| `PermissionAdapter.is_address_whitelisted` | `Approval(participant, asset)` 기록이 있고 원장 시각이 `valid_until` 미만 | KYC 조회 시점 |
| `ParticipantRegistry.is_eligible` | 기초 SAC의 `authorized`와 KYC 조회가 모두 `true` | 차입자 및 일반 담보 수령 자격 검사 시점 |
| `ParticipantRegistry.can_borrow` 및 기존 `can_enter` | `openings_paused`가 `false`이고 `is_eligible`이 `true` | 지정 차입자 검사 및 최초·추가 차입 시점 |
| `ParticipantRegistry.can_lend` | 개설 허용 및 현금 SAC 승인만 필요함. 이 어댑터를 호출하지 않음 | 대여자의 마켓 생성 시점 |

- 등록된 LendingVault 지분의 기초 SAC는 [Registry](../participant_registry/README.md)가 확인함. 어댑터를 직접 호출할 때는 기초 SAC 주소를 사용함
- 미등록·철회·만료 시 `false`를 반환함. 만료 시각과 원장 시각이 같아지는 순간부터 거절함
- 기존 `is_approved`도 같은 저장 키와 판정 함수를 사용함. 새 Registry는 새 함수가 없거나 조회에 실패하면 자격을 거절함
- 새 어댑터 주소로 배포할 경우 이전 주소의 기록은 자동 이전되지 않음. 최신 KYC 상태를 확인해 다시 등록해야 함

## 코드 변경

- 새 배포의 생성자에서 `updater`와 `upgrade_admin`을 지정함
- [코드 교체](../../docs/contract-upgrades.ko.md)는 `upgrade_admin`의 제안과 최소 24시간 후 실행 승인이 필요함
- 호환되는 코드로 교체할 때 기존 주소와 KYC 만료 시각이 유지됨

## 기록 변경

- 배포 시 고정한 `updater`만 [`require_auth`](https://developers.stellar.org/docs/build/smart-contracts/example-contracts/auth)를 거쳐 승인·철회할 수 있음
- `set_approval`은 `asset`이 SAC이고 `valid_until`이 현재 원장 시각보다 큰 Unix 초일 때 승인 기록을 생성하거나 갱신함
- `revoke`는 즉시 기록을 삭제함. 이미 삭제한 항목도 다시 철회할 수 있음
- 승인·갱신·철회 시 `ApprovalUpdated` 이벤트를 남김. 철회 시 `valid_until`은 `0`임
- [Persistent storage와 TTL](https://developers.stellar.org/docs/build/guides/storage/choosing-the-right-storage)에 따라 저장 수명과 KYC 만료를 분리함. Keeper 관리 대상에 코드·인스턴스와 `Approval(participant, asset)` 키를 포함해야 함

## Testnet 조회 예시

새 함수가 포함된 어댑터의 주소와 조회할 참여자·기초 SAC 주소를 사용함. [Stellar CLI](https://developers.stellar.org/docs/tools/cli/stellar-cli)의 `--send=no` 옵션은 시뮬레이션 결과만 반환하므로 TTL 변경도 네트워크에 제출되지 않음

```sh
stellar contract invoke --network testnet --source "$SOURCE_ACCOUNT" \
  --id "$PERMISSION_ADAPTER" --send=no -- is_address_whitelisted \
  --participant "$PARTICIPANT" --asset "$BASE_SAC"
```

## Stellar 개발 자료

- [Stellar Asset Contract](https://developers.stellar.org/docs/tokens/stellar-asset-contract)와 [SDK의 `try_authorized`](https://docs.rs/soroban-sdk/latest/soroban_sdk/token/struct.StellarAssetClient.html#method.try_authorized)에서 발행자의 자산 사용 승인 조회 방법을 확인할 수 있음
- [Soroban 컨트랙트 간 호출 예제](https://developers.stellar.org/docs/build/smart-contracts/example-contracts/cross-contract-call)는 Registry가 어댑터를 호출하는 구조를 이해하는 데 유용함
- [SEP-12 KYC API](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0012.md)는 향후 오프체인 고객 정보 연동을 위한 참고 자료임. `is_address_whitelisted`는 이 프로젝트의 Soroban 함수임

## 외부 연동 범위

- WisdomTree API 클라이언트·지갑 매핑·자동 동기화 서비스는 미구현 상태임
- 공급자 쪽에서 승인을 철회해도 온체인에는 `revoke`가 반영되거나 승인 기간이 만료될 때까지 기존 기록이 유효함
- 운영 전 공급자 API, 동기화 주체, 승인 기간, 철회 지연 한도와 재시도 정책을 확정해야 함

## 로컬 검증

테스트에서는 updater가 기록한 승인 결과를 사용함. 외부 공급자에 실제 KYC 상태를 조회하지 않음

```sh
CARGO_TARGET_DIR=target cargo test --manifest-path contracts/permission_adapter/Cargo.toml --locked --offline
make protocol-test
```
