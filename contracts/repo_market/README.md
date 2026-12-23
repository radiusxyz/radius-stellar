# RepoMarket

P1·P2, 현재 발생 채무와 만기 이후 전액 상환을 관리합니다. 담보 청산은 등록된 RepoRouter를 거쳐 실행함

[구현 구조 HTML](../../docs/protocol-implementation.ko.html) · [전체 검증](../../out/protocol-verification/protocol-validation.json)

## 공개 인터페이스

- `open_position(holder, collateral, principal)`
- `repay(account, payer)`
- `check_position(holder)`
- `check_account_status(holder)` — 채무가 없으면 가격 조회 없이 통과
- `check_margin(holder)`
- `position_health(holder)`, `preview_liquidation(request)`, `settle_direct(request)`
- `debtOf(account), position(account)`
- `isMatured()` — 현재 시각이 만기 이상인지 조회
- `navAboveFloor()` — 저장된 기초 NAV 정책의 현재 충족 여부 조회
- `settle_exhausted(holder)`

기초 담보 마켓은 매번 `open_position`에서 차입자의 자격과 Factory가 등록한 담보 볼트의 SAC 승인을 독립적으로 확인함
사전 예치된 담보로 차입하거나 추가 잠금 없이 원금을 늘릴 때도 같은 조건을 적용함
볼트가 미승인이거나 조회가 실패하면 채무와 최초 차입자를 기록하기 전에 거절함

승인: 개시: Router + holder / 상환: payer 승인 (대리 상환 가능).

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
공용 계약까지 WASM으로 연결한 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../../crates/repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

`MarketTerms.year_basis_days`는 ProtocolConfig의 대출 자산별 `day_count_basis`에서 읽은 360 또는 365를 저장합니다. ACT/360 또는 ACT/365 Fixed의 초 단위 단리와 최소 단위 올림을 개시·발생 이자 정산에 공통 적용합니다. 365는 윤년에도 분모를 365일로 유지하며 ACT/ACT가 아닙니다. Config·Factory·Market 생성자·공통 계산 함수에서 360/365 이외의 기준을 거부합니다. 생성 입력과 저장 구조 변경으로 기존 ABI와 호환되지 않습니다. 기존 배포의 동작은 자동 변경되지 않습니다.


## 만기와 보류 기능

- `isMatured()`는 `ledger.timestamp() >= maturity`를 반환합니다. 조회는 상태 전환이나 별도 부도 기록을 만들지 않습니다.
- 정확한 만기부터 신규·추가 차입과 LendingVault 예치·mint를 거부하고 전액 상환을 허용합니다. 이자는 만기까지만 계산합니다.
- `liquidation_opens_at()`은 만기 + 유예 기간, `public_liquidation_opens_at()`은 여기에 대여자 우선 기간을 더한 시각을 반환함. 청산 실행은 아직 없으며 상환은 만기에 열림
- MaturityController, `default_at`, `declare_default`, `mark_default`는 제거했습니다. Ethereum `main`의 `07dd265`도 별도 부도 선언을 상환 전제조건으로 사용하지 않습니다.
- `check_margin`은 담보 부족만 알리며 보충 기한이나 부도 상태를 만들지 않습니다.
- `liquidation_threshold(holder)`는 생성 시 고정한 마켓 LLTV를 bps로 반환함
- `liquidation_status(holder)`는 P2, 현재 할당의 현금 가치, LTV와 LLTV, 청산 대상 여부를 반환함
- 판정은 `P2 × 10,000 > 담보 가치 × liquidation_ltv`를 사용함. 동률은 초과에 포함하지 않으며 표시용 LTV만 1bp 단위로 올림함
- 채무가 없으면 대상에서 제외함. 채무가 있는데 할당량이 0이면 LTV는 정의되지 않고 청산 대상이 됨. 양수 할당의 가격을 확인할 수 없으면 판정을 보류함
- [직접 청산](../../tests/integration/src/liquidation/README.md)은 Router 승인과 청산자 승인을 함께 검사함. 기존 `liquidate` 및 `settle_exhausted` 호출은 계속 거절함
- MarketParams에 `liquidation_ltv`·`grace_period`, MarketTerms에 `lender_priority_period`·`liquidation_discount_bps` 추가, MarketConfig.controller와 Position.default_at 제거로 ABI·저장 구조가 변경되었습니다. 기존 배포를 자동 업그레이드하지 않고 새 계약을 배포해야 합니다.

## 공개 마켓의 차입자 고정

`designated_borrower = None`이면 첫 성공 차입자를 instance storage에 고정합니다. `borrower()`는 개시 전 None, 이후 해당 주소를 반환합니다. 지정 차입자가 있으면 처음부터 지정 주소를 반환합니다.

다른 주소의 개시는 Ineligible로 거절합니다. 지급·Router 최종 검사가 실패하면 고정도 롤백되며, 성공 이후 상환해도 고정은 풀리지 않습니다. 만기 전 동일 주소의 추가 차입을 허용합니다. 만기 이후 신규 차입은 거부합니다.

## 차입 NAV 검사

첫 차입과 추가 차입 모두 원금 지급 전에 `navAboveFloor()`와 같은 검사를 실행합니다.

```text
RepoMarket.open_position
  → LendingVault.nav_policy()
  → PriceFeedAdapter.get_price()
  → 유효한 최신 가격 > 0 && 가격 >= floor
```

