# WTGXX·USDM1 실제 가격 피드 연결 현황

확인일: 2026-11-09. 거래 제출 없이 공개 Mainnet RPC 시뮬레이션으로 조회했다.

## 자산 식별

- WTGXX의 Stellar 자산 코드는 `WTGX`, SAC는 `CCDI4CNUSRI2UYQ2F44VVUB47WNYQL552SQLL5KT6JQHDTTOS4PAWQ5G`이다. 출처: https://stellar.wisdomtree.com/.well-known/stellar.toml
- USDM1 공식 메타데이터의 발행자는 `GDM5QWWXCMDTQMZAKMYTCI52LA7FWBHAZMU5NJLMIFHDJISJRP2ZWPKC`이다. 출처: https://usdm1.com/.well-known/stellar.toml
- 위 USDM1 코드·발행자·Mainnet passphrase로 도출한 SAC 주소는 `CAC743NYRBMS76L2DCPAXZTOEF6EJPKPVEC5OX2SXY7HOWNXISSLUE2C`이다. 도출된 주소만으로 SAC 배포·전송 가능 여부까지 증명하지는 않는다.
- Horizon에는 같은 USDM1 코드의 발행자가 여러 개 있으므로 코드 문자열만으로 자산을 선택하지 않는다.

## 실제 조회 결과

| 조회한 피드 | WTGXX | USDM1 |
| --- | --- | --- |
| RedStone Mainnet SEP-40 | assets 목록에 없음, lastprice 없음 | assets 목록에 없음, lastprice 없음 |
| Reflector Mainnet Stellar DEX | assets 목록에 없음, lastprice 없음 | assets 목록에 없음, lastprice 없음 |

증빙: [RedStone](repo-feed-health.mainnet.json), [Reflector](repo-feed-health.reflector.mainnet.json).
이 결과는 위 두 컨트랙트에 한정되며 모든 공급자·유료·맞춤 피드가 미지원이라는 뜻은 아니다.

## 구현한 검증 기능

`scripts/check_repo_feeds.mjs`는 RPC 네트워크, SEP-40 base·decimals·assets, 정확한 SAC별 lastprice를 읽는다. 가격 누락·0 이하·미래 시각·오래된 가격·정책 누락을 구분한다. 자동 가격 대체·프로필 승인·거래 서명·배포는 하지 않는다.

```bash
node scripts/check_repo_feeds.mjs --network mainnet --max-age 86400
node scripts/check_repo_feeds.mjs --network mainnet --provider reflector --dataset stellar_dex --max-age 86400 --out docs/repo-feed-health.reflector.mainnet.json
node --test scripts/check_repo_feeds.test.mjs
```

종료 코드: 0은 두 가격 모두 목록에 있고 지정 신선도 조건 충족, 2는 누락·미지원·오래된 가격 등, 1은 조회·설정 오류다. 0도 운영 준비 완료를 뜻하지 않는다. 86400초는 이번 점검의 예시이며 운영 허용 지연으로 확정한 값이 아니다. 자동 키퍼·스케줄러는 별도다.

## 연결 완료에 필요한 외부 조건

현재 두 자산의 검증된 피드가 없어 `support_confirmed=false`, `deployment_ready=false`를 유지한다. 실제 피드 연결·운영 검증은 완료되지 않았다.

1. 공급자가 지원하는 정확한 WTGXX·USDM1 피드 주소·키와 가격 산정 기준을 확보한다. 필요하면 맞춤 피드 개설이 필요하다.
2. 기준 통화·정밀도·갱신 주기·허용 지연을 검토하고 지속 조회한다.
3. 확인된 정보로 `feed_key`, `support_evidence_url`, `max_age_seconds`, Factory 주소 등을 설정한 뒤 `scripts/oracle_profiles.py prepare`로 생성자 설정을 만든다.
4. 새 Oracle 모드 PriceAdapter와 시장을 배포해 실가격 기반 개시·보충·청산을 검증한다. 기존 불변 시장의 어댑터를 교체하지 않는다.

USDC 가격을 USDM1 피드로 대체하거나 $1 고정 가격을 실시간 오라클로 표시하지 않는다. 발행자의 NAV·액면가 기반 별도 평가 정책을 사용할지는 별도의 설계 결정이다.

## 사용자 구성 범용 배치란?

사용자가 작업 목록과 실행 순서를 지정하고 Router가 실행 및 최종 검사를 수행하는 기능이다.

