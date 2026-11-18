# RepoMarket

P1·P2, 상환과 만기 유예 종료 후 부도를 관리합니다. Vault에 지급·정산을 요청하며 담보 청산 실행은 보류합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `open_position(holder, collateral, principal)`
- `repay(holder, payer)`
- `repay_accrued_at(holder, payer, as_of)` — 양측이 승인한 이자 계산 시각을 고정하는 실행 경로
- `repay_accrued(holder, payer)` — 기존 인터페이스. 원장 시간 변화로 중첩 승인 인자가 달라질 수 있어 새 클라이언트에서는 사용하지 않음
- `check_position(holder)`
- `check_margin(holder)`
- `liquidate(holder, liquidator, recipient, amount, claimant)`
- `amount_due(holder), accrued(holder), position(holder)`
- `mark_default(holder, by)`
- `settle_exhausted(holder)`

승인: 개시: Router + holder / 상환: payer / 발생이자 상환: payer + lender.

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
ProtocolConfig 포함 10개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

`MarketTerms.year_basis_days`는 ProtocolConfig의 대출 자산별 `day_count_basis`에서 읽은 360 또는 365를 저장합니다. ACT/360 또는 ACT/365 Fixed의 초 단위 단리와 최소 단위 올림을 개시·발생 이자 정산에 공통 적용합니다. 365는 윤년에도 분모를 365일로 유지하며 ACT/ACT가 아닙니다. Config·Factory·Market 생성자·공통 계산 함수에서 360/365 이외의 기준을 거부합니다. 생성 입력과 저장 구조 변경으로 기존 ABI와 호환되지 않습니다. 기존 배포의 동작은 자동 변경되지 않습니다.

공개 Testnet에서 기존 `repay_accrued`의 시뮬레이션 이후 실행 원장 시간이 달라져 `settle` 승인 인자가 불일치하는 실패를 확인했습니다. 콘솔은 원장의 최근 close time을 `as_of`로 고정해 `repay_accrued_at`을 호출합니다. 계산 시각은 개시 이후·실행 시각 이하여야 하며, 실제 실행도 만기 전 정상·미상환 포지션이어야 합니다. 고정 대여자는 해당 기준 시각까지의 이자로 정산하는 것에 공동 승인합니다. 기존 배포에는 이 함수가 없으므로 최신 WASM을 사용하는 별도 Factory·시장 배포가 필요합니다.

## 만기 유예와 보류 기능

- `grace_period`는 생성 요청의 초 단위 값이며 `maturity + grace_period`부터 부도 선언이 가능합니다. 0이면 만기부터 가능합니다.
- 유예 기간은 신규 대출이나 이자 계산 만기를 연장하지 않습니다. 전액 상환은 유예 중·부도 이후에도 가능합니다.
- `check_margin`은 담보 부족만 알리며 보충 기한이나 조기 부도를 만들지 않습니다.
- `liquidate`, `liquidation_threshold`, `settle_exhausted`는 `LiquidationNotSupported`로 거절하며 자산을 이동하지 않습니다.
- 기존 할인·ladder·보충 기한·우선권·step-in 청산 테스트는 제거하고 유예 경계·상환·청산 거절 테스트로 대체했습니다.

## 공개 마켓의 차입자 고정

`designated_borrower = None`이면 첫 성공 차입자를 instance storage에 고정합니다. `borrower()`는 개시 전 None, 이후 해당 주소를 반환합니다. 지정 차입자가 있으면 처음부터 지정 주소를 반환합니다.

다른 주소의 개시는 Ineligible로 거절합니다. 지급·Router 최종 검사가 실패하면 고정도 롤백되며, 성공 이후 상환해도 고정은 풀리지 않습니다. 동일 주소의 재개시·추가 차입은 이번 변경 범위가 아니며 기존 포지션 검사 정책을 유지합니다.
