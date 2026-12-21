# MarketFactory

불변 조건의 Market과 LendingVault를 함께 배포합니다. 출처·재담보 깊이·하위 만기를 기록하고 검사합니다.

[구현 구조 HTML](../../docs/protocol-implementation.ko.html) · [전체 검증](../../out/protocol-verification/protocol-validation.json)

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
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

ProtocolConfig에서 가격 어댑터·차입 LTV·이자 기준 일수(360/365)·최소 채무를 읽어 시장 생성 시 고정합니다. [설정·연동 범위](../protocol_config/README.md)를 참고하세요.

마켓 생성 시 `0 < borrow_ltv < liquidation_ltv ≤ 10,000`을 검사함. 두 값은 생성 후 변경할 수 없음

생성 입력 10개는 `lender`, `collateral`, `asset`, `maturity`, `apr`, `collateral_market`, `designated_borrower`, `borrow_ltv`, `liquidation_ltv`, `min_first_draw_bps`입니다. `apr`·비율은 bps, `maturity`는 Unix 초입니다. 기초 SAC 담보의 `collateral_market`은 None이며 LV 지분은 실제 발행 하위 마켓을 지정해야 합니다.

ProtocolConfig.max_term이 명시적으로 설정되어야 생성할 수 있습니다. 미래 만기와 최대 기간을 확인하고 RepoMarket·LendingVault에 같은 만기를 전달합니다. Factory 승인 확인 → 조건 검사 → Market/LV 배포 → MarketRegistry.register 순서입니다. 등록 시 Factory 승인을 재확인하고 전체 거래 실패 시 배포도 취소합니다. Registry는 최초 bootstrap 이후 Factory 추가 승인에 제안·대기를 요구하고 승인 취소는 즉시 적용합니다.

MaturityController 연결과 grace_period를 제거했습니다. MarketConfig.controller와 Position.default_at도 제거되어 기존 ABI·저장 구조와 호환되지 않으므로 신규 배포가 필요합니다.
