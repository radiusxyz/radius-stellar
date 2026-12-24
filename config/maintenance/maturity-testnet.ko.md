# v0.0.2 마켓 생성과 만기 경계 검증

**2026-12-24 검증 통과** · [#63](https://github.com/radiusxyz/repo-market-stellar/issues/63) · [검증한 코드 5561a73](https://github.com/radiusxyz/repo-market-stellar/commit/5561a737bcb7fb4c9b675f9424e8fb8a35fac968)

- 만기 정각부터 신규 예치와 최초·추가 차입이 거절됨. 이자는 만기 상환액 P2에서 멈추고 전액 상환 시 담보 할당이 해제됨
- 초 단위 조건은 [WASM 통합 테스트](../../tests/integration/src/market_pricing/maturity_matrix.rs)에서 원장 시각을 지정해 검증함
- 공개 Stellar Testnet에서는 모의 USDC와 WTGXX로 차입하고 만기 10초 뒤 전액 상환함. [배포 주소·WASM 해시·시뮬레이션·거래 기록](maturity-testnet.json)에 수량은 현금·담보 7자리, 지분 13자리의 최소 단위로 기록함

## 마켓 생성과 최초 차입

공개 Testnet의 1단계 마켓에서 한 필드씩 바꿔 RPC 시뮬레이션 16건을 실행함. LLTV는 95%로 설정함. 단위는 bp이며 1bp는 0.01%임

| 생성 시 검사 필드 | 허용 범위 | 통과한 입력 | 거절된 입력 |
| --- | --- | --- | --- |
| `borrow_ltv` | 1~9,200 | 1, 9,199, 9,200 | 0, 9,201, 9,500, 10,001 |
| `min_first_draw_bps` | 1~10,000 | 1, 9,999, 10,000 | 0, 10,001 |
| `apr` | 1~10,000 | 1, 10,000 | 0, 10,001 |

- 최초 차입 최소액은 최소 채무와 지급 직전 현금에 최초 차입 비율을 곱해 올림한 값 중 큰 금액임
- 마켓 C에서 최소 채무는 0.1 USDC이고 10.0000001 USDC의 10%를 올리면 1.0000001 USDC임
- 시뮬레이션에서 1.0000000은 거절되고 1.0000002는 허용됨. 실제 거래로 최소액 1.0000001을 차입하고 1.0000000을 추가 차입함
- WASM에서는 비율 1·1,000·10,000bp별로 하한 직전·일치·직후 9건을 검사함. 100%에서 하한을 한 단위 초과하면 가용 현금 부족으로 거절됨. 거절 시 잔액·채무·담보 할당이 유지됨

## WASM 만기 시각별 결과

원금 800 USDC, 연 12%, ACT/360, 30일, 수수료 0인 포지션으로 각 시점을 독립 실행함

| 검사 | 만기 1초 전 | 정각 | 1초 후 |
| --- | --- | --- | --- |
| 신규 예치와 최초·추가 차입 | 허용 | 거절 | 거절 |
| 상환 전 발생 채무 `debtOf` | 807.9999970 | 808.0000000 | 808.0000000 |
| 전액 상환 | 거절 | 허용 | 허용 |
| 상환 전 잠긴 담보 인출과 가용 현금을 초과하는 전량 환매 | 거절 | 거절 | 거절 |
| 대출에 쓰이지 않은 현금의 일부 인출과 환매 | 허용 | 허용 | 허용 |
| 전액 상환 후 담보 반환과 전량 환매 | 상환 불가 | 성공 | 성공 |

## 공개 Testnet 정산

기존 [#64](https://github.com/radiusxyz/repo-market-stellar/issues/64) 모의 배포에서 A·B의 담보 반환 1건과 환매 2건을 먼저 처리함. 이후 같은 Factory의 버전 1로 마켓 C를 생성함. 아래는 C의 거래 7건이며 만기는 2026-12-24 16:53:24 KST임

| 단계 | 원장 및 거래 | 만기 대비 시간 | 결과 |
| --- | --- | --- | --- |
| 생성 | [6,415,000](https://horizon-testnet.stellar.org/transactions/e916f6c0deac3b8c55d852125d88a48080133310d78453ad8797ced787c1c6a5) | -145초 | RepoMarket과 LendingVault 배포 |
| 예치 | [6,415,001](https://horizon-testnet.stellar.org/transactions/30e26aa1fae80f12460493723ecbf7024aada66addd4d1ad3bb5409b057e84f4) | -140초 | 10.0000001 USDC |
| 최초 차입 | [6,415,002](https://horizon-testnet.stellar.org/transactions/00c1faf89da507b055ab85ca0ab9037d399db825086113fa864a97772814e4b8) | -135초 | 10 WTGXX 잠금, 1.0000001 USDC 지급 |
| 추가 차입 | [6,415,003](https://horizon-testnet.stellar.org/transactions/e02e9595a1e2f256f848765307f70f2350af6438a70c54ac057cde5aa517184f) | -130초 | 1.0000000 USDC 지급 |
| 전액 상환 | [6,415,031](https://horizon-testnet.stellar.org/transactions/b00b23133f7bd790ffd1da03074b27fc72adb926c33f72f33e1a6962f8b5fd45) | +10초 | 2.0000012 USDC 납부 |
| 인출 | [6,415,032](https://horizon-testnet.stellar.org/transactions/3c1f5693bbc11b42257da468a6197236128be10ac8116d57ed9011c34d8fef05) | +15초 | 10 WTGXX 반환 |
| 환매 | [6,415,033](https://horizon-testnet.stellar.org/transactions/3d773be11e081e971dbf96732e0d078511385dd4e637f159fe769f35f80f4a32) | +20초 | 10.0000010 USDC 지급 |

- 두 차입의 잔여 시간 135초와 130초를 각각 원금에 곱해 합산함. 연 12% ACT/360 단리로 계산한 이자를 올리면 0.0000011 USDC이고 이자의 10%를 내림한 수수료는 0.0000001 USDC임
- 지분 전량 환매 후 채무·담보 할당·대여 지분·보류 수수료가 모두 0임. 가상 자산과 가상 지분을 반영해 환매액을 내림하면서 LendingVault에 0.0000001 USDC가 남음
- 나머지 거절 조건 6건은 RPC 시뮬레이션에서 확인함. 만기 전 상환·잠긴 담보 인출·유동성 초과 환매, 만기 이후 예치·추가 차입, 상환 후 중복 납부가 거절됨

### 배포 주소

| 컨트랙트 | Testnet ID |
| --- | --- |
| MarketFactory | `CDZG6NOKYVQHQWEAK42FAGHUTE5LGJ4AW5FWHE77ZVYKV7MNOHAUEQXD` |
| RepoRouter | `CCNSIAAWUGXTVJWHAIW4QVBE52A24HZCYXPFXA4CTFN6PJDV7INQDJY2` |
| RepoMarket C | `CDVDNPSXGYDP43ZUFX23FRM2WPTYVV2DNB4YOTWWWKG66VBAKRPSPK5G` |
| LendingVault C | `CCLEOHPRSZDZYPUXKMOQ5JUYI7JD42WH7WJ4A7SIWLISU4EOM6MQBYQS` |
| CollateralVault | `CBTXKEOIDH5INB2B4SJ5GLEGJBYO4DGHRABACVF3I4VVPZZUUNLVMYX2` |

### 재검증과 제한 사항

- `make protocol-test`로 통합 테스트 182건을 포함해 379건 통과함. 배포된 WASM 13개와 빌드 결과의 SHA-256을 대조함
- 실행 당시 Testnet RPC에서 거래 10건의 해시·서명·호출·이벤트를 확인함. 시뮬레이션 24건은 거래로 제출하지 않음
- `node --test config/maintenance/maturity-testnet.test.mjs`로 저장된 수량, 시각, 전송 내역과 잔액을 오프라인 대조함. 원본 서명은 저장하지 않음
- 외부 발행 자산·실제 NAV·브라우저 지갑 승인 검증은 v0.0.3 범위임. [#16](https://github.com/radiusxyz/repo-market-stellar/issues/16)의 공개 Testnet 보관 데이터 복원 후 정산은 별도 배포에서 검증해야 함
