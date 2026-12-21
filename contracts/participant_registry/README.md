# ParticipantRegistry

신규 진입 정책과 참여 자격을 관리합니다. SAC 보유 승인과 외부 KYC 온체인 기록을 모두 요구합니다.

```text
can_enter(participant, asset) -> Result<(), Error>
├─ openings_paused() → Paused
└─ is_eligible(participant, asset)
   ├─ 등록 LV 지분이면 기초 SAC로 해석
   ├─ SAC.authorized(participant) 직접 조회
   └─ PermissionAdapter.is_address_whitelisted(participant, 기초 SAC)
      └─ 미등록·만료·철회·조회 실패 → Ineligible
```

- `__constructor(admin, factory, permission_adapter)`: 관리자·Factory·어댑터 주소를 고정합니다.
- `is_eligible`은 pause와 무관한 자격 조회입니다. `can_enter`는 pause를 먼저 검사합니다.
- `pause_openings`는 Registry 관리자, `set_delegate`는 참여자 자신의 승인이 필요합니다.
- Factory는 대여자의 대출 자산과 지정 차입자의 기초 담보로 can_enter를 호출합니다. None이면 차입자 사전 검사를 생략합니다.
- Router와 Market은 실제 차입자의 담보 자격을 다시 검사합니다. 대여자에게 WTGXX 담보 승인을 추가로 요구하지 않습니다.
- 지분 수령 등 기존 is_eligible 경로에도 SAC와 KYC 조건이 적용됩니다. 토큰 전송의 발행자 제한을 우회하지 않습니다.
- 상환·담보 배정 해제에는 can_enter를 추가하지 않습니다. KYC 철회 뒤에도 기존 채무 상환은 가능합니다.
- PermissionAdapter는 SAC 승인을 대신하지 않습니다. 실제 WisdomTree API·지갑 매핑·자동 동기화는 미구현입니다.
- 새 Registry는 `is_address_whitelisted`가 없는 어댑터에 연결되면 자격을 거절함. 배포 전에 어댑터의 WASM 명세에서 해당 함수를 확인해야 함
- Keeper에 승인 키 목록을 등록해야 함

[PermissionAdapter 운영 범위](../permission_adapter/README.md) · [구현 그림](../../docs/protocol-implementation.ko.html)

```sh
make protocol-test
```

Soroban 테스트 환경에서 실제 11개 핵심 WASM과 오류·권한·철회·만료·상환 경로를 검증합니다. 실제 네트워크 또는 KYC 공급자 검증은 별도입니다.
