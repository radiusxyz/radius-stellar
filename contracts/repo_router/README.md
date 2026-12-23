# RepoRouter

개시의 자격·만기·예치·잠금·시장 개시·최종 담보 검사를 한 트랜잭션에 실행합니다.

[구현 구조 HTML](../../docs/protocol-implementation.ko.html) · [통합 테스트와 완료 기준](../../tests/integration/src/repo_router/README.md)

## 공개 인터페이스

- `open(holder, market, deposit_amount, collateral, principal, maturity)`
- `top_up(holder, market, deposit_amount, amount)`
- `withdraw(holder, market, amount)`

- 개설 거래는 보유자가 `open` 호출과 하위 예치·잠금·차입을 함께 승인함. 사전 예치한 자유 담보를 사용할 때는 `deposit_amount`에 0을 전달할 수 있음
- 최초 및 추가 차입에는 [차입자 자격](../participant_registry/README.md)을 적용함. 현금 대여자 자격은 담보 차입에 사용할 수 없음
- 기초 SAC 담보는 Market이 지급 전에 볼트 승인을 검사하고, Router가 최종 한도 검사 후 차입자와 볼트의 자격을 다시 확인함. 지분 담보에는 기초 SAC의 볼트 승인을 요구하지 않음
- `top_up`은 미등록 마켓에 `UnknownMarket`, 상환할 포지션이 없으면 `NoPosition`, 포지션이 있으나 담보 볼트를 찾지 못하면 `NoCollateral`을 반환함
- 개설 중지나 가격 조회 실패 중에도 기존 채무의 보충과 만기 상환이 가능함. 담보가 동결된 상태에서는 상환을 먼저 실행하고 전송 승인 복원 후 인출함. 둘을 같은 배치로 묶으면 인출 실패 시 상환까지 취소됨

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
로컬 WASM 검증과 실제 지갑·발행자 연동 검증은 별도로 진행함
공통 오류 코드는 [repo_types](../../crates/repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

## 사용자 구성 배치

`batch(holder, actions: Vec<BatchAction>)`는 1~16개의 작업을 순서대로 실행합니다.
모든 수량은 토큰 최소 단위이며, 주소는 등록된 시장 주소입니다.

| 작업 | 의미 |
| --- | --- |
| `Deposit(market, amount)` | 해당 시장의 담보 자산을 본인의 Vault 자유 잔고에 예치 |
| `Lock(market, amount)` | 자유 잔고를 해당 시장에 할당 |
| `Open(market, principal, maturity)` | 이미 할당한 담보로 대출 개시 |
| `Repay(market)` | 본인의 잔여 채무 전액을 본인이 상환 |
| `Withdraw(market, amount)` | 본인의 Vault 자유 잔고를 인출 |

개시 예: `[Deposit(M1, 10000), Lock(M1, 10000), Open(M1, 9000, maturity)]`.
상환·인출 예: `[Repay(M1), Withdraw(M1, 10000)]`.
담보 보충 예: `[Deposit(M1, 100), Lock(M1, 100)]`.

- holder는 전체 작업 목록과 하위 호출을 포함한 승인 트리에 서명합니다.
  Vault 소유자·자산·Factory 등록 시장·Router 바인딩을 검증하고,
  각 계약의 기존 승인 및 SAC 제한도 유지합니다.
- 신규 개시는 pause·자격·만기를 검사합니다. 상환·부분 보충·자유 잔고 인출은
  openings pause와 독립적입니다. 부도 포지션에 대한 추가 Lock은 금지합니다.
- 출금은 Router.withdraw 또는 batch의 Withdraw를 사용합니다. CV 직접 출금은 고정 Router 승인 없이는 거부합니다.
- 변경 전후 CV 배정 목록과 요청 마켓의 합집합을 검사합니다. 출금·신규/추가 차입이 있으면 기존 미상환 포지션도 check_account_status 실패 시 전체 취소합니다.
- 최종 자격 검사는 이번 배치에서 `Open`을 실행한 기초 담보 볼트별로 한 번 수행함. 승인 철회나 조회 실패 시 앞서 지급된 현금, 할당, 채무와 최초 차입자 지정이 함께 취소됨. 상환과 잠금 해제에는 개설 자격 검사를 적용하지 않음
- 모든 CV 호출이 종료된 뒤 Router → Market → CV 조회 순으로 검사하여 재진입을 피합니다.
- 포지션 없음·채무 0은 가격 조회 없이 통과합니다. 채무가 있는 경우 가격 오류도 출금·차입 거래를 거부합니다.
- 상환·보충만 있는 거래는 가격 검사를 하지 않습니다. 보충 후 부족이 남아도 허용하며 별도 check_margin 호출로 부족 여부를 점검합니다. 보충+출금은 강제 검사 대상입니다.
- 이 검사는 해당 거래가 접근한 CV에 연결된 마켓을 대상으로 하며 사용자의 모든 CV를 전역으로 검사하지 않습니다.
- 포지션 없는 Lock만 남기는 배치는 거부합니다. 잠긴 담보는 Withdraw로 인출할 수
  없으며 상환 후 해제되어야 합니다. 중간 호출이나 최종 검사 실패는 전체를 롤백합니다.
- Radius의 지원 작업만 조합합니다. 외부 임의 계약 호출·타인 대신 상환·LendingVault
  현금 예치/지분 환매·중간 권한 검사 연기는 이 인터페이스의 범위가 아닙니다.
- 로컬 전체 WASM 통합 테스트로 검증했습니다. 기존 배포에는 자동 반영되지 않으며
  새로운 Router를 사용하는 배포 구성이 필요합니다. 16개 제한은 네트워크 자원 한도
  내 실행을 보장하지 않으므로 실제 서명 전 시뮬레이션이 필요합니다.

## 클로백 후 공유 볼트 평가

1. 발행자가 SAC 잔액을 회수한 뒤 누구나 `sync_and_assess(holder, collateral)`를 호출할 수 있음. SAC 자동 콜백은 없음
2. Router가 Factory에서 정식 볼트를 조회하고 `recorded_free()`와 `sync_balance()`로 장부의 순부족액과 자유 담보 부담액을 계산함
3. 할당 손실이 있을 때만 볼트 호출을 마친 뒤 등록된 마켓별 `liquidation_status(holder)`를 조회함. 볼트가 마켓을 역호출하지 않음
4. 반환값 `VaultAssessment`의 `shortfall`은 전체 부족액, `free_loss`는 자유 담보 부담액, `allocation_loss`는 초과 손실임
5. `markets`의 키는 마켓 주소임. 빈 맵은 이번 정산에서 할당 손실이 없어 평가를 생략했다는 의미임. 개별 값이 `None`이면 해당 마켓은 미평가 상태임
6. 이미 잔액을 동기화했거나 가격이 복구된 경우 `assess_vault(holder, collateral)`로 현재 할당 전체를 다시 평가함

[두 대여자의 LLTV 비교](../../tests/integration/src/vault_connector/clawback.rs#L57) · [10개 마켓 평가](../../tests/integration/src/vault_connector/limits.rs#L7)

## 직접 청산

- `preview_liquidation(market, request)`로 가격·자격·납부액을 조회함
- `liquidate(market, request)`에서 청산자 승인을 받고 등록 주소와 납부 조건을 다시 확인함
- 신규 차입 중지와 독립적으로 실행함. 청산은 단일 호출이며 기존 `batch`에 추가하지 않음
- [서명 한도, 환산식 및 검증 결과](../../tests/integration/src/liquidation/README.md)
