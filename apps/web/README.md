# Radius Testnet 검증 콘솔

실제 Testnet의 mock RCASH·RCOLL과 Repo 프로토콜을 사용하는 로컬 웹 앱입니다.
LendingVault의 현금·청구권·지분, CollateralVault의 실제 잔고·자유 담보·시장별 배정,
거래 해시·원장 확정 여부·동작 전후 잔액을 보여 줍니다.

## 실행

저장소 루트에서 Node 22.23.4 이상과 Rust/Stellar CLI가 설치된 환경을 사용합니다.

```bash
npm ci
npm --prefix apps/web ci
make protocol-build
export CONSOLE_DIRECTORY="$PWD/out/console-current-v3"
export CONSOLE_BOOTSTRAP_CONFIG="$PWD/out/bootstrap.json"
# 루트 README의 Testnet console 절에 따라 실제 SEP-40 설정을 먼저 준비함
npm run console:bootstrap
npm run console
```

브라우저에서 `http://127.0.0.1:4321`을 엽니다. 기본 시장은 예치 전 상태입니다.
대여자 현금 예치 100 → 개시(신규 예치량 100, 잠금량 100, 원금 80) → 전액 상환 → 담보 인출을 순서대로 실행합니다.
별도 DepositVault는 없으며, 현금은 LendingVault에, 담보는 CollateralVault에 예치합니다.

`console:bootstrap`은 Friendbot 자금 공급, 발행자 플래그, trustline·보유 승인,
mock 자산 지급, 13종 WASM 업로드, 공용 컨트랙트 10개 배포, 시장·현금 볼트·담보 볼트 생성을 수행합니다.
기본 평가는 고정 1대1이며 신규 현금 예치와 차입에는 별도 NAV 검사가 적용됩니다.
검증 계정 키는 gitignore 대상 `$CONSOLE_DIRECTORY/keys.json`에 권한 0600으로 저장합니다.
공개 주소와 거래 기록은 `$CONSOLE_DIRECTORY/state.json`에 있습니다. 키 파일을 공유하지 마세요.
이 서버는 localhost 전용이며 임의 컨트랙트 호출 API를 제공하지 않습니다.

## 한 거래로 개설하기

대여자의 현금 공급과 볼트 배포·승인은 개설 전 준비 단계임. 보유자는 4단계 Repo 개시에서 아래 값을 한 번에 입력함

| 필드 | 의미 | 신규 담보만 | 혼합 | 기존 담보만 |
| --- | --- | ---: | ---: | ---: |
| `deposit_amount` | 지갑에서 새로 예치할 담보 | 100 | 50 | 0 |
| `amount` | 이번 마켓에 잠글 담보 | 100 | 100 | 100 |
| `principal` | 지급받을 원금 | 80 | 80 | 80 |

- 신규 예치량 생략 시 0으로 처리함. 지분 담보는 해당 마켓의 소수점 정밀도를 따름
- 기존 자유 담보와 신규 예치량의 합이 잠금량 이상이어야 함. 단독 예치 `deposit_collateral`은 선택 사항임
- 개설 거래가 실패하면 같은 거래 안의 예치·잠금·지급이 취소됨. 앞서 별도로 예치한 담보는 유지됨
- 기본 서명은 콘솔 테스트 키를 사용함. 외부 지갑으로 서명할 때는 콘솔이 지원하는 지갑에서 마켓 보유자와 동일한 Testnet 계정을 사용해야 함
- 외부 지갑에서 서명을 거절하면 콘솔 키로 대신 서명하지 않음

### 차입 전 예상 P2 조회

1. 4단계 **Repo 개시**에서 신규 예치량, 이번에 추가로 잠글 담보량, 차입 원금을 입력함. 기존 할당만 사용할 때는 예치량과 잠금량에 모두 0을 입력할 수 있음
2. **예상 P2 조회**를 누르면 서명이나 거래 제출 없이 차입 후 예상 만기 상환액과 시뮬레이션 원장이 표시됨. 추가 차입 시 기존 채무를 포함한 전체 금액임
3. 입력을 변경하면 이전 결과가 지워짐. 실행 버튼을 누르면 확인창을 열기 전에 다시 조회함. 시뮬레이션이 실패하면 오류를 표시하고 서명을 요청하지 않음
4. 실행 후 **포지션 & 담보 배정**에서 확정 만기 상환액(`position.due`)을 확인함. 조회와 실제 개설의 원장 시각이 다르면 P2도 달라질 수 있음. 현재 발생 채무(`debtOf`)는 별도 표시함

