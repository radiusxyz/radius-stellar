# MaturityController

등록된 시장과 Controller 연결을 확인하고, 만기 + grace_period에 도달한 미상환 포지션의 부도 기록을 요청합니다. 조기 부도·청산 우선권 정책은 보류합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `declare_default(market, holder, by, claimant)`

승인: 유예 종료 이후 누구나 by 서명으로 선언할 수 있습니다. claimant 인자는 남아 있지만 현재 정책 판단에 사용하지 않습니다.

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
ProtocolConfig 포함 10개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.
