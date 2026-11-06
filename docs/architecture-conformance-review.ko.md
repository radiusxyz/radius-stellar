# 기술 아키텍처 v1.1 구현 대조

검토일: 2026-11-05. 대상: `repo-infra-on-stellar-technical-architecture.ko.html`과 현재 로컬 Rust 소스, Testnet 실행기.

## 판단

Repo의 핵심 구조는 설계에 부합한다. 개시 원자성, 시장별 담보 배정, 상환·청산, 재담보 깊이·만기 제한, SAC 통제에 따른 처리가 구현되어 있다. 다만 설계 그림을 전체 호출 그래프 또는 실제 자산 파일럿 완료 증빙으로 해석해서는 안 된다.

## 주요 대응

| 설계 | 구현 근거 | 확인 |
| --- | --- | --- |
| 보유자·자산별 담보 볼트 하나 | `collateral_vault_factory/src/lib.rs`: 주소 예측, owner 승인, 중복 배포 거부, 출처 기록 | Factory 테스트 |
| Router가 유일한 대출 개시 경로 | `repo_router/src/lib.rs`: deposit → lock → open_position → check_position. `repo_market/src/lib.rs`: router.require_auth | 직접 개시 우회 거부·최종 검사 실패 시 롤백 |
| 시장별 잠금·압류 격리 | `collateral_vault/src/lib.rs`: 등록 시장 확인, market.require_auth, 해당 배정분 한도 | 다른 시장 압류 거부·동시 Repo 격리 |
| 시장별 대여자·만기·고정금리 | `market_factory/src/lib.rs`, `repo_market/src/lib.rs`: 생성 조건 고정, ACT/360 P2 | 가격·이자 참조값, 만기 검사 |
| 현금과 담보 분리 | `lending_vault/src/lib.rs`: 현금·채권 회계. `collateral_vault/src/lib.rs`: 담보 회계 | 개시·상환·출금 |
| SEP-56/SEP-41 재사용 | `lending_vault/src/lib.rs`: OpenZeppelin Vault·FungibleToken 사용 | 표준 볼트·토큰 WASM 테스트 |
| 부도 후 청산 | Controller가 권한·기한 검사 후 Market.mark_default. 청산 기준 계산·실제 청산은 Market | 통지·우선 기간, 할인·수령 실패 롤백 |
| 재담보·Step-in | LV 지분 담보, Factory 깊이·하위 만기 제한, 현재 지분 보유 기반 claimant | 3단계 개시·초과 거부·지분 승계·원담보 유지 |
| 동결·회수 | 토큰 전송에서 SAC 적용. sync_balance가 자유 잔액 우선·배정분 비례 차감 | 동결 중 상환·해제, 회수·보충·조기 부도 |
| 신규 개시 pause와 퇴장 분리 | Registry pause는 신규 개시에 적용. 상환·자유 담보 인출에는 Registry 자격 검사 없음 | pause·자격 철회 후 상환·퇴장. SAC 동결 시 자산 전송은 제한 |

## 그림·문서에서 구분할 점

1. **단방향 문구는 콜백 금지 원칙이다.** 실제 개시는 Router → CV.deposit/lock, Router → Market.open_position → LV.pay_out, Router → Market.check_position 순서다. Registry·Factory·PriceAdapter 조회도 존재한다. 모든 호출이 예외 없이 `Router → Market → Vault → Token` 네 단계만 거치는 것은 아니다.
2. **발행자 승인은 별도 거래다.** CV Factory는 예측 주소를 제공하고 볼트를 배포한다. `set_authorized`를 자동 실행하지 않는다. Testnet 실행기가 mock 발행자 키로 사전 승인을 처리한다.
3. **MaturityController가 모든 청산 계산을 담당하지는 않는다.** Controller는 부도 선언 조건과 권한을 검사한다. `liquidation_threshold`와 `liquidate`는 RepoMarket에 있다.
4. **LendingVault는 OpenZeppelin 원본 그대로가 아니다.** 표준 구현을 재사용하면서 고정 대여자, 채권 회계, 수령 정책과 시장 전용 지급·정산을 추가한 Radius 계약이다. 지분 수령 정책은 MarketFactory가 Registry 자격과 정식 담보 볼트 출처를 함께 검사한다.
5. **FixedPriceAdapter는 현재 PriceAdapter로 확장됐다.** Fixed와 Oracle 모드를 지원한다. 현재 콘솔 배포는 Fixed 1:1이다. 가격 조회 시 LV 지분은 바로 하위 볼트의 자산·공급량으로 환산한다.
6. **대리인 등록은 범용 개시 위임과 다르다.** Registry의 delegate는 부도 선언·청산 권한 검사에 사용된다. Router.open은 여전히 holder.require_auth를 요구한다. 스마트 계정 정책·Freighter 기반 사용자 서명은 현 콘솔의 기능이 아니다.

## Testnet 실행과 파일럿 목표의 차이

- 실제 배포 자산은 RCASH·RCOLL이다. UI의 USDM1·WTGXX 표기는 목표 자산과 mock의 대응이다. 실제 WisdomTree/M1X 발행자 승인을 검증한 것은 아니다.
- 실행기 기본 금리는 연 12%, LTV는 모든 단계에서 92%, 통지·우선 기간 30초, 보충·기준 하락 기간 60초다. 문서의 24시간·2/3단계 85%/78% 등은 파일럿 예시다. 계약은 시장별 설정을 받지만 현 UI는 이 조건 전부를 입력받지 않는다.
- Testnet 검증은 정상 개시·약정 P2 조기 상환·동결 차단·복구·담보 인출을 확인했다. 부도·청산·3단계 재담보·공유 볼트 격리는 로컬 SDK 테스트에서 확인했으며 전체가 공개 네트워크에서 검증된 것은 아니다.
- `keep_alive` 기능은 있지만 자동 운영 키퍼·모니터링 서비스, 실제 자산 파일럿, 외부 감사는 별도 작업이다.
- I-1/I-2는 1,000개 무작위 시퀀스 테스트가 있다. I-3/I-4는 깊이·만기 경계 통합 테스트가 있으나 문서 인수 조건의 각 1,000개 무작위 시퀀스는 확인하지 못했다. 90% 라인 커버리지도 이번 검토에서 측정하지 않았다.

## 재현 명령과 검증 범위

이번 실행 결과: 통합 39개, CollateralVault 16개, CollateralVaultFactory 5개, LendingVault 13개로 총 **73개 통과, 실패 0개**. CollateralVault의 1,000개 무작위 시퀀스도 통과했다.

```bash
cargo test --manifest-path integration_tests/Cargo.toml --locked --offline
cargo test --manifest-path collateral_vault/Cargo.toml --locked --offline
cargo test --manifest-path collateral_vault_factory/Cargo.toml --locked --offline
cargo test --manifest-path lending_vault/Cargo.toml --locked --offline
```

통합 테스트는 현재 Rust 소스와 기존 `artifacts/` WASM을 사용한다. 이번 대조에서는 WASM을 새로 빌드하거나 네트워크 거래를 제출하지 않았다. 테스트 통과는 외부 보안 감사나 운영 적합성 보증을 의미하지 않는다.
