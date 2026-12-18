# radius-stellar

Radius Repo 인프라의 2.1 설계를 구현한 Stellar 스마트 컨트랙트 저장소입니다.

**[구현 구조·호출·권한·검증 HTML](docs/protocol-implementation.ko.html)** 을 브라우저에서 열면
12개 컨트랙트 구조도와 개시·만기 상환·출금·재담보 흐름을 볼 수 있습니다.
[설계 원문 v1.1](docs/repo-infra-on-stellar-technical-architecture.ko.html)과
[실행 증빙 JSON](out/protocol-verification/protocol-validation.json)도 함께 제공합니다.

현재 범위는 **12개 독립 WASM 구현, Soroban 테스트 환경 통합 검증, 모의 자산용 Testnet 콘솔 도구**입니다.
Mainnet 배포, 실제 자산 발행자 승인, 외부 감사 및 운영 키퍼는 아직 수행하지 않았습니다.

> [!WARNING]
> **외부 보안 감사를 받지 않은 실험용 코드임**
> - 실제 자산이나 Mainnet 운영에 사용하지 않음
> - 검증 범위는 로컬 Soroban 테스트 환경과 모의 자산 Testnet 콘솔에 한정됨
> - Apache-2.0 라이선스에 따라 어떤 보증도 없이 "있는 그대로" 제공됨

## 설계 문서 및 프로세싱 (v0.0.1)

