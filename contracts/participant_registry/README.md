# ParticipantRegistry

같은 지갑도 거래에서 맡는 역할에 따라 자격을 다르게 검사함

| 역할 | 검사 시점 | 허용 조건 |
| --- | --- | --- |
| 대여자 | 마켓 생성 시 `can_lend(lender, cash)` | 신규 개설 허용 및 현금 SAC의 `authorized(lender) == true` |
| 고정 대여자 | 자신의 LendingVault 지분 수령 시 `is_lender_eligible(lender, cash)` | 현금 SAC 승인만 검사함. 담보 승인이나 KYC로 대신할 수 없음 |
| 지정 차입자 | 마켓 생성 시 `can_borrow(participant, asset)` | 신규 개설 허용 및 기초 담보 SAC 승인과 유효한 KYC/KYB 기록 |
| 실제 차입자 | 최초 개설 및 추가 차입 시 `can_borrow(participant, asset)` | 지정 여부와 관계없이 같은 차입 조건을 다시 검사함 |
| 기초 담보 볼트 | 지급 전과 Router 최종 검사 시 `is_vault_authorized(vault, collateral)` | 해당 담보 SAC의 `authorized(vault) == true` |

볼트 주소는 Factory에서 조회함. 볼트 승인 조회는 주소의 보유 자격만 확인하며 볼트에 별도 KYC/KYB 기록을 요구하지 않음
차입자와 볼트의 승인 상태는 서로 대체할 수 없음. 조회가 실패하면 새 지급을 거절함

### 대여자 승인과 실제 전송

| 동작 | 승인 주체 및 조건 | 신규 개설 중지 시 |
| --- | --- | --- |
| 마켓 생성 | 대여자 서명과 현금 SAC 승인 | 차단 |
| 현금 예치·지분 발행 | 고정 대여자 서명과 현금 SAC 승인, 별도 operator가 있으면 추가 서명, 만기 전 NAV 검사 | 기존 마켓에서는 허용 |
| 고정 대여자가 자기 지분을 받거나 돌려받음 | 전송 경로의 소유자 또는 위임 권한을 검사하고 수령자의 현금 SAC 승인을 확인함 | 지분 수령 허용 |
| 지분 환매·현금 인출 | operator 서명, 타인 지분이면 allowance 필요. 현금 수령자의 SAC 전송 제한과 가용 유동성 적용 | 허용 |

네 동작에 대여자 KYC/KYB 기록을 요구하지 않음. 대여자는 현금 청구권을 보유하며, 실제 기초 담보를 받으려면 별도로 해당 자산의 전송 조건을 충족해야 함

### 역할 전환과 운영

- 대여자에게 Radius 사전 등록을 요구하지 않음. 마켓 생성 서명, 고정 대여자만 예치·발행할 수 있는 제한, NAV 및 만기 검사는 유지함
- 지분을 담보로 차입할 때는 해당 지분의 기초 담보 SAC로 차입 자격을 검사함. 다른 지분 수령자는 기존 기초 담보 자격 검사 또는 해당 지분의 정식 CollateralVault 검사를 거침
- `is_eligible`은 개설 중지와 무관하게 기초 담보 승인과 PermissionAdapter 기록을 함께 검사함. 기존 `can_enter`는 `can_borrow`와 동일하게 동작함
- 개설 중지나 KYC 만료만으로 기존 채무의 상환과 할당 해제를 막지 않음. 실제 자산 이전에는 발행자의 전송 제한이 적용됨
- 승인 기록은 주소와 기초 SAC별로 하나임. 개인 KYC와 법인 KYB를 별도 필드로 구분하지 않음. WisdomTree API 자동 동기화는 미구현임
- 어댑터 조회 실패·미등록·철회·만료 시 차입을 거절함. Keeper에 승인 키 목록을 등록해야 함
- 기존 배포에는 새 함수가 자동 반영되지 않음. 새 Registry와 이를 호출하는 Factory, Router, Market을 함께 배포해야 함

[PermissionAdapter 운영 범위](../permission_adapter/README.md) · [구현 그림](../../docs/protocol-implementation.ko.html)

```sh
make protocol-test
```

Soroban 테스트 환경에서 실제 11개 핵심 WASM과 오류·권한·철회·만료·상환 경로를 검증합니다. 실제 네트워크 또는 KYC 공급자 검증은 별도입니다.
