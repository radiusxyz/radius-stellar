# Vault 및 승인 경로

현재 코드를 기준으로 한 승인·만기·상환 정책입니다. 아래에 접어 둔 2026-11-13 설계 대조 기록은 역사 자료이며 현재 API·검증 결과와 구분합니다.

## 현재 승인 모델

| 작업 | 필요한 승인·검사 |
| --- | --- |
| 시장 생성 | lender 승인·Factory 승인·정책 상한·현금 SAC 자격. 지정 차입자는 담보 자격 사전 검사 |
| LendingVault 예치·mint | from과 receiver가 고정 lender. from 승인, 대리 operator면 operator 승인·allowance. 만기 전·최하단 NAV 유효성/최신성/floor 검사 |
| 빈 CollateralVault 생성 | owner 승인·Router와 두 Factory 및 Registry의 연결 확인. 이 단계에서는 차입 자격을 검사하지 않음 |
| 신규·추가 차입 | holder 승인·고정 Router 경로·차입 자격·만기 전·최하단 NAV 최신성/floor·최종 건전성. 기초 담보를 보관하는 볼트의 SAC 승인도 별도 확인 |
| 담보 lock | 고정 Router와 owner 승인 |
| 만기 전액 상환 | payer 승인·만기 도달·채무 존재·압류 중 아님. account 승인은 불필요 |
| LendingVault settle | 고정 Market과 payer 승인·실제 현금 전송 |
| 담보 unlock | 해당 등록 Market 승인. 다른 시장의 배정은 유지 |
| 담보 withdraw | 고정 Router와 owner 승인·자유 담보 한도·관련 마켓 최종 건전성 |
| 지분 withdraw/redeem | operator 승인. owner와 다르면 지분 allowance 필요. 유휴 현금 한도 적용 |
| 지분 transfer/transfer_from | from 또는 spender 승인·수령 정책 |

`require_auth()`는 지정 주소가 현재 함수·인자·필요한 하위 호출을 승인했는지 확인합니다. 트랜잭션 제출자가 다른 주소를 인자로 넣어도 그 주소의 유효한 승인이 없으면 통과하지 못합니다. 직접 호출 계약의 권한과 사용자의 승인은 구분합니다.

### 기초 담보 차입 시 승인 검사

- 대여자의 자격은 현금 SAC 승인으로 확인함. 차입자는 기초 담보 SAC 승인과 유효한 PermissionAdapter 승인 기록이 필요함
- RepoMarket은 지급 전에 Factory에 등록된 볼트의 SAC 승인을 확인함. 볼트에는 별도 KYC/KYB 기록을 요구하지 않음
- RepoRouter는 `open`과 `batch`에서 차입이 발생한 기초 담보 볼트와 차입자의 자격을 마지막에 다시 확인함. 새 예치가 없는 추가 차입에도 적용함
- 볼트 미승인 또는 조회 실패 시 거래 전체가 취소됨. 상환과 잠금 해제는 가능하며 동결된 담보는 승인 복원 후 인출할 수 있음
- [배포 연결 테스트](../tests/integration/src/vault_connector/wiring.rs)와 [지급 및 롤백 테스트](../tests/integration/src/vault_connector/draw_authorization.rs)는 로컬 WASM에서 실행함. 실제 WisdomTree 승인 연동은 별도 검증이 필요함

## 만기·상환·출금

- Ethereum 비교 기준은 `main`의 `07dd265`입니다. `RepoMarket.isMatured()`는 `ledger.timestamp() >= maturity`를 반환합니다.
- 정확한 만기부터 현금 예치·신규/추가 차입을 금지하고 `repay(account, payer)`로 전액 상환을 허용합니다. 부분·조기 상환은 지원하지 않습니다.
- `debtOf(account)`는 현재 발생 이자를 만기에서 제한합니다. 상환 후 채무는 0이고 포지션은 삭제됩니다.
- 상환은 자격·가격 검사를 하지 않습니다. 현금 토큰 자체의 잔액·전송 제한은 적용됩니다.
- 수납 후 이자 수수료를 생성 시 고정한 fee_recipient로 즉시 전송합니다. 수령자 동결 등으로 수수료 전송만 실패하면 상환은 완료하고 수수료를 LV에 보류하며, `collect_fees()`로 나중에 전송합니다. 후속 배치가 실패하면 상환·unlock·성공 이벤트도 취소됩니다.
- 전액 상환은 해당 시장의 담보 배정을 unlock합니다. 실제 담보 반환은 별도 Router.withdraw이며 Repay→Withdraw를 같은 Router batch로 묶을 수 있습니다.
- 출금·차입이 포함된 거래는 변경 전후 공유 CV의 관련 마켓을 최종 검사합니다. `P2 × 10000 < 담보 가치 × borrow_ltv`를 U256 교차 곱으로 비교하여 동률을 거절하고 추가 내림·곱셈 오버플로를 피합니다.
- 채무가 없으면 가격 없이 통과합니다. 상환·보충만 하는 거래는 가격 검사 예외를 유지하고 부족이 일부 남는 보충을 허용합니다.
- 별도 MaturityController·default_at·부도 선언은 제거했습니다. `grace_period`는 만기 청산이 열리는 시각을 정하며 상환 시각은 바꾸지 않습니다. 청산 실행은 미지원이며 현재 Ethereum liquidation precheck도 빈 stub입니다.

