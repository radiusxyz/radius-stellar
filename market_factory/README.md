# MarketFactory

불변 조건의 Market과 LendingVault를 함께 배포합니다. 출처·재담보 깊이·하위 만기를 기록하고 검사합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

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
ProtocolConfig를 포함한 10개 전체 WASM 경로도 실행합니다. 네트워크 배포·외부 감사는 별도입니다.
공통 오류 코드는 [repo_types](../repo_types/src/lib.rs)를 참고하세요.

고정 설정은 instance storage, 포지션·등록 항목·대리인은 persistent storage를 사용합니다.
각 공개 조회·변경 경로는 접근 항목 TTL을 연장합니다. 업그레이드 함수는 없습니다.

ProtocolConfig에서 가격 어댑터·차입 LTV·이자 기준 일수(360/365)·최소 채무를 읽어 시장 생성 시 고정합니다. [설정·연동 범위](../protocol_config/README.md)를 참고하세요.

생성 입력은 `lender`, `collateral`, `asset`, `maturity`, `apr`, `collateral_market`, `designated_borrower`, `grace_period`입니다. `apr`는 bps, `grace_period`는 초입니다. 기초 SAC 담보의 `collateral_market`은 None이며 LV 지분은 실제 발행 하위 마켓을 지정해야 합니다.

ProtocolConfig.max_term이 명시적으로 설정되어야 생성할 수 있습니다. 미래 만기와 최대 기간을 확인하고 RepoMarket·LendingVault에 같은 만기를 전달합니다. 두 배포와 내부 Market/LV 출처 등록은 같은 거래이며 실패 시 전체 취소됩니다. 별도 MarketRegistry나 Factory 승인 대기·취소 정책은 추가하지 않았습니다.
