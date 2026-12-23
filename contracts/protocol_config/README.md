# ProtocolConfig

관리자 승인으로 공통·자산별 정책을 저장합니다. MarketFactory가 시장 생성 시 조회하고 MarketConfig에 값을 고정합니다.

- 공통: `max_term`(초), `max_apr`(bps), `fee_bps`, `fee_recipient`, `max_rehypothecation_depth`(1~3), `min_grace_period`·`max_grace_period`(초), `lender_priority_period`(초), 설정 `revision`
- 대출 SAC별: `min_debt`(토큰 최소 단위), `day_count_basis`(360 또는 365: ACT/365 Fixed)
- 기초 담보 SAC별: `CollateralProfile { collateral_vault_factory, price_adapter, participants, liquidation_discount_bps }`. 할인은 1~1,500bps
- 기초 담보·깊이별: `borrow_ltv` 상한(bps). 운영값은 관리자가 명시적으로 등록합니다.
- 기초 담보별: `NavPolicy { adapter, floor }`. 온체인 NAV 어댑터 주소와 USD 7자리 하한을 저장합니다(0.95달러 = 9,500,000).

## 배포 연결

1. ProtocolConfig를 관리자와 최대 깊이로 배포합니다.
2. 실제 SAC, FixedPriceAdapter, ParticipantRegistry, CollateralVaultFactory 주소를 등록합니다.
3. 현금 정책과 깊이별 LTV를 등록합니다. SEP-40 USD 피드에 연결한 PriceFeedAdapter를 배포하고 `set_nav_policy`로 담보별 NAV 정책도 등록합니다.
4. MarketFactory 생성자에 ProtocolConfig 주소를 전달합니다. 기존 `adapter`, `max_depth` 인자는 제거했습니다.
5. `create_market(MarketParams)`가 Config를 조회해 Market과 LendingVault를 배포합니다.

MarketParams의 11개 필드는 `lender`, `collateral`, `asset`, `maturity`, `apr`, `collateral_market`, `designated_borrower`, `borrow_ltv`, `liquidation_ltv`, `min_first_draw_bps`, `grace_period`를 전달합니다. MarketRequest는 Rust 타입 별칭입니다. 선택한 borrow_ltv는 Config 상한 이하이어야 합니다. min_first_draw_bps는 1~10,000으로, 지급 직전 현금 대비 첫 차입 원금 하한을 올림 계산합니다. 어댑터·일수 기준은 Config에서 조회하여 내부 MarketTerms에 결합합니다. API가 변경되었으므로 기존 배포 주소를 그대로 업그레이드하는 방식은 지원하지 않습니다.

Factory의 기초 담보 등록 목록도 유지합니다. Profile의 Registry·VaultFactory는 현재 Factory에 연결된 주소와 같아야 합니다. FixedPriceAdapter의 지원 자산 목록은 별도로 설정하며, 가격 평가는 실제 대출 시 수행합니다. 생성 중 quote 호출은 Adapter가 Factory를 다시 조회하므로 사용하지 않습니다.

설정 변경·삭제는 이후 시장 생성에 적용됩니다. 이미 생성된 시장의 어댑터·LTV·최소 채무 등은 변경되지 않습니다. 정책 revision도 배포 주소 계산에 포함하므로 설정 변경 뒤 같은 요청으로 별도 시장을 생성할 수 있습니다.

기초 시장은 NAV 정책이 없으면 생성할 수 없습니다. 재담보 시장은 하위 LendingVault의 NAV 정책을 상속합니다. 예치·mint와 첫 차입·추가 차입 시 모든 단계에서 가격 유효성·최신성·하한을 검사하고, 실패하면 해당 진입을 거부합니다. 상환·인출·환매에는 이 NAV 검사를 적용하지 않습니다. 담보 평가용 FixedPriceAdapter는 별도로 유지합니다. 실제 운영 피드 주소와 지원 자산 매핑은 아직 확정하지 않았습니다.