## 배포·검증 범위

- MarketParams는 11개 필드이며, 청산 조건 추가와 MarketConfig.controller·Position.default_at 제거로 ABI·저장 구조가 달라졌습니다. 기존 배포 자동 업그레이드가 아닌 신규 배포·바인딩 갱신이 필요합니다.
- 검증은 [현재 증빙 JSON](../out/protocol-verification/protocol-validation.json)의 실행 결과·소스/WASM 해시와 함께 확인합니다. MockAuth와 Soroban 테스트 원장은 실제 서명·Testnet 배포 검증을 대신하지 않습니다.
- 운영 NAV 피드·실제 자산/KYC 연동·Keeper 운영 및 콘솔 전체 bootstrap ABI 전환은 별도 잔여 작업입니다.
- LV 총자산은 내부 현금+현재 발생 총채무-발생 이자 수수료를 사용하고 직접 기부를 제외합니다. LV 전체 이자는 내림, Market 개별 채무는 올림합니다. LV가 원금·가중 시각을 자체 보관해 Market 역호출을 피합니다.
- LendingTerms 생성자 인자·회계 저장 구조·지분 offset 6(현금 7자리, 지분 13자리) 변경에 맞춰 신규 배포·바인딩·콘솔 수량 변환 갱신이 필요합니다.

[현재 구현 HTML](protocol-implementation.ko.html)

<details>
<summary>과거 설계 대조·검증 기록 (2026-11-13~19, 현재 정책 아님)</summary>

> 아래 기록의 부도·조기 상환·청산·수수료 TODO·계약 수·테스트 수·이전 ABI 설명은 작성 당시 상태입니다. 현재 정책은 위 요약과 Rust 소스를 기준으로 합니다.

# Vault 및 승인 경로 · Notion 설계 재검증

> 2026-11-19 상환 변경: 현재 `repay(account, payer)`는 납부자 승인만으로 만기 후 전액 대리 상환을 지원합니다. 차입자 승인은 불필요하며 포지션을 삭제합니다. 아래의 조기 상환·청산 기록은 과거 검증입니다. 현재 조기 상환·청산 실행 및 수수료 즉시 전송은 Future TODO입니다.

> 현재 출금은 Router 경유만 허용합니다. 차입·출금 거래는 변경 전후 CV에 연결된 기존 채무도 최종 검사하고 부족·가격 오류 시 전체 취소합니다. 상환·보충만 하는 거래는 가격 검사 예외이며, 채무 없음은 가격 없이 통과합니다.

