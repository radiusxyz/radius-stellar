## Testnet 실행 안내 — 웹 콘솔과 실제 거래 CLI

### 실제 Testnet 검증 결과 — 2026-11-05

별도 검증 시장에서 현금 100 RCASH 예치 → 담보 100 RCOLL 예치 → 원금 90 Repo 개시 → 담보 볼트 동결 → 전액 상환 → 동결 중 인출 차단 → 승인 복구 → 담보 100 인출을 확인했습니다.

- 최종 DebtVault 현금: 100.0011441 RCASH
- 최종 CollateralVault 담보: 0 RCOLL
- 잔여 상환액: 0
- 동결 중 인출은 SAC의 `balance is deauthorized` 오류로 시뮬레이션에서 거부되어 원장에 제출하지 않았습니다.
- 개시 거래: [Testnet 거래 확인](https://stellar.expert/explorer/testnet/tx/fc8cfd0d493837bf83e5d78ebaab904da952c1e7908eca314328c1a7b55e3c6d)
- 상환 거래: [Testnet 거래 확인](https://stellar.expert/explorer/testnet/tx/6425849be8ab3eb808643a89c67a7fec9e925b5abb77b188b62819684bf3bde4)
- 승인 복구 후 담보 반환: [Testnet 거래 확인](https://stellar.expert/explorer/testnet/tx/01452fca7a4a51fddca71bf9166644f7b2061b61ce3e7fdbaf94a7bef0379f76)

증빙은 `out/console/testnet-smoke.json`, 전체 실행 전후 잔액과 거래 기록은 `out/console/state.json`에 보관합니다. 기본 시장은 미개시 상태로 남겨두었습니다.

이번 상환은 만기 전 약정 P2 전액 상환입니다. 정상 만기 대기, 부도·청산, 재담보·Step-in, 다중 시장 동시 배정, clawback은 이번 실거래 검증에 포함하지 않았습니다. 해당 CLI는 위 흐름별 안내에서 실행할 수 있습니다.

이 절은 실제 Stellar Testnet에서 mock RCASH·RCOLL 자산을 사용하는 실행 안내입니다.
아래쪽의 cargo test 명령은 SDK 로컬 회귀 검증용으로 유지합니다.
네트워크 거래는 테스트 원장의 시간을 변경할 수 없으며 실제 만기·보충 기간을 기다려야 합니다.

### 준비와 배포

Node 22.23.4 이상, 저장소의 Rust 툴체인과 Stellar CLI를 사용합니다. 저장소 루트에서 실행합니다.

```bash
npm ci
npm --prefix apps/web ci
make protocol-build
npm run console:bootstrap
```

bootstrap은 검증용 발행자·차입자·대여자·청산인 계정, Friendbot 자금, 승인·동결·회수 플래그,
trustline, mock 자산 지급, 9종 WASM 업로드와 공용 컨트랙트·시장·볼트 배포를 수행합니다.
완료한 단계는 기록하고 재실행 시 재사용합니다. 기존 주소와 거래 기록은 `out/console/state.json`입니다.
키는 `out/console/keys.json`에 저장하며 브라우저 응답이나 Git에는 포함하지 않습니다.

가격은 테스트용 Fixed 1:1입니다. 실제 WisdomTree 자산이나 실시간 NAV를 사용하지 않습니다.

### 프런트엔드 실행

```bash
npm run console
```

브라우저에서 `http://127.0.0.1:4321`을 엽니다. 서버는 이 컴퓨터의 localhost에서만 접근합니다.

- DebtVault: 실제 현금, 미상환 청구권, 총자산 장부값, 대여자 지분.
- CollateralVault: 실제 담보 잔고, 장부 총액, 자유 담보, 시장별 배정분, SAC 승인 상태.
- 참여자: 차입자 현금·담보/지분, 대여자 현금, 상환액.
- 거래: 시뮬레이션·제출·확정 상태, 해시, 원장 번호, 실행 전후 잔액과 차이.

별도 DepositVault 컨트랙트는 없습니다. 현금 예치는 DebtVault, 담보 예치는 CollateralVault에 실행합니다.
모든 버튼은 검증 서버의 역할별 Testnet 키로 서명합니다. 일반 사용자용 지갑 서비스는 아닙니다.

### CLI 공통 규칙

CLI 실행 전 웹 서버를 Ctrl+C로 종료하세요. 서버와 CLI는 같은 상태·계정 sequence를 사용하므로 동시 실행을 차단합니다.
명령의 수량은 토큰 표시 단위이며 최대 소수점 7자리입니다. Rust 함수에 전달되는 최소 단위 정수로 내부 변환합니다.
시장 주소를 생략하면 첫 시장을 사용합니다. 특정 시장에는 action JSON의 `market`에 주소를 넣습니다.

```bash
node scripts/console/cli.mjs status
node scripts/console/cli.mjs snapshot
```

### 4.1 Repo 개시

첫 시장의 미개시 상태에서 실행합니다. 이미 정산한 보유자의 포지션은 같은 시장에서 다시 개시할 수 없으므로 새 시장을 사용하세요.

```bash
node scripts/console/cli.mjs action '{"action":"deposit_cash","amount":"100"}'
node scripts/console/cli.mjs action '{"action":"deposit_collateral","amount":"100"}'
node scripts/console/cli.mjs action '{"action":"open","amount":"100","principal":"90"}'
node scripts/console/cli.mjs snapshot
```

개시 후 LV 현금 10, CV 실제 담보 100, 자유 담보 0, 현재 시장 배정 100을 확인합니다.
P2는 실제 개시 시각부터 시장 만기까지 연 12% ACT/360으로 계산하므로 무조건 90.9는 아닙니다.

### 4.2 정상 만기 상환·조기 상환

정상 만기 상환을 확인하려면 시장의 maturity 시각까지 기다린 뒤 아래 명령을 실행합니다.
만기 전에 같은 repay를 호출하면 약정 P2 조기 상환입니다. 부도 선언 전 정상 포지션 기준입니다.

```bash
node scripts/console/cli.mjs action '{"action":"repay"}'
node scripts/console/cli.mjs action '{"action":"withdraw_collateral","amount":"100"}'
node scripts/console/cli.mjs snapshot
```

잔여 채무 0, 배정 해제, 담보 반환을 확인합니다. 현금 인출은 대여자 지분과 유휴 현금 한도 내에서 실행합니다.

```bash
node scripts/console/cli.mjs action '{"action":"withdraw_cash","amount":"100"}'
```

발생 이자로 조기 상환하려면 별도의 미상환·만기 전 포지션에서 아래 명령을 사용합니다.
이 동작은 검증용 차입자와 대여자 키 두 개의 승인을 포함합니다.

```bash
node scripts/console/cli.mjs action '{"action":"repay_accrued"}'
```

### 4.3 부도와 청산

빠른 만기 검증은 새 시장을 만들고 출력된 시장 주소를 사용합니다.

```bash
node scripts/console/cli.mjs market '{"label":"만기 검증","duration":"600","holder":"borrower","lender":"lender"}'
```

이후 환경변수에 **출력된 실제 주소**를 넣습니다. 아래 `C...`는 그대로 실행할 주소가 아닙니다.

```bash
MARKET='C...'
node scripts/console/cli.mjs action "{\"market\":\"$MARKET\",\"action\":\"deposit_cash\",\"amount\":\"100\"}"
node scripts/console/cli.mjs action "{\"market\":\"$MARKET\",\"action\":\"deposit_collateral\",\"amount\":\"100\"}"
node scripts/console/cli.mjs action "{\"market\":\"$MARKET\",\"action\":\"open\",\"amount\":\"100\",\"principal\":\"90\"}"
```

실제 만기가 지나면 부도를 선언합니다. 청산 수량은 지급할 RCASH 금액입니다. 아래 10은 부분 청산 예시입니다.

```bash
node scripts/console/cli.mjs action "{\"market\":\"$MARKET\",\"action\":\"default\",\"actor\":\"lender\"}"
node scripts/console/cli.mjs action "{\"market\":\"$MARKET\",\"action\":\"liquidate\",\"actor\":\"lender\",\"amount\":\"10\"}"
node scripts/console/cli.mjs snapshot "$MARKET"
```

청산한 현금, 수령 담보, 잔여 채무를 비교합니다. actor=liquidator는 일반 청산인으로서 우선 기간·할인 조건을 따릅니다.

### 4.4 재담보와 Step-in

하위 시장이 개시되어 대여자가 LV 지분을 보유한 상태에서, 그 지분을 새 시장의 담보로 선택합니다.

```bash
LOWER_MARKET='C...'
node scripts/console/cli.mjs market "{\"label\":\"재담보 시장\",\"duration\":\"600\",\"holder\":\"lender\",\"lender\":\"liquidator\",\"lowerMarket\":\"$LOWER_MARKET\"}"
```

출력된 새 주소를 MARKET에 넣고 4.3과 같은 예치·개시 명령을 실행합니다.
여기서 deposit_collateral의 수량은 원담보가 아닌 **LV 지분 수량**입니다.
새 시장이 부도 조건에 이르면 actor=liquidator로 default·liquidate를 실행합니다.
이 참여자는 상위 시장의 고정 대여자이므로 청구권자 정책을 적용받습니다.
취득하는 담보가 하위 LV 지분이므로 Step-in이 발생하며 원담보는 최초 CV에 남습니다.
화면에서 하위 시장을 선택해 원담보 잔고가 유지되는지 확인합니다.

### 4.5 하나의 볼트에서 여러 Repo 운영

같은 holder와 기초 담보로 다른 시장을 생성합니다.

```bash
node scripts/console/cli.mjs market '{"label":"두 번째 Repo","duration":"7200","holder":"borrower","lender":"liquidator"}'
```

새 시장의 LV에 현금을 공급하고 같은 CV의 자유 담보를 배정합니다.
동일 보유자·자산 조합의 collateralVault 주소가 같은지 확인합니다.
한 시장의 상환·청산 후 다른 시장의 allocations 항목이 유지되는지 비교합니다.

### 4.6 발행자의 동결과 회수

기초 RCOLL 시장에서 동결·복구를 실행합니다. 동결 중 담보 전송은 실패하지만 현금 조건이 충족되면 상환·배정 해제가 가능합니다.

```bash
node scripts/console/cli.mjs action '{"action":"freeze"}'
node scripts/console/cli.mjs action '{"action":"repay"}'
node scripts/console/cli.mjs action '{"action":"withdraw_collateral","amount":"100"}'
# 위 출금은 동결 상태에서는 실패해야 합니다.
node scripts/console/cli.mjs action '{"action":"restore"}'
node scripts/console/cli.mjs action '{"action":"withdraw_collateral","amount":"100"}'
```

회수 검증은 별도의 담보·미상환 포지션이 있는 시장에서 실행합니다.

```bash
node scripts/console/cli.mjs action '{"action":"clawback","amount":"10"}'
node scripts/console/cli.mjs snapshot
node scripts/console/cli.mjs action '{"action":"margin"}'
node scripts/console/cli.mjs action '{"action":"deposit_collateral","amount":"10"}'
node scripts/console/cli.mjs action '{"action":"top_up","amount":"10"}'
node scripts/console/cli.mjs snapshot
```

회수 직후 실제 잔고와 장부 차이, margin 이후 배정 감소와 cure_until, 보충 후 해제를 확인합니다.
공유 볼트에 자유 담보가 충분하면 회수 손실을 먼저 흡수하므로 보충 상태가 시작되지 않을 수도 있습니다.

### 거래 결과 확인과 실행 범위

```bash
node scripts/console/cli.mjs recheck <거래해시>
node scripts/console/cli.mjs status
```

확정 대기나 통신 실패를 실행 실패로 단정하지 않습니다. 미확정 거래가 있으면 재조회 후 다음 동작을 진행합니다.
웹 기록은 이 실행기가 제출한 거래만 추적합니다. 잔액은 여러 RPC 조회이며 같은 원장 시점의 원자적 스냅샷은 아닙니다.

UI·로컬 검사와 실제 거래 smoke 검증은 구분합니다.

```bash
npm run console:test
npm run build:web
node scripts/console/ui-check.mjs
# 별도 시장을 생성하고 실제 Testnet 자산을 이동합니다.
node scripts/console/smoke.mjs
```

---

### 시장별 연간 일수 기준

새 ABI의 MarketParams.year_basis_days로 360·365 등 합의된 양의 정수 기준을 지정합니다. 콘솔은 입력 생략 시 360을 사용합니다. 예: `node scripts/console/cli.mjs market '{"label":"ACT/365","duration":"600","yearBasisDays":365}'`. 웹 시장 생성 창에서도 변경할 수 있습니다.

이자는 `원금 × rate_bps × 경과 초 / (10000 × year_basis_days × 86400)`로 계산하고 최소 단위로 올림합니다. 실제 초를 사용하는 ACT/N이며 30/360이나 달력별 ACT/ACT를 구현한 것은 아닙니다. 개시 시 만기 상환액, 발생 이자 조기 상환, 만기 전 부도 정산 모두 같은 기준을 사용합니다. 생성 후 변경할 수 없습니다.

MarketParams 및 MarketConfig ABI가 변경되므로 기존 배포를 그대로 사용할 수 없습니다. 새 WASM으로 연결 컨트랙트를 재배포한 별도 실행 환경이 필요합니다. 기존 out/console/state.json과 키·거래 기록은 보존하세요. 기존 Testnet 결과는 변경 전 버전의 검증 이력입니다.

### 문서와 같은 순서로 실행하기

콘솔 왼쪽에서 시장 생성 → 현금 공급 → 담보 Vault 준비 → 담보 사전 예치 → Repo 개시 → 상환·담보 반환을 선택합니다. 부도·청산, 재담보·승계, 공유 Vault, 동결·복구, 회수·치유, 대여자 지분 환매도 별도 흐름으로 표시합니다.
각 흐름의 버튼은 실행할 동작을 선택하거나 시장 생성 입력창을 엽니다. 동작 선택만으로 거래를 제출하지 않으며 실제 제출은 실행 폼에서 합니다.
시장 생성 후 mock 발행자 승인·담보 Vault 준비는 실행기가 별도 거래로 이어서 수행합니다. 자유 담보(Unencumbered), 시장별 할당(Allocation), 장부 총액(Recorded Total)을 구분해서 확인하세요.
대리 예치·사용자 구성 batch는 현재 콘솔에서 직접 실행하지 않습니다. 공식 Sandbox 연결은 API 접근·토큰 확보·발행자 승인 대기이며 현재 실행 자산은 RCASH·RCOLL입니다. Stellar Lab 링크는 Testnet 선택 후 거래 해시 또는 XDR 분석에 사용합니다.
