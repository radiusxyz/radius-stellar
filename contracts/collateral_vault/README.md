# CollateralVault 지분 회계

[구현 구조 HTML](../../docs/protocol-implementation.ko.html) · [전체 검증](../../docs/protocol-validation.json)

- 기준: repo-market v0.0.1의 CollateralVault 지분 발행·소각·환산 모델
- 지분: Radius Collateral Vault / rcVAULT
- 일반 전송 불가, 단일 owner가 전체 발행 지분 보유
- 이 구현은 전체 ERC-4626/SEP-41 인터페이스 적합성을 선언하지 않음

| 호출 | 단위·효과 |
| --- | --- |
| deposit(amount) | 기초 자산 수령, 내림 환산한 CV 지분 발행, 0지분 발행 거부 |
| withdraw(amount) | 기초 자산 지정, 필요한 자유 CV 지분 올림 소각 |
| redeem(amount) | CV 지분 지정, 자유 지분 소각 후 내림 환산한 자산 지급 |
| lock(market, amount) | 기초 자산 지정, 필요한 자유 CV 지분 올림 환산 후 잠금 |
| unlock(market) | 해당 마켓의 잠금 지분을 자유 지분으로 전환 |
| allocation / allocations / unencumbered | 현재 기초 자산 환산액을 내림 조회 |
| allocated_shares / free_shares / balance / total_supply | CV 지분 수량 조회 |
| seize(market, recipient, amount) | 마켓 배정 한도에서 지분 소각·기초 자산 전송, 현재 Market 청산 진입점은 미지원 |

## 환산과 회계

- 지분 소수점 = 기초 자산 소수점 + 6
- 7자리 SAC를 보관하는 CV는 13자리, 13자리 LV 지분을 보관하는 CV는 19자리
- 자산 → 지분 = 자산 수량 × (실제 지분 공급 + 10^6) / (실제 자산 잔고 + 1)
- 지분 → 자산 = 지분 수량 × (실제 자산 잔고 + 1) / (실제 지분 공급 + 10^6)
- 가상 항목 덧셈·곱셈·나눗셈은 U256, 실제 저장 수량은 i128
- 기부 등으로 발생한 순증가분은 기존 지분의 자산 가치에 반영
- 자유 지분 + 모든 잠금 지분 = 전체 공급량
- 자산 환산액 합계는 가상 지분·내림 때문에 실제 잔고보다 작을 수 있음
- 전액 회수 후에도 잠금 지분은 유지하여 Router가 채무 있는 마켓을 검사함
- 전 지분 환매 후 잔여 자산 가능, 0가치 자유 지분도 소각 가능

## 클로백 손실 배분

- 마지막 장부 잔액에서 실제 잔액을 뺀 순부족액을 볼트 단위로 정산함. 동기화 사이의 기부와 회수는 상계됨
- 회수 전 환율로 부족액에 해당하는 자유 지분을 올림 소각함. 자유 담보 가치보다 손실이 크면 자유 지분을 모두 소각함
- 남은 손실은 잠긴 지분의 공통 환율을 낮춰 마켓별 할당 비율로 반영함. 잠긴 지분 수량과 마켓의 채무는 그대로 유지함
- 자유 담보 50, A 100, B 150에서 80을 회수하면 초과 손실 30 중 A가 12, B가 18을 부담함. [검증 사례](../../tests/integration/src/vault_connector/README.md)
- 잔액과 지분 조회는 동기화 후 예상값을 반환함. `recorded_total`은 마지막으로 저장한 잔액임
- `sync_balance()` 또는 다음 입출금·잠금·해제·압류 시 장부에 반영함. 자유 지분 소각은 `ShareBurned`, 전체 잔액 차이는 `Synced`로 한 번씩 기록함
- 손실 정산에는 가격 조회와 LLTV가 필요하지 않음. 마켓의 차입 한도 검사는 별도로 진행함

## 승인과 호출 순서

- deposit: owner 승인 및 기초 토큰 전송 승인
- withdraw / redeem: 고정 Router 호출 승인 + owner 승인
- Router.withdraw / Router.redeem: CV 호출 종료 후 관련 Market 건전성 검사
- BatchAction.Redeem은 CV 지분 환매이며 LV 지분 환매가 아님
- 최종 검사 실패 시 소각·토큰 전송·앞선 배치 상태 변경 전체 취소
- 상환 후 unlock은 지분 해제만 수행하며 실제 담보 반환은 별도 호출
- CV 내부에서 Market을 호출하지 않아 CV → Market → CV 재진입을 만들지 않음

## Ethereum과 남는 차이

- EVC sub-account 대신 owner/asset별 CV 사용
- Market별 지분 잠금 장부와 Router 최종 검사 유지
- 상위 단계의 LV 지분도 CV로 감싸며 EVC 직접 담보 등록은 도입하지 않음
- 예치·출금의 수량 기반 API 유지, 별도 mint(shares)·수령자 지정·allowance 인터페이스 미제공
- 기존 배포의 자산 회계 저장 구조와 비호환, 신규 CV·연결 Factory·Router 배포 필요
- 자동 온체인 데이터 이관이나 기존 자산 이동을 수행하지 않음

## 검증

- 한국어 주석이 있는 계약 단위·1,000개 상태 전이 시퀀스 테스트
- 최대 금액·기부·회수·환산 내림/올림·0지분·비양도성·실패 소각 롤백
- 실제 WASM 상환 후 환매 및 미건전 환매의 최종 검사 롤백
- 공개 네트워크 지갑 서명·실제 발행자 연동 검증과 구분

## 저장소·실행

- 고정 연결은 instance, 지분 공급·자유 지분·배정 목록은 단일 persistent 회계 항목에 저장
- 회계 접근·keep_alive에서 TTL 연장, 회계 항목 누락 시 재초기화하지 않고 실패
- 업그레이드 함수 없음
- 전체 검증: `make protocol-test`