기준: [Notion 기술 아키텍처](https://app.notion.com/p/40f0727039a681cb9d49e086251226c6)의 2.1, 3, 4, 5.3, 6절. 2026-11-13 재확인.

핵심 개시·상환·부도·청산·재담보 구조는 대체로 일치한다. 다만 **자격 철회 후 재담보 지분을 보유자에게 반환하는 경로는 P-5와 불일치**한다. 아래 재현 결과를 참고한다.

## 승인 모델 정정

기존 `운용자 + Router + 차입자` 대출 승인은 원문과 달랐다.
운용자 역할·서명·임의 write_off API를 제거했다.

| 작업 | 승인 |
| --- | --- |
| 시장 생성·현금 예치 | 시장의 대여자 |
| 개시 | 차입자의 Router 호출 트리 서명 |
| Router → Market.open_position | 고정 Router 직접 호출 권한 + 차입자 승인 |
| Market → LendingVault.pay_out | 고정 Market 직접 호출 권한 |
| 일반 상환 | 지급자 승인; Market이 약정액 검증 |
| 발생이자 기준 조기 상환 | 지급자 + 시장 대여자 공동 승인; Market에서 검사 |
| Market → LendingVault.settle | 고정 Market + 실제 현금 지급자 및 하위 token.transfer |
| 담보 lock | 고정 Router + 담보 소유자 |
| 담보 unlock/seize | 해당 등록 시장 |
| 지분 withdraw/redeem | operator 승인; owner와 다르면 지분 allowance도 필요 |
| 지분 transfer/transfer_from | from 또는 allowance spender 승인 + 수령 자격 |

`require_auth()`는 함수와 정확한 인자 및 필요한 하위 호출을 검사한다.
직접 호출자 컨트랙트의 권한은 자동 충족되지만, 중간 컨트랙트를 거친 권한은
자동 전파되지 않는다. 필요할 경우 호출자가 `authorize_as_current_contract`로
하위 호출을 명시해야 한다. 트랜잭션 수수료 납부만으로 다른 주소 권한을 얻지 않는다.

```text
차입자 승인: Router.open → Market.open_position
Market 직접 권한: Market → LendingVault.pay_out
Vault 직접 권한: LendingVault → SAC.transfer(Vault, 차입자, 원금)
```

## LendingVault

- 고정 lender·market·registry·SAC. 시장 하나당 Vault 하나.
- 대여자만 deposit/mint의 from이 될 수 있다. 별도 operator를 쓰더라도 대여자 승인과
  현금 토큰 allowance가 필요하다. SEP-56의 operator는 프로토콜 운용자가 아니다.
- OpenZeppelin 0.8.0 토큰, allowance, 이벤트, Vault 내부 발행·소각을 재사용한다.
  [SDK 29 호환 조정 및 원본 해시](../vendor/openzeppelin/README.md)를 참고한다.
- SEP-56 deposit/mint/withdraw/redeem, preview, convert, max 조회를 제공한다.
- 대출 중에도 추가 예치 및 유휴 현금 한도 출금이 가능하다. max_withdraw/max_redeem에 반영한다.
- 현금 + 시장이 기록한 잔존 청구액으로 총자산을 계산한다. 원문을 해석해 개시 시
  약정 P2를 청구액으로 기록한다. 현금만 쓰는 OpenZeppelin 기본 가격 함수를 그대로 쓰지 않는다.
- 포지션별 청구액은 별도 persistent 항목이며, 시장이 여러 보유자를 처리할 수 있다.
- settle은 시장이 검증한 지급액·잔존 채권을 반영한다. paid가 줄어든 채권보다 클 수 없다.
  이자 할인·손실의 정당성 및 만기/부도 판단은 반드시 고정 Market이 검사해야 한다.
- Vault는 Market에 콜백하지 않는다. 임의 Market 교체, 관리자 인출, 업그레이드 함수가 없다.
- 지분 이전/발행은 can_receive를 검사한다. 현금 환매·상환에는 별도 자격 게이트가 없다.
  고정 대여자는 현금 SAC 자격으로 자기 시장의 LV 지분을 수령할 수 있으며, 기초 담보 SAC 승인은 요구하지 않는다.
- SAC 승인/동결은 별개이며 실제 전송에서 적용된다. direct deposit에는 사전 allowance가 불필요하다.

## CollateralVault와 인터페이스 차이

기존 담보 소유자별 구현·시장별 allocation을 유지한다. 실제 LendingVault 지분의
예치·인출을 통합 테스트한다. 원문의 seize(to, amount)는 이 저장소에서
seize(market, recipient, amount)로 시장을 명시하고 그 주소의 require_auth를 확인한다.
Factory의 compute_address는 원문의 vault_address와 같은 역할이다.

## 고정 가격 어댑터

기본 배포는 전용 `FixedPriceAdapter`다. 배포 시 지정한 SAC를 소수점 보정 후 1:1로 평가하고,
등록된 LendingVault 지분은 직하위 볼트의 `convert_to_assets`로 환산한다.
외부 가격 피드, 가격 업데이트, 관리자, 업그레이드 함수는 없다.
주소와 자산 목록은 불변이며 다른 평가 방식을 사용하려면 새 어댑터와 Factory/Market이 필요하다.
상환·담보 해제에는 가격을 조회하지 않는다.
[설정·API](../fixed_price_adapter/README.md)를 참고한다.
기존 `price_adapter`의 Fixed/Oracle 모드는 기본 9종과 분리된 회귀 테스트용이다.

## 2026-12-21 CV 회수 손실 배분 변경

- 자유 담보를 먼저 차감하고 부족분만 마켓별 잠금 지분 비율로 반영함
- 기부에 따른 지분 가치 상승은 유지함. [현재 회계 기준](../contracts/collateral_vault/README.md)

## 2026-11-20 CV 지분 회계 변경 이력

- CV 예치 시 비양도성 rcVAULT 지분 발행, 출금·환매 시 소각
- 자유·잠금 회계는 지분 수량 기준, Market에는 현재 기초 자산 환산액 제공
- 기부·회수는 모든 지분의 환산 가치에 반영하며 자유 잔고 우선 손실 차감 정책은 종료
- Router 환매 후 관련 Market 건전성 실패 시 지분 소각·담보 전송 전체 취소
- 기존 CV 회계 저장 구조와 비호환이므로 신규 배포 필요

## 2026-11-13 설계 재검증 — 과거 기록

아래 표는 과거 정책 기준이며 현재 동작은 protocol-implementation.ko.html과 계약 소스 참고


| 흐름 | 판정 | 확인 근거 |
| --- | --- | --- |
| 개시 | 일치 | holder의 정확한 호출 트리, 고정 Router 권한, 만기 일치·미도래, 예치·잠금·P2 기록·P1 지급·최종 LTV 검사 및 실패 롤백 |
| 정상·조기 상환 | 일치 | 약정 P2 상환, 경과 이자 상환은 고정 lender 공동 승인, 만기 후 P2 불변 |
| 부도·청산 | 일치 | 미상환·만기/미치유 기한, 통지 기간의 현재 청구권자/대리인, 부도 후 우선 기간·할인·사다리, 수령 실패 시 현금도 롤백 |
| 재담보·승계 | 일치 | 깊이 3, 상위 만기 ≤ 하위 만기, LV 지분 압류로 청구권자 승계, 원담보는 최하단 볼트 유지 |
| 회수·공유 볼트 격리 | 일치 | 자유 잔고 우선 차감, 잔여 부족분 비례 배분, 시장별 할당 압류·해제, 다른 시장에 교차 부도 없음 |
| 가격 | 일치 | 전용 FixedPriceAdapter, 지정 SAC 1:1·직하위 LV 지분 평가 |
| 자격 철회 후 상위 repo 상환·해제 | 일치 | Registry pause·기초 담보 자격 철회 중에도 현금 상환과 unlock 성공 |
| 자격 철회 후 자유 LV 지분 인출 | **수정 전 불일치** | 아래 R-1 과거 기록 참고. 현재 고정 대여자는 현금 자격으로 자기 LV 지분을 반환받을 수 있음 |

재실행 결과: 프로토콜 98개(통합 59개 포함), 콘솔 9개 통과. 프로토콜 테스트 1개는 아래 불일치의 현재 동작을 재현하는 검사이며 설계 적합성 통과로 집계하지 않는다. 계약 Rust 소스와 기존 WASM 해시가 이전 빌드와 일치함을 확인한 뒤 해당 WASM으로 재실행했다.

### R-1 · 자격 철회 후 재담보 지분 반환 차단 — 과거 재현 기록

> 아래는 수정 전 기록이다. 2026-11-17 변경으로 고정 대여자에게 자기 LV 지분을 반환하는 사례는 허용되며, 현재 테스트는 반환 성공을 확인한다.

- 중요도: 높음. 설계 4.2절, 6.1절 P-5의 퇴장 보장과 충돌한다.
- 재현: B가 LV1 지분 10,000으로 M2를 개시 → B의 기초 WTGXX SAC 승인 철회 → 신규 개시 pause → B가 M2 전액 상환 → 할당 해제 성공 → 자유 LV1 지분 인출 실패.
- 실패 후 지분은 B의 CollateralVault에 그대로 있고, 기초 WTGXX는 A의 볼트에 그대로다.
- B의 WTGXX 자격만 복원하면 같은 LV1 지분 인출이 성공한다. 이 인출은 WTGXX SAC를 전송하는 작업이 아니므로, 기초 담보 SAC의 네트워크 전송 제한과 구분해야 한다.
- 원인: `lending_vault/src/lib.rs`의 `transfer`가 모든 수령에 `receipt`를 적용한다. `market_factory/src/lib.rs`의 `can_receive`는 지분 보유자의 기초 SAC 승인이 false이면 자기 지갑으로의 반환도 거부한다.
- 재현 테스트: `review_revoked_holder_can_repay_and_receive_own_lender_shares` (현재는 반환 성공을 검증). 수정 전 테스트는 차단과 원상태 보존을 확인했다.
- 보완 방향: 팩토리 출처가 확인된 지분 CollateralVault에서 해당 소유자로 반환하는 경로를 구분하고, 실제 자유 잔고 인출에만 예외를 적용해야 한다. 신규 지분 수령·청산 수령의 자격 검사와 할당 압류 제한은 유지해야 한다.
- 이번 재검증에서는 계약 동작을 바꾸지 않았다. 위 반환 예외는 별도 구현·권한·실패 경로 검증이 필요하다.

### 설계보다 확장되거나 추가 확인이 필요한 부분

- `RepoRouter.batch`, `repay_accrued_at`은 기존 확장이다. `year_basis_days`는 현재 360만 허용한다. 기본 개시 경로와 불변 조건을 대체하지 않는다.
- TODO: 조기 상환·합의 시각 상환은 현재 공개 API에서 제거했으며, 대여자 공동 승인과 할인 정책을 재설계한 뒤 도입한다.
- `LendingVault`의 실제 Rust 계약명은 `LendingVault`다. OpenZeppelin 원본을 그대로 배포하는 것이 아니라 고정 대여자·채권 회계·수령 정책을 추가한 계약이다.
- `liquidation_ltv`는 저장·범위 검사되지만 현재 사다리 계산에는 사용하지 않는다. 설계 4.3절에 따라 사다리는 `borrow_ltv`에서 0으로 감소한다. 두 파라미터의 목적은 설계에서 명확하게 구분할 필요가 있다.
- 통지·우선·사다리 기간 24시간, 2·3단계 LTV 85%/78%는 파일럿 예시다. 콘솔의 짧은 시험 기간과 동일하다고 보지 않는다.
- 계약별 90% 라인 커버리지, I-3/I-4 각각 1,000개 무작위 시퀀스, 설계의 가장 무거운 세 흐름·할당 10개의 리소스와 최신 네트워크 한도 비교는 이번 검증에서 완료하지 않았다.
- 이번 검증은 로컬 SDK/WASM이다. WisdomTree API 지원, 실제 자산 승인, 새 계약의 공개 네트워크 배포 완료를 입증하지 않는다.

## 전체 구현 및 검증 범위

2.1의 9개 컨트랙트가 별도 WASM으로 구현되었습니다. `repo_router`, `repo_market`,
`market_factory`, `participant_registry`, `maturity_controller`, `fixed_price_adapter`가
실제 Vault와 연결됩니다. `integration_tests`는 실제 구현을 사용하며 9개 전부 WASM으로
실행하는 개시·상환·부도·청산 사례도 포함합니다.
기존 `lending_vault/src/test.rs`의 작은 Router/Market/Registry는 Vault 단위 테스트 대역으로 유지합니다.

[구현 HTML](protocol-implementation.ko.html)과 [검증 증빙](../out/protocol-verification/protocol-validation.json)을 참고하세요.
네트워크 배포, 외부 감사, 실제 발행자 승인, 90% 커버리지, 모든 불변식별 상태기반
1,000개 시퀀스 검증은 완료되지 않았습니다. 기존 CollateralVault의 1,000개 시퀀스와
새 계산 속성 시퀀스는 이 전체 검증 요구사항을 대신하지 않습니다.
원문의 P2 장부가로 출금하는 모델은 미실현 손실을 자동 평가하지 않습니다.

테스트는 MockAuth로 호출 트리 검사를 수행하며 실제 서명 암호학/네트워크 통합 검증은 아니다.
기존 ABI와 호환되지 않으므로 기존 배포 업그레이드가 아닌 신규 배포·바인딩 생성이 필요하다.

```sh
make protocol-build
cargo test --manifest-path integration_tests/Cargo.toml --locked --offline
cargo test --manifest-path lending_vault/Cargo.toml --locked --offline
cargo test --manifest-path collateral_vault/Cargo.toml --locked --offline
```


## 2026-11-17 대여자 자격 정책 변경

- 아래 과거 검증 기록과 달리, 현재 고정 대여자의 마켓 생성에는 현금 SAC 자격만 요구한다.
- 해당 대여자는 기초 담보 승인 없이 자기 마켓의 LV 지분을 수령할 수 있다. Factory가 지분별 고정 대여자·현금 주소를 별도 persistent 키로 기록하고 조회 시 TTL을 연장한다.
- R-1의 원래 대여자 반환 사례는 성공하도록 변경했다. 다른 수령자의 모든 퇴장 경로까지 해결했다는 의미는 아니다.
- 차입자의 담보 자격, 일반 지분 수령자 정책, 실제 담보를 받는 청산 수령자의 자격은 유지한다.
- 기존 배포에는 새 등록 키가 없으므로 변경된 Factory를 새로 배포해야 한다.


</details>
