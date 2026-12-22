# LendingVault

시장별 고정 대여자·현금 SAC·RepoMarket을 갖는 현금 볼트입니다. 지분은 `radius Lending Vault` / `rlVault`이며, 현금·발생 채무·이자 수수료를 반영한 총자산에 대한 비례 청구권입니다.

## 배포·인터페이스

생성자:

```text
__constructor(lender, asset, market, registry, maturity, nav_policy,
              terms: LendingTerms { apr, year_basis_days, fee_bps })
```

lender 승인과 배포된 Market·Registry 연결을 요구합니다. 만기·이자 기준·수수료율·NAV 정책은 배포 시 고정됩니다. 설정 교체·업그레이드 API는 없습니다.

| 함수 | 결과 및 권한 |
| --- | --- |
| `deposit(assets, receiver, from, operator)` | 현금을 받고 지분 반환. from·receiver는 고정 lender, from/operator 승인 |
| `mint(shares, receiver, from, operator)` | 목표 지분에 필요한 현금 반환. 예치와 같은 권한 |
| `withdraw(assets, receiver, owner, operator)` | 현금 지급·지분 소각. operator 승인, 타인 지분이면 allowance 필요 |
| `redeem(amount, receiver, owner, operator)` | amount만큼 LV 지분을 소각하고 현금 반환. 출금과 같은 권한 |
| `pay_out(holder, principal, due)` | 고정 Market만. 원금 지급·만기 P2·발생 이자용 원금/시각 기록 |
| `settle(holder, payer, paid, remaining)` | 고정 Market만. 전액 상환 수납·포지션 정리, payer 승인 |
| `pay_fee(recipient, amount)` | 고정 Market만. 수수료 즉시 지급, 전송 실패 시 보류 장부로 옮기고 `false` 반환 |
| `deferred_fees()` | 보류 중인 수수료 합계 조회 |
| `claim_deferred_fee(recipient)` | 고정 Market만. 보류 수수료 전액 전송, 실패 시 보류 유지 |
| `convert_to_* / preview_* / max_*` | 현재 순자산 기준 환산·미리보기·현금/정수 범위 한도 |
| `available_cash()` | 직접 기부를 제외한 내부 회계 현금 |
| `totalBorrows()` / `accruedFees()` | 현재 발생 총채무 / 그 이자에 대한 수수료 평가액 |
| `outstanding()` / `position_due(holder)` | 정산용 전체·개별 만기 P2 증빙. 현재 지분 평가액과 구분 |
| `maturity()` / `nav_policy()` / `terms()` | 고정 만기·NAV·이자/수수료 정책 조회 |
| `transfer / transfer_from` | OpenZeppelin SEP-41 전송과 수령 자격 검사 |
| `approve / allowance / burn / burn_from` | OpenZeppelin 승인·소각 규칙 |
| `keep_alive(holder)` | 회계·포지션 TTL 연장 |

## 현재 총자산과 반올림

```text
totalBorrows = 전체 원금 + floor(현재까지의 총 발생 이자)
accruedFees  = floor((totalBorrows - 전체 원금) × fee_bps / 10000)
total_assets = 내부 회계 현금 + totalBorrows - accruedFees
```

이자는 `min(현재 시각, 만기)`까지만 계산합니다. LV가 원금·원금×실행 시각의 가중합을 보관하므로 Market.debtOf를 역호출하지 않습니다. FixedPriceAdapter가 LV 지분을 평가하는 동안에도 재진입이 생기지 않습니다.

Market의 개별 `debtOf`와 만기 상환액은 이자를 올림하고, LV의 전체 채무 평가는 이자를 내림합니다. 따라서 상환 시 개별 반올림 차이가 순자산으로 실현될 수 있습니다. 만기 P2를 개시 시점부터 전부 총자산에 더하지 않습니다.

수수료 평가액은 지분 가치에서 먼저 차감합니다. 실제 수수료 송금은 만기 전액 상환 시 수행합니다. 송금이 실패하면 수수료를 대여자 현금(Cash)에서 분리한 보류 장부(DeferredFee)로 옮기고 상환은 완료합니다. 보류 수수료는 대여자 출금 한도와 지분 가치에 포함되지 않습니다.

## 내부 현금과 직접 기부

내부 현금은 정상 예치·출금·대출 지급·전액 상환·수수료 지급에서만 증감합니다. 누군가 SAC를 LV 주소로 직접 전송하더라도 그 기부금은 `available_cash`·총자산·지분 가격을 올리지 않습니다.

