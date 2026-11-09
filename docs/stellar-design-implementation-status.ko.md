# Stellar 기본 구현 설계 분석 및 Testnet 검증 현황

작성 기준: 2026-11-09. AJ님이 공유한 「Stellar 기반 Repo 인프라: 기술 아키텍처」의 2~7장을 현재 로컬 소스와 기존 Testnet 증빙에 대조한 문서다. Ethereum Happy Path 설계 논의 결과에 따라 세부 범위는 조정할 수 있다.

## 1. 현재까지의 결과

시장 생성, 승인·자격 검사, 현금·담보 예치, 대출 개시, 상환·정산, 부도·청산, 재담보·승계, 공유 Vault 할당, 동결·회수 처리를 기본 구현했다. 최근 사용자 구성 배치와 시장별 연간 일수 기준도 추가했다.

현재 로컬 통합 테스트는 48개 통과이며, 이 중 신규 배치 테스트는 7개다. 9종 계약 WASM 빌드도 통과했다.

9종은 Radius가 신규 구현한 8종과 OpenZeppelin Stellar Contracts의 기존 볼트·토큰 구현을 재사용해 확장한 DebtVault 1종으로 구성된다. DebtVault는 ERC-4626 계열의 자산·지분 환산 모델을 Stellar에서 구현한 볼트와 SEP-41 지분 토큰을 기반으로, 고정 대여자 제한·시장 전용 지급 및 정산·채권 회계·지분 수령 자격 정책을 추가했다. 따라서 기존 계약을 그대로 사용하는 것은 아니며, Radius가 확장한 DebtVault도 별도 WASM으로 빌드하고 통합 테스트한다.

이 결과는 전체 설계 인수 조건이나 공개 Testnet 검증 완료를 뜻하지 않는다.

상태는 다음과 같이 구분한다.

- **구현**: 현재 소스에 해당 로직이 존재한다.
- **로컬 검증**: SDK 테스트 원장 또는 WASM 통합 테스트에서 확인했다.
- **Testnet 일부 검증**: 변경 전 배포에서 특정 흐름의 실제 거래 증빙이 있다.
- **Testnet 미검증**: 해당 흐름 또는 최신 버전의 실행 증빙을 아직 확보하지 않았다.

## 2. 컨트랙트별 기본 설계와 구현

| 구성 요소 | 설계 분석 및 현재 구현 | 근거 |
| --- | --- | --- |
| CollateralVaultFactory | 보유자·자산별 Vault 주소 예측, 소유자 승인 배포, 중복 방지, 정식 Vault 출처 기록. 발행자 승인은 별도 절차 | collateral_vault_factory/src/lib.rs |
| CollateralVault | 자유 잔고와 시장별 할당 분리. 소유자 승인 예치·인출, Router 및 소유자 승인 잠금, 해당 시장만 해제·압류. 최대 10개 할당 | collateral_vault/src/lib.rs |
| RepoRouter | open의 예치→잠금→개시→최종 검사 원자 실행. top_up과 사용자 구성 batch 제공 | repo_router/src/lib.rs |
| MarketFactory | 고정 대여자와 시장 조건 검증, RepoMarket·DebtVault 동시 배포, 재담보 깊이·만기 제한 | market_factory/src/lib.rs |
| RepoMarket | 원금·약정 상환액 기록, 상환, 발생 이자 상환, 마진콜, 부도 상태, ladder·할인·청산·손실 정산 | repo_market/src/lib.rs |
| DebtVault | 고정 대여자의 현금 예치와 지분 발행, 시장 전용 지급·정산, 현금과 채권 회계, 지분 전송 자격 제한 | lending_vault/src/lib.rs |
| ParticipantRegistry | SAC 보유 승인 조회, 신규 개시 pause, 대리인 등록. 잔고가 양수인지로 자격을 판정하지 않음 | participant_registry/src/lib.rs |
| MaturityController | 만기·치유 기한과 통지 기간, 현재 청구권 보유자·대리인 권한에 따른 부도 선언 | maturity_controller/src/lib.rs |
| PriceAdapter | 고정 가격 및 Oracle 모드, 담보·현금 환산, DebtVault 지분의 기초자산 환산, 누락·오래된 가격 등 거부 | price_adapter/src/lib.rs |

