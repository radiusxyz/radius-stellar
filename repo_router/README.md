# RepoRouter

개시의 자격·만기·예치·잠금·시장 개시·최종 담보 검사를 한 트랜잭션에 실행합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `open(holder, market, deposit_amount, collateral, principal, maturity)`
- `top_up(holder, market, deposit_amount, amount)`

승인: 개시·보충: holder 승인 트리.

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
9개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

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
- 사용자가 검사 대상을 지정하지 않습니다. Router가 접근한 Vault의 모든 할당과
  직접 호출한 시장을 추적합니다. 실제 잔고 동기화 후 신규 대출은 최종 LTV를
  강제하고, 기존 활성 포지션은 check_margin으로 치유 기간을 갱신합니다.
  부분 보충 후 여전히 부족하다는 이유만으로 거래를 거부하지 않습니다.
- 포지션 없는 Lock만 남기는 배치는 거부합니다. 잠긴 담보는 Withdraw로 인출할 수
  없으며 상환 후 해제되어야 합니다. 중간 호출이나 최종 검사 실패는 전체를 롤백합니다.
- Radius의 지원 작업만 조합합니다. 외부 임의 계약 호출·타인 대신 상환·LendingVault
  현금 예치/지분 환매·중간 권한 검사 연기는 이 인터페이스의 범위가 아닙니다.
- 로컬 전체 WASM 통합 테스트로 검증했습니다. 기존 배포에는 자동 반영되지 않으며
  새로운 Router를 사용하는 배포 구성이 필요합니다. 16개 제한은 네트워크 자원 한도
  내 실행을 보장하지 않으므로 실제 서명 전 시뮬레이션이 필요합니다.
