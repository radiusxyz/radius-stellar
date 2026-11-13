# FixedPriceAdapter

Notion 기술 아키텍처 2.1절의 기본 가격 계약이다. 외부 오라클을 사용하지 않는다.

- 배포 시 지정한 SAC 자산만 소수점 보정 후 1:1로 평가한다.
- WTGXX의 $1 NAV와 현금의 $1 가치는 설계상 가정이며 실시간 가격 검증이 아니다.
- LendingVault 지분은 MarketFactory 등록을 확인하고 직하위 볼트의 `convert_to_assets`로 평가한다.
- Factory 주소와 SAC 목록은 생성 시 고정한다. 관리자·업데이트·업그레이드 API가 없다.
- 다른 정책을 사용하려면 새 어댑터와 이를 사용하는 Factory/Market을 배포한다.

| API | 호출자 | 동작 |
| --- | --- | --- |
| `__constructor(config: FixedAdapterConfig)` | 배포자 | `factory`, `assets` 고정. 비어 있거나 중복된 목록, 16개 초과, SAC가 아닌 주소 거부 |
| `config()` | 누구나 | 불변 설정 반환 |
| `quote(asset, cash, amount)` | 누구나 | 기초 담보 또는 등록된 지분을 현금 최소 단위로 환산, 내림 |
| `amount_for_value(asset, cash, value)` | 누구나 | 청산 지급 가치에 해당하는 담보 수량, 내림 |

현금과 지분의 기초 현금도 지정 SAC 목록에 있어야 한다. 임의 토큰을 1달러로 간주하지 않는다.
기초 SAC는 `amount × 10^cash_decimals / 10^asset_decimals`를 사용한다.
실제 Stellar SAC는 소수점 7자리이므로 두 SAC 사이에서는 최소 단위가 그대로 대응한다.
지분 평가에는 실제 현금과 채권 장부값을 사용하는 OpenZeppelin 기반 LendingVault의 반올림 규칙을 적용한다.

공통 `radius_repo_types::Error`를 사용한다. 미등록 자산은 `UnsupportedAsset`, 잘못된 설정은
`InvalidConfig`, 음수 수량은 `InvalidAmount`, 수치 범위 초과는 `Overflow`로 실패한다.
어댑터 이벤트는 없다. 가격 업데이트가 없으며 개시·청산 이벤트는 RepoMarket에서 발생한다.

```sh
make protocol-build
cargo test --manifest-path integration_tests/Cargo.toml --locked --offline
```

기본 통합 환경은 이 계약을 사용한다. 기존 `price_adapter`는 별도 외부 피드 회귀 테스트에만 사용한다.
