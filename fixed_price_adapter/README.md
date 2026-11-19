# FixedPriceAdapter

기초 담보의 고정 환산과 등록된 LendingVault 지분 평가를 담당합니다. 온체인 NAV의 최신성·하한 검사는 별도 PriceFeedAdapter가 담당합니다.

- 기초 자산은 **담보 1토큰 = 대출 자산 1토큰**으로 환산합니다. 양쪽 SAC는 소수점 7자리이므로 최소 단위도 1:1입니다. 두 자산의 실제 달러 가격이나 실시간 NAV가 같다는 보장은 아닙니다.
- Factory 주소와 허용 SAC 목록은 배포 시 고정하며 관리자·가격 변경·업그레이드 API가 없습니다.
- Factory에 등록된 LV 지분만 직하위 볼트의 `convert_to_assets`로 평가합니다. 하위 Market이나 담보 체인을 재귀 호출하지 않습니다.
- 정책을 바꾸려면 새 어댑터를 배포하고 ProtocolConfig 담보 프로필에 연결하여 새 Market을 생성합니다. 기존 Market의 고정 주소는 바뀌지 않으며 같은 Factory를 재사용할 수 있습니다.

| API | 동작 |
| --- | --- |
| `__constructor(config)` | Factory·SAC 목록 고정. 빈 목록·중복·16개 초과·SAC 아닌 주소 거부 |
| `config()` | 불변 설정 조회 |
| `quote(asset, cash, amount)` | 담보 또는 등록 LV 지분을 현금 최소 단위로 내림 환산 |
| `amount_for_value(asset, cash, value)` | 가치에 대응하는 담보 수량을 내림 환산하고 반환 지분의 평가액이 입력 가치 이하인지 확인 |

`amount_for_value`는 향후 청산에 사용할 수 있는 보수적 확장 API입니다. 현재 Ethereum 고정 가격 어댑터의 직접 대응 함수는 아니며, 이 함수가 있다는 이유로 청산 실행을 지원하는 것은 아닙니다.

## 지분 평가와 단위

LendingVault는 다음 기준으로 지분을 환산합니다.

```text
total_assets = 내부 회계 현금
             + 현재 발생 총채무(만기 상한·이자 내림)
             - floor(현재 발생 총이자 × fee_bps / 10000)

convert_to_assets(shares)
  = floor(shares × (total_assets + 1) / (total_supply + 10^6))
```

현금은 7자리, LV 지분은 offset 6을 더한 **13자리**입니다. `quote`의 입력이 SAC면 7자리 수량, LV 지분이면 13자리 지분 수량이며 반환값은 7자리 현금 수량입니다. 빈 볼트의 현금 1토큰(10^7 최소 단위)은 지분 1토큰(10^13 최소 단위)에 대응합니다. 지분 최소 단위를 현금 최소 단위와 같게 해석하면 안 됩니다.

LV는 원금·원금×개시 시각을 자체 기록하여 발생 채무를 계산합니다. FixedAdapter → LV → Market 재진입이 없습니다. 직접 SAC 전송으로 들어온 기부금은 내부 회계 현금·지분 가치에 반영하지 않습니다. 실제 송금 성공과 잔액 변화는 별도로 확인합니다.

기초 환산의 중간 곱과 LV 환산은 U256을 사용하고 최종 i128 범위를 넘으면 거부합니다. 역환산은 내림하므로 작은 가치에 대응하는 지분이 0일 수 있습니다.

## NAV와의 구분

- 예치·mint 및 매 차입(추가 차입 포함): PriceFeedAdapter의 유효한 최신 NAV가 floor 이상이어야 합니다.
- 건전성 평가: FixedPriceAdapter를 사용하며 NAV floor 게이트를 추가하지 않습니다.
- 상환·환매·담보 보충: NAV 장애 때문에 차단하지 않습니다. 실제 토큰 전송 제한은 유지합니다.
- 실제 피드·updater 운영·가격 정책 변경 체계는 별도 작업입니다.

## 검증·배포

```sh
CARGO_TARGET_DIR=collateral_vault/target cargo test \
  --manifest-path fixed_price_adapter/Cargo.toml --locked --offline
make protocol-test
```

SAC 목록·출처·음수·상한·양방향 환산은 단위 테스트로, 실제 LV 환산·발생 이자·수수료·기부 제외와 NAV 차입 게이트는 연결 테스트로 확인합니다. 최신 실행 결과는 [검증 JSON](../out/protocol-verification/protocol-validation.json)을 확인하세요. 로컬 대역 피드 검증이 실제 운영 피드 연결을 뜻하지는 않습니다.

LV 생성자의 `LendingTerms` 추가와 회계 저장 구조·지분 정밀도 변경으로 신규 계약 배포와 바인딩·콘솔 단위 갱신이 필요합니다. 기존 콘솔 bootstrap 전체 ABI 전환은 Task #10의 잔여 작업입니다.
