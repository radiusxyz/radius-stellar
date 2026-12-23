# 청산 실행과 로컬 검증

- [청산 통합 테스트](mod.rs)는 로컬 Soroban SDK 원장에서 실행함
- 직접 청산에는 새 Router·Market·Vault·가격 어댑터가 필요함. 기존 배포본의 누락된 필드를 0으로 채우지 않음
- [가격 경계 테스트](../market_pricing/pricing.rs)에는 고정 가격과 모의 가격 피드를 사용함. 공개 네트워크의 NAV와 지갑 서명은 검증 범위에서 제외함

## 실행 순서

```text
RepoRouter.preview_liquidation(market, request) → 지급액·수령량 조회
RepoRouter.liquidate(market, request)
  ├─ 청산자 승인 및 등록된 Market·Vault·Registry 연결 확인
  └─ RepoMarket.settle_direct(request)
       ├─ 채무·사유·우선권·가격·수령 자격·서명 한도 재검사
       ├─ CollateralVault.collect_lower → 하위 LendingVault.withdraw
       ├─ LendingVault.settle_direct → 현재 마켓 지분 소각 및 현금 수납
       ├─ CollateralVault.seize → 해당 할당 안에서 담보 이전
       └─ 수수료 지급 또는 보류 → 포지션 삭제 → 잔여 할당 해제 → 이벤트
```

각 호출이 반환된 뒤 다음 호출을 수행함. 하위 담보는 상위 마켓이 하위 마켓에 직접 조회함. 가격 어댑터가 마켓에 다시 진입하지 않음. 수수료 전송 실패는 보류금으로 기록하고 필수 정산 단계가 실패하면 거래 전체를 원복함

## 검사 조건

| 이슈 | 필드와 시점 | 검증한 내용 |
| --- | --- | --- |
| #85 | 정책 변경과 마켓 생성 시 `liquidation_ltv` | 차입 LTV 초과, 기초 담보 상한 이하, 할인율과 합계 10,000bps 이하. 상한을 낮춰도 기존 마켓은 유지하며 새 재담보 마켓은 상속값이 상한을 넘으면 거절함 |
| #86 | 평가 시 `position_health(holder)` | 7자리 SAC 가격 비율과 13자리 지분을 분수로 비교함. 차입은 한도 미만, 담보 부족은 LLTV 초과일 때만 성립함. 두 건강도는 10,000bps가 경계이며 조회용 내림값을 판정에 쓰지 않음 |
| #87 | 실행 시 `holder`, `liquidator`, `recipient` | 자기 청산을 금지함. 담보 부족 시 대여자 우선 기간이 없음. 만기 미상환은 유예 종료부터 대여자, 우선 기간 종료부터 적격 제3자에게 허용함 |
| #88 | 청산 승인 시 `max_cash`, `max_shares`, `min_seized` | 모두 0 이상임. 현금 부족, 수령 승인 철회, 서명과 다른 수령인, 최저 수령량 미달 및 중복 정산을 거절함 |
| #89 | 수납 시 `lower_cash + share_payment + cash = due` | 하위 현금을 먼저 적용하고 남은 채무에만 담보 할인을 적용함. 현재 마켓에서 소각할 지분은 올림, 인정할 현금 가치는 내림함 |
| #91 | 정산 후 포지션·현금·지분·보류금 | 전액 충당 후에만 채무를 지움. 수수료 9의 수령 승인이 복원되면 한 번만 지급함 |

## 환산과 정산 예시

- 기초 담보 가치는 수량 × 담보 가격 ÷ 현금 가격으로 계산함. 실제 가격이 필요한 경로는 누락·오래된 가격을 거절함
- 하위 마켓 가치는 인출 가능 현금 + min(수수료 차감 후 발생 채권, 하위 담보 가치)임. 채무가 없으면 현금만 반영함
- 잠근 지분의 가치는 지분 수량 × (하위 마켓 가치 + 1) ÷ (지분 공급량 + 1,000,000)임. 가상 자산과 지분은 최소 단위 기준이며 공급량 0이면 가치도 0임
- 만기 유예 종료 후 하위 현금만으로 완납할 수 있으면 가격을 조회하지 않고 만기 경로로 처리함
- 아래 표는 `lender_redemption_and_borrower_release_across_shortfalls`의 최소 단위 기준임. 현금 공급 100,000, 원금 9,000, P2 9,090, 할인율 2%, 수수료 0을 적용함

| 청산 전 할당 | 청산자 현금 납입 | 담보 수령 | 해제된 자유 담보 | 정산 후 할당·채무 | 대여자 전량 환매 | 볼트 잔여 현금 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10,000 | 9,090 | 9,275 | 725 | 0 | 100,089 | 1 |
| 9,000 | 9,090 | 9,000 | 0 | 0 | 100,089 | 1 |
| 0 | 9,090 | 0 | 0 | 0 | 100,089 | 1 |

- 지분 환매 내림으로 현금 1단위가 볼트에 남음
- 담보가 0이면 청산자가 `min_seized = 0`을 명시하고 전액을 부담해야 함. 납부자가 없으면 채무가 남음. 별도 상각은 지원하지 않음
- 3단계는 손실 전파와 회복을 확인한 뒤 최상위 마켓을 청산하고 하위 두 마켓의 P2가 유지되며 각각 상환되는지 확인함. 청산은 독립된 Router 호출이며 기존 차입 배치에는 포함하지 않음

## 재현

저장소 루트에서 다음 명령을 실행함

```sh
make protocol-build
cargo test --offline --locked -p radius-integration-tests --lib test::liquidation
cargo test --offline --locked -p radius-integration-tests --lib test::market_pricing::pricing
cargo test --workspace --lib --offline --locked
npm run console:test
```