`POST /api/open/preview`는 실제 개설과 같은 `RepoRouter.open` 인자로 [Stellar RPC 시뮬레이션](https://developers.stellar.org/docs/data/apis/rpc/api-reference/methods/simulateTransaction)을 수행함. 선택한 마켓이 발행한 `position_opened` 이벤트의 보유자, 원금, 만기가 요청과 일치할 때만 `p2`를 사용함. 해당 이벤트는 시뮬레이션 결과이며 원장에 기록되지 않음

### 실제 Stellar Wallet 서명 요청 1회 확인

- 상태는 검증 대기 중이며 지갑 연결 방식은 추후 결정함
- 지갑 연결 동의는 제외하고 보유자가 예치·잠금·차입을 한 번에 승인할 때 거래 서명 요청이 1회인지 확인함
- 제출 후 콘솔 해시와 Testnet 거래 해시가 일치하고 해당 거래에 보유자 서명 1개와 `RepoRouter.open` 오퍼레이션 1개가 있는지 확인함
- 실제 지갑의 서명 요청 횟수와 거래 해시를 함께 기록함. 테스트 키나 지갑 대역의 결과만으로 완료 처리하지 않음

## CLI 실행

웹 서버를 Ctrl+C로 종료한 뒤 사용합니다. 같은 상태 파일과 계정 sequence를 공유하므로
서버와 CLI는 동시에 실행할 수 없습니다. CLI 수량은 토큰 표시 단위이며 mock 자산은 소수점 7자리, 지분은 마켓별 정밀도를 따릅니다.

```bash
node scripts/console/cli.mjs status
node scripts/console/cli.mjs snapshot
node scripts/console/cli.mjs action '{"action":"deposit_cash","amount":"100"}'
node scripts/console/cli.mjs action '{"action":"open","deposit_amount":"100","amount":"100","principal":"80"}'
node scripts/console/cli.mjs action '{"action":"repay"}'
node scripts/console/cli.mjs action '{"action":"withdraw_collateral","amount":"100"}'
```

시장 주소를 생략하면 첫 시장을 사용합니다. 특정 시장에는 JSON에 `"market":"C..."`를 넣습니다.
전액 상환된 보유자는 같은 시장에 다시 개시할 수 없으므로 새 시장을 생성합니다.

```bash
node scripts/console/cli.mjs market '{"label":"짧은 만기 Repo","duration":"600","holder":"borrower","lender":"lender"}'
node scripts/console/cli.mjs snapshot <시장주소>
node scripts/console/cli.mjs recheck <거래해시>
```

부도는 실제 만기 또는 보충 기한을 기다려야 합니다. 테스트처럼 시간을 강제로 이동하지 않습니다.
거래가 미확정이면 `recheck`로 확정 여부를 먼저 확인하고 재제출을 피하세요.
화면의 전후 잔액은 여러 RPC 조회로 얻으므로 단일 원장 시점의 원자적 스냅샷은 아닙니다.
조회 실패를 잔액 0으로 표시하지 않습니다. 이 서버를 통해 외부 지갑으로 서명하고 제출한 개설 거래는 목록에 기록함. 콘솔 밖에서 직접 제출한 거래는 수집하지 않음

재담보는 새 시장의 담보로 기존 시장의 LendingVault를 선택하고 기존 대여자를 보유자로 지정합니다.
동결·회수는 mock RCOLL 기초 담보 볼트에만 적용합니다. 여러 시장이 같은 볼트를 공유하면 함께 영향을 받습니다.

## 검증

```bash
npm run console:test
npm run build:web
node scripts/console/ui-check.mjs
# 기본 마켓 1개만 준비된 검증 전용 v3 환경에서 실행함. Testnet mock 자산이 실제로 이동함
node scripts/console/verify-open.mjs
# 별도 시장을 만들고 실제 Testnet 자산을 이동하는 검증
node scripts/console/smoke.mjs
```

`verify-open.mjs`는 대여자 현금 100을 공급한 뒤 로컬 테스트 키로 100 RCOLL을 예치·잠금하고 80 RCASH를 차입함. 개설 해시의 원장 거래 본문, 보유자 서명, Router 호출, 전후 잔액과 할당을 확인해 `$CONSOLE_DIRECTORY/verify-open.json`으로 저장함. 상환은 별도이며 재실행 시 성공한 개설을 반복하지 않음

UI 검사는 설치된 Chrome과 지갑 대역으로 수행함. 실제 확장 프로그램 팝업은 수동 확인 대상임. 실제 거래 검증은 smoke 명령으로 구분합니다.
Testnet 초기화 후 기존 배포는 유효하지 않을 수 있습니다. 기존 키·기록을 보존한 후 새 검증 환경을 준비해야 합니다.
