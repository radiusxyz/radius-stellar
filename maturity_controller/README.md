# MaturityController

만기 또는 보충 기한 도달을 확인하고 통지 기간의 청구권자·대리인 권한을 검증합니다. Market이 직접 ladder 상태를 보관합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `declare_default(market, holder, by, claimant)`

승인: 통지 기간: 현재 청구권자·대리인 / 이후: 누구나 (by 서명).

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
9개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.
