# MarketFactory

불변 조건의 Market과 DebtVault를 함께 배포합니다. 출처·재담보 깊이·하위 만기를 기록하고 검사합니다.

[구현 구조 HTML](../docs/protocol-implementation.ko.html) · [전체 검증](../docs/protocol-validation.json)

## 공개 인터페이스

- `create_market(request: MarketRequest) → (market, lending_vault)`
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
