# MarketFactory

불변 조건의 Market과 LendingVault를 함께 배포합니다. 출처·재담보 깊이·하위 만기를 기록하고 검사합니다.

[구현 구조 HTML](../../docs/protocol-implementation.ko.html) · [전체 검증](../../out/protocol-verification/protocol-validation.json)

## 신규 마켓 코드 관리

- [코드 변경 절차](../../docs/contract-upgrades.ko.md)에 따라 `code_admin`이 신규 마켓과 대여 볼트의 WASM 조합을 제안함
- 24시간 이후 같은 조합을 활성화함. 기존 마켓과 볼트는 배포 당시 코드를 유지함
- `active_code()`는 현재 배포용 버전, `market_code(market)`은 생성 당시 버전을 반환함
- `create_market_at_version(request, version)`은 대여자가 지정한 버전과 활성 버전이 다르면 거절함

## 공개 인터페이스

- `create_market(request: MarketParams) → (market, lending_vault)`
- `depth_of(market)`
- `asset_config(asset)`
- `market_info(market)`
- `can_receive(asset, recipient)`

승인: 시장 생성: lender.

## 검증

```sh
make protocol-test
```

`integration_tests`에서 실제 컨트랙트와 Factory가 배포한 WASM을 연결합니다.
공용 계약까지 WASM으로 연결한 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../../crates/repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. Factory 자체의 코드는 고정됨

ProtocolConfig에서 가격 어댑터·차입 LTV·이자 기준 일수(360/365)·최소 채무를 읽어 시장 생성 시 고정합니다. [설정·연동 범위](../protocol_config/README.md)를 참고하세요.

청산 조건은 생성 시 고정하며 이후 변경할 수 없음

| 조건 | 기초 마켓 | 재담보 마켓 |
|---|---|---|
| `liquidation_ltv` | 요청값. `borrow_ltv`보다 크고 할인과의 합이 10,000bps 이하 | 0을 넘겨 하위 마켓 값 상속 |
| `grace_period` | 요청값. ProtocolConfig의 유예 기간 범위 이내 | 0을 넘겨 하위 마켓 값 상속 |
| `lender_priority_period` | ProtocolConfig 값 | 하위 마켓 값 상속 |
| `liquidation_discount_bps` | 담보 프로필 값 | 하위 마켓 값 상속 |

- 모든 신규 마켓은 상속 후의 LLTV가 기초 담보의 현재 상한 이하여야 함. 기존 마켓의 LLTV는 변경되지 않음
- 재담보 마켓에서 `liquidation_ltv`나 `grace_period`가 0이 아니면 `InvalidConfig`로 거부함
- 유예 기간 범위가 설정되지 않으면 기초 마켓을 생성할 수 없음

생성 입력 11개는 `lender`, `collateral`, `asset`, `maturity`, `apr`, `collateral_market`, `designated_borrower`, `borrow_ltv`, `liquidation_ltv`, `min_first_draw_bps`, `grace_period`입니다. `apr`·비율은 bps, `maturity`는 Unix 초, `grace_period`는 초 단위 기간입니다. 기초 SAC 담보의 `collateral_market`은 None이며 LV 지분은 실제 발행 하위 마켓을 지정해야 합니다.

ProtocolConfig.max_term이 명시적으로 설정되어야 생성할 수 있습니다. 미래 만기와 최대 기간을 확인하고 RepoMarket·LendingVault에 같은 만기를 전달합니다. Factory 승인 확인 → 조건 검사 → Market/LV 배포 → MarketRegistry.register 순서입니다. 등록 시 Factory 승인을 재확인하고 전체 거래 실패 시 배포도 취소합니다. Registry는 최초 bootstrap 이후 Factory 추가 승인에 제안·대기를 요구하고 승인 취소는 즉시 적용합니다.

MaturityController 연결, MarketConfig.controller, Position.default_at은 제거했습니다. `grace_period`는 만기 청산이 열리는 시각에만 쓰며 상환은 만기에 열립니다. 청산 조건 필드가 추가되어 기존 ABI·저장 구조와 호환되지 않으므로 신규 배포가 필요합니다.
