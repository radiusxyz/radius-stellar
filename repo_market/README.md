# RepoMarket

P1·P2와 보충·부도·청산 상태를 관리합니다. Vault에 직접 지급·정산·담보 압류를 요청합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `open_position(holder, collateral, principal)`
- `repay(holder, payer)`
- `repay_accrued(holder, payer)`
- `check_position(holder)`
- `check_margin(holder)`
- `liquidate(holder, liquidator, recipient, amount, claimant)`
- `amount_due(holder), accrued(holder), position(holder)`
- `mark_default(holder, by)`
- `settle_exhausted(holder)`

승인: 개시: Router + holder / 상환: payer / 발생이자 상환: payer + lender / 청산: liquidator.

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
9개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

시장별 `MarketParams.year_basis_days`에 합의한 양의 정수(360·365 등)를 지정합니다. ACT/N 초 단위 단리와 최소 단위 올림을 개시·발생 이자·조기 부도 정산에 공통 적용합니다. 기준은 생성 후 고정되며 0은 거부합니다. 변경된 설정 ABI는 기존 배포와 호환되지 않아 새 배포가 필요합니다.