후속 구현으로 `RepoRouter.batch(holder, actions)`를 추가했다. 등록된 Radius 시장을 대상으로
`Deposit → Lock → Open`, `Repay → Withdraw` 등의 조합을 1~16개 작업으로 실행할 수 있다.
전체 사용자 승인과 작업별 권한을 확인하고 공유 Vault의 다른 시장까지 검사 대상으로 수집한다.
신규 개시는 최종 LTV를 강제하고, 기존 포지션의 부분 보충은 치유 기간을 갱신한다.
실패하면 전체 거래가 롤백된다. 외부 임의 계약·함수 호출은 지원하지 않는다.

[작업별 인자와 검사 정책](../repo_router/README.md#사용자-구성-배치)을 참고한다.
로컬 WASM 통합 검증까지 완료했으며 Testnet/Mainnet 배포는 아직 수행하지 않았다.

## WisdomTree Connect Stellar 환경별 주소 — 2026-11-09 추가

공식 주소 페이지의 공개 데이터에서 Sandbox 15개, Production 17개의 Stellar 자산 항목을 가져왔다.
전체 목록과 출처 파일 해시는 [환경별 주소 목록](../config/assets/wisdomtree-connect.stellar.json)에 저장했다.
WTGXX는 환경별 Horizon 자산 조회까지 대조했으며, 다른 항목은 공식 페이지에 표시된 발행자 목록만 저장했다.

| 항목 | Sandbox | Production |
| --- | --- | --- |
| 네트워크 | Stellar Testnet | Stellar Mainnet, 주소 참조용 |
| 상품 표시 | WTGXX | WTGXX |
| 실제 Stellar 자산 코드 | **WTGXX** | **WTGX** |
| 발행자 | GDWX57UMNG57P3NUBZBJQ5YCU32FJ63XTK3PGLNH5U4PKXRMJRVCBBNB | GDMBNMFJ3TRFLASJ6UGETFME3PJPNKPU24C7KFDBEBPQFG2CI6UC3JG6 |
| 도출한 SAC | CBDVLAUT54ZOBWTTPTIIJUYUSVCBYCTTPUAYUV77TI3DPNQA64LSKSQT | CCDI4CNUSRI2UYQ2F44VVUB47WNYQL552SQLL5KT6JQHDTTOS4PAWQ5G |

- [공식 Sandbox](https://docs.wisdomtreeconnect.com/smart-contracts/addresses?chain=stellar&env=sandbox)
- [공식 Production](https://docs.wisdomtreeconnect.com/smart-contracts/addresses?chain=stellar&env=production)
- [Sandbox 발행자](https://stellar.expert/explorer/testnet/account/GDWX57UMNG57P3NUBZBJQ5YCU32FJ63XTK3PGLNH5U4PKXRMJRVCBBNB)
- [Production 발행자](https://stellar.expert/explorer/public/account/GDMBNMFJ3TRFLASJ6UGETFME3PJPNKPU24C7KFDBEBPQFG2CI6UC3JG6)

공식 페이지의 G로 시작하는 주소는 SAC 컨트랙트가 아니라 발행자 계정이다.
SAC 주소는 정확한 자산 코드·발행자·네트워크 passphrase로 계산했다.
주소 도출은 해당 SAC가 현재 배포되어 있다는 증거가 아니다.
두 환경 모두 조회된 발행자 플래그는 auth_required, auth_revocable, auth_clawback_enabled가 true다.

### Testnet 실행 구성

[별도 구성 명세](../config/assets/repo-wisdomtree-sandbox.json)에
Sandbox WTGXX + RCASH(USDM1 대역), 토큰 단위 평가 비율 1:1을 기록했다.
이 파일은 실행기가 자동으로 읽어 배포하는 설정이 아니라 연결 준비용 명세다.
기존 실행 환경과 자산 주소를 자동 교체하지 않았다.

WisdomTree 공식 Stellar 목록에는 두 환경 모두 USDM1 항목이 없었다.
이는 USDM1이 존재하지 않는다는 뜻이 아니며 다른 발행자의 상품인 USDM1의 Testnet 배포 여부를 확정하지 않는다.

남은 연결 조건:
1. Sandbox 토큰 지급 방법과 보유자·예측 CollateralVault 주소의 발행자 승인을 확보한다.
2. Testnet SAC 배포 상태를 확인한다.
3. 사용할 별도 Testnet 환경의 RCASH 코드·발행자·SAC 주소를 확정한다.
4. 정확한 두 자산을 지정한 Fixed PriceAdapter·Factory·Market을 배포하고 예치·개시·상환을 실행한다.

1:1은 가격 평가 가정이다. 차입 LTV와 이자 포함 상환액 P2 한도는 별도로 적용한다.
실제 가격 피드가 없어도 이 Fixed 구성의 검증은 가능하다.
현재까지는 주소 수집과 설정 명세 작성이며 Sandbox 토큰 지급·승인·거래 실행 완료는 아니다.
