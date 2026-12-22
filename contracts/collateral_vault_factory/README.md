# CollateralVaultFactory

보유자·자산별 Vault 배포와 주소 예측. 생성된 Vault의 출처도 기록합니다.

[구현 구조 HTML](../../docs/protocol-implementation.ko.html) · [전체 검증](../../docs/protocol-validation.json)

## 공개 인터페이스

- `vault_address(owner, asset)`
- `deploy(owner, asset)`
- `vault_of(owner, asset)`
- `vault_identity(vault)`

빈 볼트 배포에는 소유자 서명과 지원 자산이 필요함. 소유자의 SAC 보유 승인, 차입자 KYC/KYB와 신규 개설 중지 여부는 빈 볼트 배포를 막지 않음. 담보 이체에는 발행자 제한이 적용되며 신규 차입 시 ParticipantRegistry가 참여 자격을 검사함

## 계약 연결 검증

1. MarketFactory 주소를 미리 계산하고 ParticipantRegistry, RepoRouter, CollateralVaultFactory를 먼저 배포함
2. MarketFactory 생성자는 위 세 계약의 고정 주소를 대조함. 마켓 생성 시에는 담보 프로필과 MarketRegistry의 Factory 승인을 확인함
3. 볼트 배포 전에 MarketFactory의 `market_links()`, RepoRouter의 `router_links()`, ParticipantRegistry의 `market_factory()`, MarketRegistry의 `is_factory()`를 순차 조회함. 각 조회는 자기 저장소만 읽고 반환하므로 호출 중인 계약에 재진입하지 않음
4. 주소 불일치나 Factory 승인 철회 시 `InvalidConfig`로 배포를 거절함. 조회 실패 시에도 배포를 진행하지 않음. 정상 배포 시에만 정방향과 역방향 기록이 함께 남음

기존 계약에는 새 조회 함수가 없을 수 있으므로 새 버전을 사용하려면 네 계약의 WASM을 함께 배포해야 함. 기존 볼트와 등록 기록은 자동 이전되지 않음

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
9개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../../crates/repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.