## 현재 적용 범위

- `min_debt`: 첫 차입 원금 하한을 검사합니다. 추가 차입에는 재적용하지 않습니다. 별도 최소 지급 원금 `min_principal`은 제거했습니다.
- 상환은 만기 이후 전액 상환만 지원합니다. min_debt는 첫 차입 원금에 적용하며 부분 상환·부분 청산은 지원하지 않습니다.
- 수수료 정책은 마켓 생성 시 고정됩니다. 상환 시 Market이 이자 수수료를 계산하고 LendingVault가 수령자에게 즉시 전송합니다.
- 최대 깊이는 기존 구현 한도인 3까지 지원합니다.
- instance·persistent 접근 시 TTL을 연장합니다. `keep_alive(asset)`와 [V1 Keeper](../../config/maintenance/README.md)로 미사용 정책도 관리할 수 있습니다. 실제 배포 목록과 주기 실행 설정은 별도입니다.

## 테스트

```sh
# 관리자 권한·자산 정책·오류·정책 삭제·수수료 설정·TTL: 단위 테스트
make test-protocol-config

# 최신 WASM 빌드 후 Config와 Factory 배포·TTL 연동
make protocol-build
CARGO_TARGET_DIR=target cargo test --manifest-path tests/integration/Cargo.toml --locked --offline protocol_config_

# 전체 회귀 검증과 보고서 갱신
make protocol-test
```

테스트에는 한국어로 검증 목적과 기대 결과를 설명했습니다. Soroban 테스트 환경 실행 검증이며 Testnet/Mainnet 배포 검증은 아닙니다.

## 최대 만기 기간

`set_max_term(seconds)`는 관리자만 호출할 수 있으며 양수만 허용합니다. 기본값 0은 미설정 상태로 신규 시장 생성을 막습니다. 실제 운영 상한은 배포 시 별도로 설정해야 합니다.

Factory는 `현재 시각 < maturity <= 현재 시각 + max_term`을 검사합니다. 상한 변경은 이후 생성에만 적용하며 기존 만기에는 소급하지 않습니다. 만기 여부는 유예 기간과 관계없이 RepoMarket.isMatured()와 LendingVault의 저장된 maturity를 기준으로 검사합니다.

## 담보별 LLTV 상한

- 관리자만 `set_liquidation_ltv_cap(asset, Some(bps))`로 기초 담보 상한을 지정함
- 모든 등록 단계의 차입 LTV보다 크고 10,000bps에서 할인율을 뺀 값 이하여야 함
- `None`으로 해제하면 할인율 기준 상한을 사용함. 미등록 담보의 `liquidation_ltv_cap(asset)`은 `None`을 반환함
- 신규 마켓에만 적용함. 변경할 때 정책 버전이 증가하며 `ConfigChanged`를 발행함

## 청산 기한

- `set_grace_period_bounds(min, max)`: 기초 마켓이 고를 수 있는 유예 기간 범위. `600초 <= min <= max <= 30일`이어야 하며, 초기값 0에서는 기초 마켓을 만들 수 없음
- `set_lender_priority_period(period)`: 유예 종료 후 대여자만 만기 청산할 수 있는 기간. 0~30일이며 0이면 우선 기간이 없음
- 두 함수는 관리자만 호출할 수 있고 새 기초 마켓에만 적용함. 재담보 마켓은 하위 마켓 값을 상속함

## 최대 금리

`set_max_apr(bps)`는 관리자만 호출하며 양수만 허용합니다. 초기값 0은 미설정이며 신규 시장을 만들 수 없습니다. Factory는 `0 < apr <= max_apr`를 검사하고 기존 시장 금리는 유지합니다. 지정 차입자가 대여자와 동일 주소이면 생성을 거부합니다. 여러 주소의 공통 owner 판별은 지원하지 않습니다.