### DebtVault와 Stellar 표준 적용

DebtVault는 시장별 현금을 보관하고 대여자의 청구권을 지분 토큰으로 발행하는 계약이다. OpenZeppelin Stellar Contracts의 Rust 패키지 `stellar-tokens 0.8.0`에서 `FungibleVault/Vault`와 `FungibleToken/Base`를 재사용한다.

| 구분 | 적용 내용 |
| --- | --- |
| 볼트 모델 | ERC-4626의 자산 예치·지분 발행·환산·환매 모델을 Stellar에 맞춘 OpenZeppelin 구현 사용. Stellar의 대응 볼트 표준은 SEP-56 |
| 지분 토큰 | SEP-41 인터페이스 기반으로 잔고·전송·승인 등을 제공하는 DebtVault 지분 |
| 기초 현금 | SAC로 노출되는 현금 자산. Testnet 구성에서는 RCASH를 USDM1 대역으로 사용 |
| 담보 | WTGXX 또는 다른 DebtVault의 지분을 CollateralVault에 예치 |
| Radius 추가 정책 | 고정 대여자만 현금 예치, 시장 전용 지급·정산, 유휴 현금과 잔여 채권 회계, 지분 수령 자격 제한 |

**SEP-41은 토큰 인터페이스이고, SEP-56은 토큰화 볼트 표준이다.** 따라서 “ERC-4626 대신 SEP-41 볼트를 사용했다”보다는 “ERC-4626 계열의 볼트 모델을 구현한 OpenZeppelin Stellar 볼트를 재사용하고, 지분은 SEP-41 토큰으로 제공한다”가 정확하다. SEP-41 자체가 ERC-4626을 바탕으로 만든 볼트 표준이라는 의미는 아니다.

대여자가 현금을 예치하면 DebtVault 지분을 받는다. 이 지분은 WTGXX가 아니라 해당 Vault의 자산에 대한 청구권이며, 자격 있는 주소나 정식 CollateralVault로 이동할 수 있어 재담보에 사용된다. 지분과 기초 현금의 환산 비율은 Vault 회계에 따르므로 항상 1:1인 것은 아니다. Sandbox WTGXX와 RCASH의 Fixed 1:1 가격 설정은 별도의 담보 평가 정책이다.

