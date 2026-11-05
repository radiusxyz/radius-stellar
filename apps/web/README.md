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
npm run console:bootstrap
npm run console
```

브라우저에서 `http://127.0.0.1:4321`을 엽니다. 기본 시장은 예치 전 상태입니다.
현금 예치 100 → 담보 예치 100 → 개시(담보 100, 원금 90) → 전액 상환 → 담보 인출을 순서대로 실행합니다.
별도 DepositVault는 없으며, 현금은 LendingVault에, 담보는 CollateralVault에 예치합니다.

`console:bootstrap`은 Friendbot 자금 공급, 발행자 플래그, trustline·보유 승인,
mock 자산 지급, 9종 WASM 업로드, 공용 6개 배포, 시장·현금 볼트·담보 볼트 생성을 수행합니다.
가격은 명시적 Fixed 1:1입니다. 실자산 오라클 가격이 아닙니다.
검증 계정 키는 gitignore 대상 `out/console/keys.json`에 권한 0600으로 저장합니다.
공개 주소와 거래 기록은 `out/console/state.json`에 있습니다. 키 파일을 공유하지 마세요.
이 서버는 localhost 전용이며 임의 컨트랙트 호출 API를 제공하지 않습니다.

## CLI 실행

웹 서버를 Ctrl+C로 종료한 뒤 사용합니다. 같은 상태 파일과 계정 sequence를 공유하므로
서버와 CLI는 동시에 실행할 수 없습니다. CLI 수량은 토큰 표시 단위(최대 소수점 7자리)입니다.

```bash
node scripts/console/cli.mjs status
node scripts/console/cli.mjs snapshot
node scripts/console/cli.mjs action '{"action":"deposit_cash","amount":"100"}'
node scripts/console/cli.mjs action '{"action":"deposit_collateral","amount":"100"}'
node scripts/console/cli.mjs action '{"action":"open","amount":"100","principal":"90"}'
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
조회 실패를 잔액 0으로 표시하지 않습니다. 외부 지갑의 거래는 이 서버의 거래 목록에 포함하지 않습니다.

재담보는 새 시장의 담보로 기존 시장의 LendingVault를 선택하고 기존 대여자를 보유자로 지정합니다.
동결·회수는 mock RCOLL 기초 담보 볼트에만 적용합니다. 여러 시장이 같은 볼트를 공유하면 함께 영향을 받습니다.

## 검증

```bash
npm run console:test
npm run build:web
node scripts/console/ui-check.mjs
# 별도 시장을 만들고 실제 Testnet 자산을 이동하는 검증
node scripts/console/smoke.mjs
```

UI 검사는 설치된 Chrome과 fixture로 수행합니다. 실제 거래 검증은 smoke 명령으로 구분합니다.
Testnet 초기화 후 기존 배포는 유효하지 않을 수 있습니다. 기존 키·기록을 보존한 후 새 검증 환경을 준비해야 합니다.
