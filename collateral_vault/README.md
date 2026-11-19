# CollateralVault

담보를 소유자별로 보관하고 최대 10개 시장에 배정합니다. 원본 토큰은 청산 전까지 이곳에 남습니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `deposit(amount)`
- `withdraw(amount)`
- `lock(market, amount)`
- `unlock(market)`
- `seize(market, recipient, amount)`
- `sync_balance()`

승인: 예치: owner / 인출·잠금: Router + owner / 해제·압류: 해당 Market.

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
9개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

출금은 `RepoRouter.withdraw(holder, market, amount)` 또는 배치로 요청합니다. CV는 자유 잔고까지만 전송하고, 호출이 반환된 뒤 Router가 관련 마켓의 최종 건전성을 검사합니다. 실패 시 토큰 전송도 취소됩니다.