구현 근거: `lending_vault/Cargo.toml`, `lending_vault/src/lib.rs`, `vendor/openzeppelin/stellar-tokens/src/vault/mod.rs`.
참고: [OpenZeppelin Stellar Vault](https://docs.openzeppelin.com/stellar-contracts/tokens/vault/vault), [Stellar SEP-56](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0056.md).

## 3. EVC 역할을 Stellar에서 나눈 방식

| EVC에서 맡던 역할 | 담당 컨트랙트 | Stellar 구현 및 책임 |
| --- | --- | --- |
| 담보를 통제하는 시장과 권한 연결 | **CollateralVault**, MarketFactory | CollateralVault가 시장별 `allocation`을 보관하고 시장 승인을 검사한다. MarketFactory는 등록 시장과 담보 자산의 출처 정보를 제공한다. |
| 담보 통제·압류 제한 | **CollateralVault**, RepoRouter, RepoMarket | CollateralVault가 `lock/release/seize` 권한과 할당 한도를 강제한다. 잠금은 Router와 소유자 승인으로, 해제·압류는 해당 시장 승인으로 수행한다. |
| 여러 호출의 원자적 실행 | **RepoRouter** | `open()` 및 `batch()`가 하위 계약 호출을 순서대로 실행한다. 오류를 전파하고, 전체 거래 롤백은 Soroban 실행 환경이 보장한다. |
| 종료 시 포지션 검사 | **RepoRouter + RepoMarket** | Router가 최종 검사를 호출하고 batch의 영향받은 시장을 추적한다. RepoMarket의 `check_position/check_margin`이 채무·담보 가치를 판단하고 치유 상태를 관리한다. 담보 수량은 CollateralVault, 가치 환산은 PriceAdapter가 제공한다. |
| 사용자·오퍼레이터 승인 | **RepoRouter·CollateralVault·RepoMarket + ParticipantRegistry** | 각 진입점이 `require_auth()`로 필요한 승인을 요구하고 Soroban이 호출 승인 트리를 검증한다. ParticipantRegistry가 부도·청산 대리인 등록 정보를 관리하며, MaturityController와 RepoMarket이 해당 경로의 청구권·대리인 권한을 검사한다. |

EVC 자체를 이식한 것은 아니다. 담보 회계·권한은 Vault에, 호출 조합은 Router에, 채무·건전성 판단은 Market에 나눈 구조다. 모든 하위 호출 오류를 최상위 거래 실패로 전파하여 전체 상태 변경을 롤백한다.

### 사용자 구성 배치

batch(holder, actions)는 등록된 Radius 시장에 대해 1~16개 작업을 순서대로 실행한다.

- 개시: Deposit → Lock → Open
- 보충: Deposit → Lock
- 상환·인출: Repay → Withdraw

사용자는 작업 목록 전체에 승인하고, Vault 소유자·자산·시장 출처·Router 바인딩과 각 하위 호출 권한을 검사한다. 공유 Vault의 다른 시장도 최종 검사 대상으로 수집한다. 신규 대출은 최종 LTV를 강제하고, 기존 포지션은 check_margin으로 치유 상태를 갱신한다. 일부 보충 후 여전히 부족하더라도 보충 자체는 허용한다. 포지션 없는 잠금만 남기는 배치는 거부한다.

외부 임의 계약·함수 실행이나 모든 중간 검사의 지연은 지원하지 않는다. 기존 직접 상환·인출 경로도 유지한다. 원문의 “상환·인출은 Router를 거치지 않는다”에 선택적 배치 경로를 추가한 확장이므로 설계 리뷰에 포함해야 한다.

## 4. 주요 흐름별 구현·검증

| 흐름 | 현재 구현 및 로컬 검증 | Testnet 증빙 |
| --- | --- | --- |
| 시장 생성·현금 공급 | 대여자 승인·자격, 조건 고정, DebtVault 예치·지분 발행 | 기존 mock 환경에서 일부 확인. 최신 ABI 미검증 |
| Repo 개시 | 보유자 승인, 예치·할당·P2 기록·현금 지급·최종 LTV·롤백 | 기존 mock 환경에서 확인. 최신 버전 재검증 필요 |
| 약정 P2 상환·담보 반환 | 전액 상환→채무 정산→할당 해제→자유 담보 인출 | 기존 배포의 만기 전 약정액 상환·반환 확인 |
| 정상 만기 Path 전체 | 상환·정산 및 대여자 지분 환매 로직 존재 | 실제 만기까지 대기 후 상환·담보 반환·대여자 환매를 묶은 전체 증빙 미확보 |
| 발생 이자 조기 상환 | repay_accrued에 지급자와 고정 대여자 승인 요구 | 미검증 |
| 부도·청산 | 통지·우선 기간, 청구권자 할인 0, 제3자 할인·ladder, 수령 실패 롤백 | 미검증 |
| 재담보·승계 | 3단계 개시, 깊이·만기 제한, 지분 압류 후 청구권 승계 | 미검증 |
| 하나의 Vault로 여러 Repo | 시장별 할당·압류 격리, 다른 시장 상환 유지 | 미검증 |
| 발행자 동결·복원 | 담보 전송 제한 중 현금 상환·할당 해제 가능 | 기존 mock 환경에서 확인. 동결 중 인출 실패는 시뮬레이션 거부이며 제출 거래가 아님 |
| clawback·마진콜·치유 | 자유 잔고 우선 손실 흡수, 나머지 비례 배분, check_margin, 보충·조기 부도 | 미검증 |
| 사용자 구성 batch | 성공·권한·최종 실패·상환 후 인출 실패 롤백·부분 치유·공유 시장 추적 | 신규 기능으로 미배포·미검증 |
| 연간 일수 기준 선택 | year_basis_days로 ACT/360·365·366 등 양의 정수 분모 사용 | 신규 ABI로 미검증 |
| Oracle 가격 경로 | 가격 누락·정밀도·기준통화·신선도 검사와 로컬 대역 테스트 | 목표 두 자산을 사용하는 실제 가격 경로 미검증 |

### 기존 Testnet 검증의 정확한 범위

2026-11-05 기록은 mock RCASH·RCOLL과 Fixed 1:1 가격을 사용했다.

현금 100 예치 → 담보 100 예치 → 원금 90 개시 → 담보 Vault 동결 → 약정 P2 전액 상환 → 동결 중 인출 차단 → 승인 복원 → 담보 100 인출을 확인했다. 마지막 잔여 채무는 0, CollateralVault 담보는 0이었다.

- 개시: https://stellar.expert/explorer/testnet/tx/fc8cfd0d493837bf83e5d78ebaab904da952c1e7908eca314328c1a7b55e3c6d
- 상환: https://stellar.expert/explorer/testnet/tx/6425849be8ab3eb808643a89c67a7fec9e925b5abb77b188b62819684bf3bde4
- 담보 반환: https://stellar.expert/explorer/testnet/tx/01452fca7a4a51fddca71bf9166644f7b2061b61ce3e7fdbaf94a7bef0379f76

근거: docs/testnet-console.ko.md, out/console/testnet-smoke.json. 현재 소스의 새 ABI·배치를 검증한 거래로 해석하지 않는다.

## 5. 설계에서 명확히 구분한 부분

1. **시장 생성과 자금 공급은 별개다.** 자산 보유 승인은 자격이고, 실제 잔고는 예치·전송 시 검사된다.
2. **담보 예치는 자유 잔고로 들어간다.** 보유자가 승인한 Router 호출이 시장별 할당으로 잠근다. 다른 차입자가 임의로 가져가는 공동 담보 풀이 아니다.
3. **정상 만기와 자동 실행은 별개다.** 상환 호출은 구현되어 있으나 시각 도달만으로 자동 상환하지 않는다. 자동화에는 지급자 승인 방식·자금 확보·실패 재처리 설계가 필요하다.
4. **가격 결정은 시장별 고정 금리다.** P2를 개시 때 정하며, year_basis_days는 사용자 요청으로 원문의 ACT/360 고정 예시를 확장했다. 30/360이나 달력 기반 ACT/ACT까지 지원하는 것은 아니다.
5. **청산 ladder는 borrow_ltv에서 0까지 하락한다.** liquidation_ltv 파라미터가 있다는 이유로 이것을 현재 ladder 시작점으로 설명하지 않는다. 해당 파라미터의 독립적인 사용 의도는 설계 논의에서 확정해야 한다.
6. **청구권자는 할인 없이 청산한다.** 제3자는 우선 기간·ladder·자격 조건을 충족해야 하며 지급액 ÷ (1−할인율)에 해당하는 담보 가치를 계산한다. 실제 수량에는 정수 반올림과 할당 한도가 적용된다.
7. **자격 철회와 SAC 동결은 다르다.** Radius는 상환·자유 담보 인출에 신규 진입 자격 검사를 추가하지 않지만 SAC가 전송을 거부하면 담보 인출은 실패할 수 있다.
8. **자동 감시는 아직 없다.** clawback 이후 check_margin 호출과 TTL 연장은 외부 실행 주체가 필요하다.
9. **Fixed 가격 파일럿과 Oracle 확장은 구분한다.** 원문의 고정 가격 경로를 먼저 Testnet에서 검증할 수 있다. 목표 자산의 실제 피드는 별도 연결·검증 과제다.

## 6. 미구현·미연결 작업

### 이슈: WisdomTree Sandbox API 접근 권한 및 테스트 자산 확보 필요

- **우선순위:** P1(제안)
- **상태:** 외부 의존성 대기 — Sandbox 계정·API 인증 정보 미발급.
- **영향 범위:** WisdomTree Connect를 통한 Sandbox WTGXX 확보와 지갑 승인 절차 연동이 진행되지 않아, 공식 Sandbox 자산 기반 Repo 실행 검증이 남아 있다. 기존 RCASH·RCOLL 모의 자산 Testnet 검증이나 공개 SAC 조회에 API 인증이 필요한 것은 아니다.
- **현재 확인:** 공개 Stellar Testnet에서 Sandbox WTGXX SAC의 symbol·decimals 조회 성공. 이는 토큰 지급·보유자 및 Vault 승인·Repo 거래 완료를 의미하지 않는다.
- **필요 정보:** Sandbox 사용자 계정, API client_id/client_secret, 조직 역할(Direct 또는 Moderator), 테스트 WTGXX 지급 방법, CollateralVault C 주소의 보유 승인 절차.
- **후속 작업:** 접근 토큰 발급 → 조직 권한 확인 → 지갑 등록·Connect 승인 및 SAC 보유 승인 각각 확인 → WTGXX 확보 → RCASH와 Fixed 1:1 구성으로 예치·대출·상환·담보 반환 검증.
- **완료 기준:** 인증·권한 확인, 토큰 수령과 보유 승인 확인, 공식 Sandbox 자산을 사용하는 Testnet 거래 해시 및 전후 잔고·잔여 채무 증빙 확보.
- **구분:** 계약 로직 미구현이나 edge case가 아니라 공식 Sandbox 자산 연동을 위한 접근·자산 확보 이슈다. 계정 발급만으로 Vault 승인과 토큰 확보가 자동 완료되는 것은 아니다.


우선순위는 제안이며, 담당자와 기간은 팀에서 지정한다. 구현된 기능의 Testnet 미검증과 혼동하지 않는다.

| 우선순위 | 작업 | 현재 빈 부분 | 완료 기준 |
| --- | --- | --- | --- |
| P1 | 배치 콘솔·CLI 연결 | 계약 batch는 구현, 사용자 작업 편집·승인·실행 UI는 미연결 | 작업 목록 표시, 시뮬레이션, 승인, 제출, 결과·롤백 확인 |
| P1 | 상태 감시 실행기 | 자동 check_margin·만기 감시·알림 서비스 미구현 | Testnet 포지션 추적, 주기 호출, 중복·실패 재시도, 알림 증빙 |
| P1 | TTL 키퍼 | keep_alive는 존재, 자동 스케줄·운영 추적 미구현 | 열린 포지션·할당·시장 TTL 연장 및 아카이브 방지 증빙 |
| P1 | 보안·운영 문서 | 설계 설명은 있으나 인수 조건에 맞춘 STRIDE 위협 모델·모니터 계획·장애 런북 완료 근거 미확인 | 9개 계약 흐름도, 위협별 대응·모니터 또는 감시 불가 사유, 담당 채널, 동결·회수·키퍼 장애 대응 |
| P2 | TypeScript SDK | 실행기 스크립트는 존재, 공개 npm SDK와 외부 통합 계약은 미완료 | 지원 함수·타입·오류·승인 안내, 개시/재담보/청산 예제 3개 |
| P2 | 실제 자산 가격 연결 | 어댑터·점검 도구는 구현, 확인된 목표 피드와 운영 정책은 미확보 | Testnet에서 사용할 공급자·피드 매핑·정밀도·허용 지연 확정 및 실패 시나리오 검증 |
| 협의 | 자동 상환 | 수동 상환 로직과 별개로 미구현 | 자동 실행이 요구사항인지 합의 후 승인·잔고 부족·기한·재시도 정책 설계 |
| 협의 | 스마트 계정 위임 정책 | 부도·청산 대리인은 존재, 범용 개시 위임 정책은 미구현 | 필요 시 제한 권한과 사용자 승인 모델 확정 |

외부 임의 함수 배치와 다른 자산으로 담보 대체(substitution)는 현재 지원 작업 범위에 포함하지 않는다. 특히 담보 대체는 AJ님 원문에서도 범위 밖이다.

## 7. 구현되어 있으나 Testnet 검증이 남은 작업

| 순서 | 작업 | 완료 기준 |
| --- | --- | --- |
| 1 | 최신 WASM·ABI로 별도 Testnet 환경 배포 | 9종 계약의 버전·해시·주소·네트워크·시장 설정 기록. 기존 거래 이력 보존 |
| 2 | 만기 Path 완주 | 실제 만기 대기 → P2 상환 → 담보 반환 → 대여자 지분 환매 및 현금 수령. 각 잔고·채무·거래 해시 기록 |
| 3 | 조기 상환 두 종류 | 약정 P2 조기 상환 및 대여자 공동 승인 발생 이자 상환, 승인 누락 거부 |
| 4 | 청산 Path 완주 | 만기 미지급·부도 선언·통지·우선 기간·ladder, 청구권자 할인 0 및 제3자 할인 청산 |
| 5 | 공유 Vault 두 시장 | 한 시장 부도·청산 중 다른 시장의 할당 유지, 만기 상환·인출 |
| 6 | 재담보·승계 | 3단계 개시, 4단계 거부, 중간 부도·지분 승계, 원담보 위치·양끝 채무 확인 |
| 7 | clawback 두 경로 | 회수→마진콜→보충으로 치유 / 회수→미치유→부도 |
| 8 | batch 공개 네트워크 검증 | 개시·상환/인출·부분 보충·공유 시장 검사 및 실패 롤백. 승인 트리·자원 사용량 기록 |
| 9 | 연간 일수 설정 | 360·365 기준의 독립 기대값과 P2·조기 상환·조기 부도 금액 대조 |
| 10 | 자원 측정 | 3단계 최상위 개시·기초 청산·중간 승계·10개 할당 sync 및 배치 측정. 측정 당일 Testnet 한도 대비 비율 공개 |

원문 산출물 6의 최소 10개 Testnet 시나리오를 증빙 단위로 관리한다. “CLI에서 호출할 수 있음”은 “Testnet 실행 완료”가 아니다.

## 8. 로컬 검증 보강 및 설계 리뷰 과제

- I-1~I-4 각각 최소 1,000개 무작위 시퀀스라는 인수 조건을 매핑한다. 기존 I-1/I-2 시퀀스와 깊이·만기 경계 테스트를 모든 불변식의 인수 완료로 간주하지 않는다.
- 라인 커버리지 90% 목표를 실제 측정하고 부족한 영역을 보완한다.
- 원문 개시 6단계별 실패·롤백, 가격 계산 최소 20개 사례, 반올림, 권한·만기 경계에 테스트 이름을 연결한다.
- 새로운 batch의 최대 작업·공유 Vault 조합에 대한 자원 한도와 실패 경로 테스트를 보강한다.
- year_basis_days·batch 추가와 liquidation_ltv의 사용 의도를 Ethereum Happy Path 논의 결과에 맞춰 리뷰한다.

## 9. 문서와 코드 확인 순서

1. 원문 설계: Stellar 기반 Repo 인프라: 기술 아키텍처.
2. 구현 설명: docs/protocol-implementation.ko.html.
3. 호출·권한·배치 상세: repo_router/README.md 및 각 계약 README.
4. 로컬 검증 근거: integration_tests/src/test.rs.
5. Testnet 실행과 기존 거래 증빙: docs/testnet-console.ko.md.
6. 이번 현황 문서: docs/stellar-design-implementation-status.ko.md.

최근 소스 변경은 아직 커밋·게시되지 않은 로컬 작업을 포함한다. 기존 GitHub 브랜치 링크만으로 최신 구현을 확인할 수 있다고 가정하지 않는다.

## 10. WisdomTree Sandbox 자산 연결 준비

공식 WisdomTree Connect의 Stellar 주소 목록에서 Sandbox 15개, Production 17개 항목을 수집했다. WTGXX는 각 환경의 Horizon 조회와 대조했다. Production 정보는 주소 구분을 위한 참조이며 실행 검증 범위는 Testnet이다.

| 항목 | Sandbox | Production 참조 |
| --- | --- | --- |
| 네트워크 | Stellar Testnet | Stellar Mainnet |
| 상품명 | WTGXX | WTGXX |
| Stellar 자산 코드 | WTGXX | WTGX |
| 발행자 | `GDWX57UMNG57P3NUBZBJQ5YCU32FJ63XTK3PGLNH5U4PKXRMJRVCBBNB` | `GDMBNMFJ3TRFLASJ6UGETFME3PJPNKPU24C7KFDBEBPQFG2CI6UC3JG6` |
| 도출한 SAC | `CBDVLAUT54ZOBWTTPTIIJUYUSVCBYCTTPUAYUV77TI3DPNQA64LSKSQT` | `CCDI4CNUSRI2UYQ2F44VVUB47WNYQL552SQLL5KT6JQHDTTOS4PAWQ5G` |

공식 페이지의 G 주소는 발행자 계정이다. SAC는 자산 코드·발행자·네트워크로 도출했으며, 도출만으로 현재 SAC 배포 여부를 확인한 것은 아니다. 두 환경의 WTGXX 발행자 모두 보유 승인·동결·회수 플래그가 설정되어 있다.

Testnet 구성은 **Sandbox WTGXX를 담보로, RCASH를 USDM1 대역의 현금으로 사용하고 토큰 단위 가격을 1:1로 고정**한다. WisdomTree의 두 환경 목록에는 USDM1이 없었으며, 이 사실만으로 다른 발행자의 USDM1 Testnet 자산이 없다고 단정하지 않는다.

가격 1:1은 테스트용 평가 가정이며 실제 환매·교환 보장이 아니다. 담보 100의 평가액이 현금 100이어도, 차입 LTV 92%라면 이자를 포함한 P2는 92 이내여야 한다. 이 Fixed 구성의 테스트는 실제 Oracle 피드 확보와 별개로 진행할 수 있다.

### 완료한 작업

- 공식 환경별 주소 목록 수집 및 WTGXX 코드·발행자 대조.
- 네트워크별 SAC 주소 계산.
- Testnet 자산 식별 설정 반영 및 Sandbox WTGXX + RCASH 1:1 연결 준비 명세 작성.
- 기존 실행 환경은 유지. 아직 Sandbox 토큰 지급·승인·Repo 거래를 완료하지 않음.

### 남은 연결·Testnet 검증

1. WisdomTree Sandbox 토큰 지급 방법 확인 및 테스트 토큰 확보.
2. 보유자와 예측 CollateralVault 주소의 발행자 승인 확보.
3. Testnet SAC 배포 상태 확인.
4. 사용할 RCASH 발행자·SAC 주소 확정 및 실행기 연결.
5. 정확한 두 자산을 지정한 별도 Factory·Fixed PriceAdapter·Market 배포.
6. 예치·대출·상환·담보 반환을 실행하고 잔액·채무·거래 해시 기록.

설정 근거: `config/assets/wisdomtree-connect.stellar.json`, `config/assets/repo-wisdomtree-sandbox.json`. 후자는 실행기가 자동 배포하는 설정이 아니라 연결 준비 명세다.

출처: [공식 Sandbox 주소](https://docs.wisdomtreeconnect.com/smart-contracts/addresses?chain=stellar&env=sandbox), [공식 Production 주소](https://docs.wisdomtreeconnect.com/smart-contracts/addresses?chain=stellar&env=production).



## 용어와 코드 이름

[담보 잔고·할당·지분·상환액·승인 용어 기준](protocol-terminology.ko.md)을 참고한다. 자유 담보 잔고는 **Unencumbered Balance**, 시장별 담보 할당은 **Allocation**, 잠긴 담보 전체는 **Encumbered Collateral**로 표기한다.
