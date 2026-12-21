# PriceAdapter

> 2026-11-13: 이 계약은 별도 외부 피드 회귀 테스트용이다. 기본 9종 배포는 [FixedPriceAdapter](../../contracts/fixed_price_adapter/README.md)를 사용한다.

하나의 가격 어댑터 코드에서 **Fixed 또는 Oracle 모드**를 선택합니다.
모드·가격 정책·오라클 주소·자산 매핑은 생성자에서 고정되며 변경 API가 없습니다.
기존 FixedPriceAdapter를 대체하므로 기존 WASM과 생성자 ABI가 다릅니다.

## 생성자와 조회

`__constructor(config: AdapterConfig)`

```text
AdapterConfig { factory, mode }
mode = Fixed([FixedPrice { asset, price }, ...])
     | Oracle(OracleConfig {
         backend, network_id, feed, base, decimals, max_age,
         bindings: [FeedBinding { asset, feed_asset }, ...]
       })
```

- `Fixed`: 공통 기준 통화·정밀도의 양수 가격을 최대 16개 설정합니다. 가격 1과 1은 기존 1:1 동작입니다.
- `Oracle`: backend별 공식 인터페이스를 호출합니다. Sep40 backend는 `base()`, `decimals()`, `lastprice(asset)`를 사용합니다.
  하나의 제공자 backend에 담보·현금의 식별자를 각각 명시합니다. `Stellar(address)` 및 `Other(symbol)`를 지원합니다.
  매핑·기준 통화·정밀도는 자동 추정하지 않습니다.
- 중복 자산·빈 목록·0/음수 고정 가격·잘못된 feed 주소/메타데이터·max_age=0은 생성 시 거절합니다.
- 조회 `config()`는 현재 배포의 고정 설정을 반환합니다.

SEP-40 기준: https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0040.md
공식 제공자 계약의 Mainnet/Testnet ABI는 별도 증빙에 기록했습니다. WTGXX NAV/USDM1 피드 지원 여부는 아직 확인되지 않았습니다.
테스트의 MockFeed는 로컬 테스트 전용이며 운영용 오라클이 아닙니다.

## 평가

| 함수 | 동작 |
| --- | --- |
| quote(asset, cash, amount) | 담보 수량을 cash 최소 단위 가치로 환산, 내림 |
| amount_for_value(asset, cash, value) | 지급 가치에 대응하는 담보 수량, 내림 |

```text
현금 수량 = 담보 수량 × 담보 가격 × 10^현금 소수점
           ÷ (현금 가격 × 10^담보 소수점)
```

피드의 가격 정밀도는 공통이므로 비율에서 상쇄됩니다. 메타데이터가 배포 시 고정한
base/decimals와 달라지면 거절합니다. 토큰 소수점은 최대 18을 지원합니다.
checked U256로 곱하고 마지막에 한 번 나눕니다. 중간 계산이 U256 범위를 넘으면
최종 값이 작더라도 Arithmetic으로 거절합니다.

등록된 LendingVault 지분은 `convert_to_assets()`로 바로 아래 Vault의 현금 수량을
구한 뒤 해당 현금 자산 가격을 적용합니다. 청산 역변환은 `convert_to_shares()`로 내림합니다.
담보 체인을 재귀적으로 조회하거나 원본 담보 가격을 지분 가격으로 대신 쓰지 않습니다.

## 장애와 권한

- 미등록 매핑, None 가격, 0/음수 가격, timestamp=0, 미래 시각,
  now - timestamp > max_age, 메타데이터 변경은 모두 평가 실패입니다.
- 피드 호출 자체 실패도 전파합니다. Fixed로 자동 fallback하지 않습니다.
- quote/config는 공개 조회이며 관리자·가격 변경·모드 변경 함수가 없습니다.
- 신규 개시와 평가를 필요로 하는 마진 검사·청산은 가격 장애 시 실패합니다.
- 약정액 상환·지분 환매·자유 담보 인출에는 이 어댑터를 호출하지 않습니다.
- 현재 RepoMarket의 isMatured()와 만기 이후 전액 상환에는 가격 조회가 필요 없습니다. 별도 부도 선언과 만기 전 담보 부족 부도 정책은 사용하지 않습니다.

현재 MarketFactory는 배포 때 지정한 PriceAdapter 주소만 허용합니다. 다른 모드·피드를
선택하려면 새 PriceAdapter와 이를 고정한 새 MarketFactory/Market을 배포해야 합니다.
공유 피드 제공자는 자체 업그레이드 권한을 가질 수 있으므로, 어댑터의 불변 주소가
외부 피드 코드·운영 정책의 불변성까지 보장하는 것은 아닙니다.

## 오류

InvalidConfig(200), UnsupportedPrice(201), MissingPrice(202), InvalidPrice(203),
StalePrice(204), FuturePrice(205), FeedMismatch(206), Arithmetic(207).
Factory의 자산 출처 오류와 외부 피드 오류도 전파됩니다.

## 검증

```sh
make protocol-test
```

전체 WASM Fixed 경로, Oracle 모드의 실제 PriceAdapter WASM과 MockFeed,
양쪽 가격·지분 환산, 가격 오류, 장애 시 퇴장, 초기 설정 거절을 검증합니다.
[구현 HTML](../../docs/protocol-implementation.ko.html) 및 [증빙](../../docs/protocol-validation.json)을 참고하세요.

## 공식 제공자와 두 네트워크

`OracleConfig`에 `backend`와 `network_id`가 추가되었습니다. 기존 설정 ABI와 다릅니다.
- backend: Sep40, Band, Dia, Chainlink, RedStone, Pyth(channel)
- feed_asset: Stellar/Other(SEP-40), Band(Symbol), Dia(String), Chainlink(BytesN32), RedStone(String), Pyth(u32)
- `update_prices(payload)`는 Pyth 모드만 허용하며, 고정 verifier 검증 후 캐시를 갱신합니다.

Mainnet/Testnet 카탈로그와 실제 ABI 조회 결과는 [제공자 가이드](../../docs/oracle-providers.md)에 있습니다.
단일 피드 lastprice만 호출하는 구조를 제공자별 ABI로 확장했으며 기존 Fixed 모드도 유지합니다.
실제 WTGXX/USDM1 피드는 확인되지 않았습니다. 미설정 프로필은 배포 준비가 되지 않은 상태입니다.