가격 누락·조회 실패·미래 시각·허용 시간 초과 또는 floor 미만이면 `NavUnavailable`로 거부하고 같은 거래의 담보 예치·잠금·상태 변경도 취소합니다. 공개 `navAboveFloor()` 조회는 가격 검사가 실패하면 false를 반환합니다. 모든 재담보 단계는 최하단에서 상속한 정책을 사용하며 하위 Market을 재귀 호출하지 않습니다.

이 검사는 신규 위험을 만드는 진입 조건입니다. 건전성 검사·상환·담보 보충·출금에는 NAV 게이트를 적용하지 않습니다. 남은 채무의 건전성은 FixedPriceAdapter와 엄격한 LTV 비교로 검사합니다.

## 채무 조회

`debtOf(account)`는 원금 + 현재까지 발생한 이자를 반환합니다. 이자는 만기까지만 계산하며 미차입·전액 상환 후에는 0입니다. ACT/360·365와 추가 차입의 가중 시작 시각을 적용하고 이자는 올림합니다. 만기 약정액은 `position(account).due`에 유지하며, 상환 후 포지션은 None입니다. 현재 채무 조회가 조기 상환을 허용하는 것은 아닙니다.

LV 총자산 평가는 자체 원금·가중 개시 시각으로 현재 발생 총채무를 내림 계산하고 발생 이자 수수료를 차감합니다. 차입자의 `debtOf`·만기 상환액 올림과 LV의 총자산 평가 내림은 용도가 다릅니다. Market으로 역호출하지 않으며 직접 기부는 지분 가치에 포함하지 않습니다.

## 상환(Repay)

Ethereum [repo-market v0.0.2](https://github.com/radiusxyz/repo-market/blob/v0.0.2/src/market/Market.sol#L325-L335)와 동일하게 만기 정각부터 전액 상환만 허용함. `repay(account, payer)`는 납부자 승인으로 약정액 P2를 정산하며 제3자도 납부할 수 있음

- **Ethereum과 차이**: 현재 비교 기준 `07dd265`의 `repay(account)`는 `_msgSender()`로 납부자를 확인합니다. Stellar는 `payer` 주소를 명시하고 `payer.require_auth()`로 승인합니다. 차입자 account의 승인은 필요 없습니다.
- 상환과 청산은 먼저 성공한 거래가 포지션을 삭제하므로 두 번째 거래는 채무를 다시 정산할 수 없음
- 만기 이전은 `NotMatured`, 채무가 없으면 `NoDebt`로 거부합니다.
- 금액 인자가 없고 부분 상환은 지원하지 않습니다.
- Registry 자격·NAV 검사를 하지 않습니다. 단, 현금 토큰 자체의 송금 제한은 우회하지 않습니다.
- payer의 승인된 토큰 transfer로 수납하므로 별도 approve는 필요 없습니다. 잔액 부족·송금 실패 시 전체 거래가 취소됩니다.
- 수납·포지션 삭제·잠금 해제 완료 후 `Repaid(holder, payer, amount)` → `PositionClosed(account)` 순서로 발행합니다. 후속 배치 실패 시 성공 이벤트도 취소됩니다. 종료 이벤트는 담보 인출 완료를 뜻하지 않습니다.
- 포지션과 이자 계산 보조 데이터를 삭제하고 LV 청구권을 정산한 뒤 담보 배정을 해제합니다. 담보 인출은 Router 경유로 수행하며 남은 관련 채무의 건전성을 검사합니다.
- Router 배치 `Repay(market)`은 기존대로 배치 holder의 본인 상환입니다. 대리 상환은 Market을 직접 호출합니다.

## 수수료 정산

상환 이자 × fee_bps / 10000을 내림하여, 생성 당시 고정한 fee_recipient로 즉시 전송합니다. payer는 원금+이자 전액을 내며 LV에는 수수료를 제외한 금액이 남습니다. 수수료가 양수이면 `FeePaid`를 발행합니다. 수령자 동결 등으로 수수료 전송만 실패하면 상환은 완료하고 수수료를 LV에 보류하며 `FeeDeferred`를 발행합니다. 보류 수수료는 누구나 `collect_fees()`를 호출해 고정 수령자에게 보낼 수 있고, 이때 `FeePaid`를 발행합니다. 후속 배치가 실패하면 상환·포지션 삭제·잠금 해제·이벤트 모두 취소됩니다. LV 자체를 수령자로 지정한 양수 수수료 정산은 거부합니다.

## Future TODO


- [ ] 중도 상환 도입 여부는 향후 검토함. 도입 시 대여자 공동 승인과 발생 이자 정산 기준 시각을 결정함. 현재 만기 전에는 공동 승인 여부와 관계없이 상환을 거절함

## 건전성 경계

최종 검사는 Ethereum처럼 `P2 × 10000 < 담보 가치 × borrow_ltv`일 때만 통과합니다. 동률은 거부합니다. U256 교차 곱으로 i128 금액의 곱셈 오버플로와 LTV 내림 오차를 피합니다. 출금 후 실패하면 같은 배치의 상환·잠금 해제·전송·성공 이벤트가 모두 취소됩니다.

## 연결 계약 배포 변경

Factory는 LendingVault에 `LendingTerms { apr, year_basis_days, fee_bps }`를 전달합니다. LV의 내부 현금·발생 채무 저장 구조와 지분 정밀도(현금 7자리 + offset 6 = 13자리)가 변경되므로 신규 배포·바인딩 갱신이 필요합니다. 기존 배포를 자동 업그레이드하지 않습니다.