실제 SAC 전송과 전후 잔액 증가는 별도로 확인합니다. 내부 현금이 장부상 남아 있어도 SAC 동결이나 실제 잔액 부족으로 전송이 실패하면 거래는 취소됩니다. 직접 기부는 정상 예치를 대신하지 않으며 별도 회수 기능을 제공하는 것은 아닙니다.

## 지분 단위

현금 SAC는 7자리, `decimals_offset = 6`인 LV 지분은 **13자리**입니다. 가상 자산 1과 가상 지분 10^6을 사용합니다.

```text
convert_to_shares(assets)
  = floor(assets × (total_supply + 10^6) / (total_assets + 1))
convert_to_assets(shares)
  = floor(shares × (total_assets + 1) / (total_supply + 10^6))
```

빈 볼트에서 현금 1토큰 = 10^7 최소 단위를 예치하면 지분 1토큰 = 10^13 최소 단위를 받습니다. 이는 표시 단위가 다른 것이며 지분 가치가 백만 배인 것은 아닙니다. 예치·환매는 내림, 목표 지분 mint와 목표 현금 withdraw의 필요량은 올림합니다. 중간 곱은 U256, 최종 금액·지분은 i128 범위로 검사합니다.

최대 예치·발행량은 현재 현금과 지분뿐 아니라 미래 만기 P2 누적에 필요한 정수 범위 여유도 고려합니다.

## 진입·출구

- 예치·mint의 from·receiver는 고정 lender입니다. 대리 operator는 별도 승인과 현금 allowance가 필요합니다.
- 지분 수령에는 Factory의 `can_receive`를 적용함. 해당 마켓의 고정 대여자에게는 현금 SAC 승인만 요구함. 이 지분을 다른 마켓의 담보로 차입하면 기초 담보 SAC 승인과 KYC/KYB를 다시 검사함
- 정확한 만기부터 예치·mint는 `Matured`로 거부하고 최대 예치·발행량은 0입니다. 저장된 maturity를 사용하므로 Market 역호출이 없습니다.
- 예치·mint는 PriceFeedAdapter의 최신 양수 NAV와 floor를 검사합니다. 상위 단계는 최하단 NAV 정책을 상속합니다. RepoMarket도 매 차입에서 같은 정책을 검사합니다.
- 출금·환매는 NAV 게이트와 만기 제한 없이 유휴 현금·지분·승인·실제 송금 조건을 적용합니다. 상환·담보 보충도 NAV 장애 때문에 막지 않습니다.

## 이벤트·검증·마이그레이션

OpenZeppelin 토큰·볼트 이벤트와 `DebtChanged(holder, previous, current, cash)`를 발행합니다. DebtChanged의 previous/current는 만기 P2 정산 증빙이며 실시간 총자산 평가와 구분합니다. 상환·포지션 종료·수수료 업무 이벤트는 RepoMarket이 발행합니다.

```sh
make -C lending_vault test
make protocol-test
```

`redeem(amount, receiver, owner, operator)`의 amount는 현금이 아니라 소각할 지분 수량입니다.
[직접 환매 WASM 테스트](../../tests/integration/src/market_pricing/redeem_acceptance.rs)는 실행자 승인·allowance 부족/만료,
0·음수·초과 수량, 제3자 수령, SAC 동결 및 자기 수령 실패 시 전체 회계 복원,
CV에 잠긴 지분의 직접 환매 우회 거부를 검증합니다. 준비 이후에는 명시한 승인 트리만 허용합니다.

```sh
CARGO_TARGET_DIR=target cargo test --manifest-path tests/integration/Cargo.toml --locked --offline redeem_acceptance
```

실행 결과와 WASM·소스 해시는 [검증 JSON](../../out/protocol-verification/protocol-validation.json)을 확인하세요. 단위 테스트에는 의존 계약 대역이 있고, 통합 테스트는 실제 구현과 WASM 연결을 사용합니다. Testnet·실피드·운영 완료를 뜻하지 않습니다.

LendingTerms 생성자 인자·내부 현금/발생 채무 저장 구조·지분 정밀도가 바뀌었습니다. 기존 배포를 자동 업그레이드하지 않고 신규 배포와 Factory·바인딩·콘솔 수량 변환을 함께 갱신해야 합니다. 콘솔 bootstrap 전체 ABI 전환은 Task #10의 잔여 작업입니다.

OpenZeppelin 0.8.0 원본·MIT 라이선스·해시는 [vendor](../../vendor/openzeppelin/README.md)에 보존했습니다. SDK 29 조정과 이번 회계 변경의 외부 보안 감사는 별도입니다.
