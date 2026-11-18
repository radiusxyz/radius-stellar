# PermissionAdapter

외부 KYC 결과를 온체인 whitelist로 저장합니다. SAC 승인 조회는 ParticipantRegistry가 직접 수행합니다.

```text
외부 KYC 공급자 → 오프체인 동기화 주체
  → set_approval(participant, asset, valid_until) / revoke(participant, asset)
ParticipantRegistry → is_approved(participant, 기초 SAC)
```

- 생성자 `updater`: 기록·철회 권한 주소. 배포 시 고정하고 해당 주소의 승인을 요구합니다.
- `set_approval`: 참여자·기초 SAC별 승인 만료 시각(Unix 초)을 저장합니다. 미래 시각만 허용합니다.
- `revoke`: 즉시 삭제합니다. 이미 없는 항목의 철회도 가능합니다.
- `is_approved`: 미등록·만료이면 false. 정확히 만료 시각부터 거절합니다.
- 갱신·철회 시 `ApprovalUpdated` 이벤트를 남깁니다. 이는 updater의 기록이며 실제 KYC 증빙 검증을 대신하지 않습니다.
- 승인 정보는 persistent storage에 저장합니다. TTL 연장은 저장 보존 기간만 늘리며 KYC 유효기간은 늘리지 않습니다.
- 조회·갱신 시 TTL 연장. Keeper 목록에 코드·인스턴스와 Approval(participant, asset) 키를 포함해야 합니다. 미조회 항목 유지·복원은 외부 Keeper 역할입니다.

## 외부 연동 범위

현재 구현은 온체인 기록과 조회 인터페이스입니다. WisdomTree API 클라이언트·지갑 매핑·자동 동기화 서비스는 아직 없습니다. 테스트는 권한 있는 updater의 기록을 모의하며 실제 외부 KYC 확인을 의미하지 않습니다.

운영 전 공급자 API, 업데이트 주체, 허용할 승인 기간, 철회 지연 한도와 실패 시 재시도 정책을 확정해야 합니다. 오래된 승인 목록을 재등록하지 않도록 동기화 주체가 최신 공급자 상태를 확인해야 합니다. 서비스 장애 시 기록은 만료될 때까지만 유효합니다.

```sh
CARGO_TARGET_DIR=collateral_vault/target cargo test --manifest-path permission_adapter/Cargo.toml --locked --offline
make protocol-test
```