전체 설계와 처리 흐름은 [Stellar 설계 문서 및 프로세싱 (v0.0.1)](https://carpal-coin-287.notion.site/Stellar-v0-0-1-4210727039a6806084a8e902dfc6b1a8)에 정리함

**개요**
- 목적: Ethereum Repo Market v0.0.1의 고정 만기·고정 금리 Repo 만기 처리 경로를 Stellar(Soroban)로 옮김
  - 담보: WisdomTree 토큰화 펀드
  - Soroban의 재진입 제한에 맞춰 컨트랙트 호출 구조를 다시 설계함
  - 만기 처리의 업무 로직은 Ethereum v0.0.1과 같게 유지함
- 자산 구조: WTGXX-USDC를 기본 페어로 삼음. 실제 담보·대출 자산은 마켓 생성 시 등록된 자산 중에서 지정함
  - 로컬 테스트 자산: RCOLL·RCASH 대역
- 기본 거래 흐름: 마켓 생성 → 대여금 예치 → 담보 볼트 준비 → 담보 예치·잠금·차입 → 만기 상환 → 담보 인출 → 대여자 환매
- 비교 기준: [repo-market v0.0.1](https://github.com/radiusxyz/repo-market/releases/tag/v0.0.1)
- 구현 이슈: [Milestone 1](https://github.com/radiusxyz/radius-stellar/milestone/1)

**검증 범위**
- `cargo test` 기반 단위 테스트와 WASM 통합 테스트는 로컬 Soroban 테스트 환경에서만 실행됨
- 실제 네트워크 실행은 아님
- Testnet 배포·거래 검증은 TODO, Mainnet 배포·운영 검증은 수행하지 않음
- 실제 WTGXX·현금 자산 발행자 연동, 운영 NAV 피드, WisdomTree API 동기화는 완료되지 않음

| 범위 | 현재 상태 |
| --- | --- |
| 마켓 생성, Registry 등록, ProtocolConfig 연동 | 구현 및 Soroban 테스트 환경 검증 |
| 예치, 차입, 추가 차입, 만기 전액 상환, 인출, 환매 | 구현 및 Soroban 테스트 환경 검증 |
| 3단계 재담보 및 종료 시나리오 | 구현 및 Soroban 테스트 환경 검증 |
| NAV 가격원 제안, 대기, 승인, 전환 | 구현 및 로컬 대역 피드 검증 |
| Bootstrap, 현재 ABI, 현금과 지분 단위 처리 | 구현 및 로컬 클라이언트 검증 |
| 실제 NAV 피드, 공개 네트워크 배포, 지갑 운영 | Future TODO |
| 조기·부분 상환, 청산, Keeper 운영 정책 | Future TODO |

**문서 구성**
- 설계 문서
  - 계약별 요약
  - 계층별 구조
  - 계층 간 주요 호출과 의존 관계
  - 공통 구현 기반
- 프로세싱
  - 사전 준비: 관리자 설정, 차입자 KYC·지갑 승인·담보 확보
  - 단계별 시퀀스: 단계마다 번호별 동작 설명과 Ethereum EVC 대비 Stellar 구현 비교를 포함함

| 단계 | 주체 | 처리 |
| --- | --- | --- |
| 1 | 대여자 | 마켓 생성 |
| 2 | 대여자 | 대여금 예치 및 LV 지분 수령 |
| 3 | 차입자 | CollateralVault 준비 및 담보 예치 |
| 4 | 차입자 | 담보 잠금 및 차입 |
| 5 | 차입자 | 만기 이후 전액 상환 및 담보 잠금 해제 |
| 6 | 차입자 | 담보 인출 및 CV 지분 환매 |
| 7 | 대여자 | LV 지분 환매 |

## 현재 만기 정책

Ethereum `main`의 `07dd265`를 기준으로 RepoMarket의 `isMatured()`가 `현재 시각 >= maturity`를 판정합니다. 정확한 만기부터 현금 예치·신규/추가 차입은 금지하고, 전액 상환을 허용하며 이자는 만기까지만 계산합니다. 별도 부도 선언과 MaturityController는 사용하지 않습니다. 청산 실행은 미지원입니다.

MarketParams는 10개에서 9개로 줄었고 `grace_period`, `MarketConfig.controller`, `Position.default_at`이 제거되었습니다. ABI·저장 구조가 달라 기존 배포를 자동 업그레이드할 수 없으며 신규 배포와 바인딩 갱신이 필요합니다.

## 구조

| 경로 | 역할 |
| --- | --- |
| `collateral_vault_factory/` | 보유자·자산별 Vault 배포·주소 예측·출처 조회 |
| `collateral_vault/` | 자유 담보·시장별 배정·동기화·압류 |
| `repo_router/` | 원자적 개시·보충·최종 검사 |
| `market_factory/` | 시장과 LendingVault 배포·깊이·만기·자산 출처 |
| `repo_market/` | P1/P2·발생 채무 조회·만기 검사·전액 상환·수수료 정산 |
| `lending_vault/` | 시장별 현금·SEP-56 Vault·SEP-41 청구권 지분 |
| `market_registry/` | Factory 승인·대기·취소와 공식 마켓·지분 출처 등록 |
| `protocol_config/` | 관리자 정책·자산별 이자 기준·LTV 상한·NAV 정책 |
| [`permission_adapter/`](permission_adapter/README.md) | 고정 updater의 KYC 승인·만료·철회 기록과 `is_address_whitelisted` 조회 |
| `price_feed_adapter/` | 온체인 USD NAV 피드 유효성·최신성 조회 |
| `participant_registry/` | SAC 자격·KYC 조회·신규 개시 pause·대리인 |
| `fixed_price_adapter/` | 불변 1:1 SAC 평가·직하위 LendingVault 지분 평가 |
| `price_adapter/` | 기본 배포에서 제외한 기존 외부 오라클 구현·회귀 테스트 |
| `repo_types/` | 공통 데이터·클라이언트 인터페이스·안전한 계산 |
| `integration_tests/` | 실제 계약 구현·혼합 통합 및 전체 WASM 테스트 |
| `vendor/openzeppelin/` | OpenZeppelin 0.8.0 원본, MIT 라이선스, SDK 29 연결 조정 |

과거 Rust 예제 `hello_world`, `sac_vault`, `mock_kyc`와 구형 P0 실행 도구는 제거했습니다.
`apps/web`은 Repo Testnet 검증 콘솔입니다. 과거 `packages/hello_world` 바인딩은 보존하지만 콘솔에서는 사용하지 않습니다.

## 빌드·검증·HTML 재생성

```sh
make protocol-build   # 현재 프로토콜 WASM → artifacts/
make protocol-test    # 빌드 + Rust·오라클 설정 테스트 + 증빙 JSON·HTML 생성
make protocol-report  # 마지막 증빙으로 HTML만 재생성
```

각 컨트랙트는 별도 Cargo 프로젝트이며 `rust-toolchain.toml`을 공유합니다.
공통 빌드 스크립트가 `target/protocol`을 공유해 중복 컴파일을 줄입니다.
`artifacts/`와 `out/`은 버전 관리에서 제외합니다. 소스·산출물 해시는 증빙 JSON에 기록합니다.
통합 테스트의 `include_bytes!`에 WASM이 필요하므로 먼저 빌드하거나 `make protocol-test`를 사용하세요.

기본 가격 정책은 [FixedPriceAdapter](fixed_price_adapter/README.md)입니다. WTGXX와 현금은 소수점 보정 후 1:1, 재담보 지분은 직하위 LendingVault의 `convert_to_assets`로 평가합니다. 신규 현금 예치·mint와 매 차입(추가 차입 포함)에는 별도의 PriceFeedAdapter로 온체인 NAV·최신성·floor를 검사합니다. 실제 운영 피드 주소와 자산 매핑은 아직 확정하지 않았습니다. [구현 구조·호출 흐름](docs/protocol-implementation.ko.html)를 참고하세요. 기존 [외부 오라클 구현](price_adapter/README.md)은 회귀 테스트용으로 별도 보존합니다.

각 컨트랙트의 README 및 [승인 규칙](docs/vault-authorization.md)을 참고하세요.

## 개발 환경

- Rust: `1.91.1`
- `soroban-sdk`: `29.0.1`
- Wasm target: `wasm32v1-none`
- Stellar CLI: `30.0.1` (CI·개발 컨테이너 고정)
- Node.js: `>=22.23.4`

위 버전은 저장소의 설정입니다. 네트워크 배포 전에는 대상 네트워크와의 호환성을 확인하세요.

## 사용 설명서와 스크립트

[Notion 사용 설명서 — 전체 배포와 Vault 예치·대출·상환 흐름](https://app.notion.com/p/40f0727039a6812395fce0d9957973fb)

[스크립트별 사용법](scripts/README.md)을 참고하세요. `make build`는 프로토콜 빌드,
`make test`는 로컬 전체 검증을 실행합니다. `make fmt`는 현재 Rust 프로젝트의 형식을 정리합니다.
Testnet 배포·거래 명령은 [스크립트 사용법](scripts/README.md)을 참고하세요.
구형 P0 도구와 그 전용 테스트는 제거했으며, 과거 검증 JSON은 이력 자료로만 보존합니다.

## 프론트엔드

```sh
npm ci
npm run setup
make protocol-build
export CONSOLE_DIRECTORY="$PWD/out/console-current-v2"
export CONSOLE_BOOTSTRAP_CONFIG="$PWD/out/bootstrap.json"
# 아래 설정 설명에 따라 out/bootstrap.json을 준비한 뒤 실행
npm run console:bootstrap
npm run console
```

`http://127.0.0.1:4321`에서 시장별 잔고, 담보 배정과 거래 해시를 확인합니다.
Bootstrap은 테스트 계정·SAC와 13종 WASM을 준비하고, Registry/ProtocolConfig 등 의존 계약 배포 → 관리자 정책·참여자 승인 → Factory 승인 → 마켓 생성 순서로 실행합니다.
[scripts/console/bootstrap.example.json](scripts/console/bootstrap.example.json)을 `out/bootstrap.json`으로 복사한 뒤 실제 Testnet 피드 주소·자산 식별자·소수점으로 수정하세요. 예시 WTGXX 식별자는 실제 피드 지원을 보장하지 않습니다. 피드는 PriceFeedAdapter의 인터페이스·Testnet network ID·USD 기준을 지원해야 합니다. 미설정이면 거래 제출 전에 중단하며 모의 NAV로 대체하지 않습니다. 실제 피드 연결·배포 검증은 Future TODO #47/#69입니다.
기존 ABI 상태는 새 배포에 재사용하지 않습니다. 별도 `CONSOLE_DIRECTORY`를 사용하고, 중단된 같은 배포를 재개할 때는 설정·WASM·namespace를 유지하세요.
`MarketParams` 9개 필드는 유지합니다. 생성 호출은 `create_market({request})`이며 일수 기준은 ProtocolConfig에서 읽고, 재담보 만기는 하위 마켓과 동일하게 설정합니다.
현금·기초 SAC는 7자리, LV 지분은 13자리입니다. 초기 현금 1토큰(10⁷ 최소 단위) → 지분 1개(10¹³ 최소 단위)로 표시상 1:1입니다. 이자가 쌓이면 지분 가격은 달라집니다. 콘솔은 실제 `decimals()` 조회값으로 입력·표시하며 `withdraw`는 현금 수량, `redeem`은 지분 수량을 받습니다.
콘솔은 로컬 서버가 테스트 계정으로 서명하여 실제 Testnet 거래를 제출합니다.
키는 선택한 `CONSOLE_DIRECTORY/keys.json`에 보관하며 브라우저에 전달하지 않습니다.
CLI와 웹 서버는 동일한 상태를 사용하므로 한 번에 하나만 실행하세요.

## 기능 개발

Rust 컨트랙트에서는 `soroban-sdk`를 사용하고, 프론트엔드·서버에서는
`@stellar/stellar-sdk`와 생성된 바인딩으로 호출합니다.
SDK는 실행 환경·인증·저장소·호출 도구를 제공하며 Radius의 업무 로직은 직접 구현합니다.
`poc-tmmf-repo`의 동작과 테스트를 참고해 필요한 기능을 하나씩 추가합니다.

나머지 예제와 AMM·대출 실습 스크립트는 제거했습니다.
`/ecosystem.html`은 정리 전 설명을 포함한 과거 참고 문서이며,
현재 구현 목록이나 확정된 마이그레이션 설계로 사용하지 마세요.

## 출처

Hello World는 [stellar/soroban-examples](https://github.com/stellar/soroban-examples)의
교육용 예제를 기반으로 합니다. 원본 저작권과 [LICENSE](LICENSE)를 유지합니다.

## 라이선스

이 프로젝트는 [Apache License 2.0](LICENSE)(`Apache-2.0`)으로 배포합니다.
`vendor/` 아래 외부 코드는 각 디렉터리의 LICENSE를 따릅니다.
