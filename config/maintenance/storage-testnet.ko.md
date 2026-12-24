# Storage Keeper · Stellar Testnet 검증 기록

2026-12-24에 모의 자산으로 실행함. [공개 주소·거래·전후 장부·실행 기록](testnet-evidence.json)에 최소 단위와 원장 번호를 저장함. 신규 배포와 11월의 보관 거래는 서로 다른 마켓임

## 신규 배포 · 미상환 포지션 연장

- 기존 마켓을 유지하고 변경한 [RepoMarket](https://horizon-testnet.stellar.org/transactions/c49fd4e707173430691557639a5c7620b9e2b6f33fb41a486287a73c8c31fc59)과 [LendingVault](https://horizon-testnet.stellar.org/transactions/688a6459bc7803b680a792ba229752304833a1b56439a872cb33237d03dec7e0)의 Wasm을 업로드함. 별도 Factory로 [마켓과 대여 볼트를 생성](https://horizon-testnet.stellar.org/transactions/85b012b6794d4ab180f91627508a4d14484f0eafaa41d178834042d75e655ee8)하고 인스턴스별 원장 코드를 내려받아 빌드 해시와 일치함을 확인함
- RepoMarket `CD4YXSTDHU36D7QLQ467XTL23VWS2ZJNLXS3YE4A4TEREQQRZ6QYAYLJ`
- LendingVault `CBNK5EOLNYTELE627YIC5F3VRZIABJFNSJLQF6MYZUBQ5GICNXYDROPN`
- CollateralVault `CBFBMZUVUDOPJAUYQQNQOTL37S65A637KLTCFMQUL3C3JLBBIY3CNHSY`
- [원장 6,413,684에서 차입](https://horizon-testnet.stellar.org/transactions/fc7c3f8a379b9044bc18c9568b96423420d04ff3b95d3e277330d759ec49551d)한 뒤 두 계약의 keep_alive를 차입자와 대여자 키에 대해 호출함. 만기는 2026-12-25 15:00:53 KST임. 미상환 상태를 유지하며 Storage Keeper는 상환을 실행하지 않음
- 수동 검증의 연장 기준은 130,000개로 일시 설정함. 신규 영속 항목의 초기 TTL 120,960개보다 높게 지정해 즉시 실행함. 정기 점검은 100,000개 이하에서만 연장함
- Rust Keeper가 6,413,688~6,413,698에서 11건, 6,413,706~6,413,711에서 6건을 연장함. 연장 목표는 500,000개임. 이미 기준을 넘긴 지분 잔액과 총공급량은 재연장하지 않음
- [차입자 포지션](https://horizon-testnet.stellar.org/transactions/91e148277e24adbba9c29e71aebd642cb0bb023ff06e3118feb09be3fb607a50)의 마지막 유효 원장이 6,534,643에서 6,913,690으로 늘어남. [담보 장부](https://horizon-testnet.stellar.org/transactions/94c221c8768eebdd6891a7171e797bf5b4d6bfd4e7e8ec83be6d95c8ff56bc46)는 6,534,636에서 6,913,711로 늘어남

| 대조 항목 | 연장 전 6,413,686 | 연장 후 6,413,711 |
|---|---:|---:|
| 원금 · 모의 USDC | 8.0000000 | 8.0000000 |
| 약정 P2 · 모의 USDC | 8.0011108 | 8.0011108 |
| LV 현금 · 모의 USDC | 2.0000000 | 2.0000000 |
| 대여 지분 · 소수점 13자리 | 10.0000000000000 | 10.0000000000000 |
| 담보 · 모의 WTGXX | 10.0000000 | 10.0000000 |
| 모의 승인 만료 시각 · Unix 초 | 1798092468 | 1798092468 |

12개 영속 키의 값이 일치함. 승인 기록의 마지막 유효 원장은 6,534,638에서 6,913,698로 늘어남. 모의 PermissionAdapter의 승인 만료 시각은 유지됨. 원장 6,413,716에서 true였고 만료 후 원장 6,413,764에서는 TTL이 499,934개 남았어도 false로 판정됨. WisdomTree의 실제 KYC와 무관함

## 구버전 · 11월 9일 거래 복원

1. 당시 원장 5,638,789의 기록에서 차입자 포지션과 담보 할당·보유량을 확인함
2. 12월 24일 원장 6,413,666까지 읽기 전용 시뮬레이션으로 복원 대상 인덱스를 추출함. 시뮬레이션으로 읽은 값은 원장의 보관 데이터를 적용한 예상 결과임
3. 중복 제거한 18개 키에 [RestoreFootprint 한 건](https://horizon-testnet.stellar.org/transactions/1498a9a3734aaadd0fd5979cfb53046e0de812835cb0101ebf813fff100e91a8)을 직접 제출함. Rust 정기 작업의 자동 복원과 구분함
4. 원장 6,413,672에서 재조회함. 18개 키가 모두 활성 상태이고 마지막 유효 원장은 6,534,630임. 동일한 조회에 필요한 복원 항목은 0개로 줄어듦

| 항목 | 복원 전 시뮬레이션 | 복원 후 조회 |
|---|---:|---:|
| P2 및 LV 채권 | 80.0001587 | 80.0001587 |
| LV 현금 및 SAC 잔액 | 20.0000000 | 20.0000000 |
| CV 할당 및 SAC 잔액 | 100.0000000 | 100.0000000 |
| 지분 공급량 · 구버전 7자리 | 100.0000000 | 100.0000000 |
| 전 지분 환매 예상액 | 100.0001586 | 100.0001586 |

기존 디폴트 시각과 보유자별 지분도 일치함. 해당 포지션에서 상환·청산·환매를 제출하지 않음. 수수료가 없는 구버전으로 최신 계약의 보류 수수료를 검증할 수 없음

## ✓ 로컬 WASM · 복원 후 상환·환매 작동 확인 완료

[통합 테스트](../../tests/integration/src/keepers.rs)의 `archived_maturity_and_deferred_fee_match_live_redemption`에서 정상 경로와 두 번의 장기 미사용 경로를 비교함. SDK 원장 번호를 모든 키의 TTL 이후로 이동하고 호스트가 영속 항목을 복원하도록 함

- 만기 채무 9,090, 장부상 현금 11,000, 기부금 7을 포함한 실제 잔액 11,007과 수수료 9를 대조함
- 수령자 동결 상태에서 상환하고 보류 수수료 9가 생긴 뒤 다시 TTL을 경과시킴
- 담보 전액 인출, 수수료 단일 수령, 지분 전액 환매 및 최종 잔액 일치를 확인함
- [#16](https://github.com/radiusxyz/repo-market-stellar/issues/16)의 [최신 Testnet 복원 검증](archive-testnet.ko.md)에서 13자리 지분과 보류 수수료를 실제로 생성함. 보관 후 복원·정산을 기다리는 중임

## 운영 결과

- 전용 계정의 유지보수 거래는 복원 1건과 연장 17건임. 합계 22.5371658 Testnet XLM을 지출함. 배포·거래 참여 계정의 비용은 제외함
- 신규 배포에서 Wasm 13개, 인스턴스 13개, 영속 항목 27개를 식별함. 선택 항목 2개는 별도 제외함
- 로그인 작업 설치 직후, 수동 재실행과 15시 05분 예약 실행이 성공함. 예약 실행에서 미상환 포지션 1건을 포함한 53개 항목이 모두 정상이라 추가 거래가 없었음
- [설정과 장애 대응](README.md) · [Stellar 저장 방식 및 복원](https://developers.stellar.org/docs/build/guides/storage/choosing-the-right-storage)

## 이전 배포 · 읽기 전용 탐색

2026-12-24에 같은 배포를 두 번 조회함. 두 실행 모두 조회 전용이며 서명·거래 제출·TTL 변경은 없었음

| 항목 | 최초 탐색 | 기록을 불러온 뒤 재조회 |
|---|---:|---:|
| 이벤트 조회 구간 · 양 끝 포함 | 6,411,600~6,413,566 | 6,413,567 |
| 처리한 마켓 생성 이벤트 | 6 | 0 |
| 마켓 / LendingVault / CollateralVault | 6 / 6 / 1 | 6 / 6 / 1 |
| 점검한 원장 항목 | 102 | 102 |
| 기준 100,000개를 초과한 항목 | 102 | 102 |
| 최소 잔여 원장 수 | 117,712 | 117,711 |
| 미상환 포지션 | 0 | 0 |
| 미조회 선택 키 / 수명 경과 후 검토 키 | 15 / 0 | 15 / 0 |

두 회차의 대상 목록이 일치함. 각 회차의 102개는 중복 제거한 Wasm 14개, 인스턴스 24개, 영속 키 64개임. 미발행 지분과 보류 수수료 등 조건부 키는 조회되는 경우만 포함함. 이 결과만으로 보관된 모든 키를 찾았다고 판단할 수 없음

- MarketRegistry `CDD4BOZIXEEIDGMDVSA3AXLONZPWPJ22LFT4R4VKL4FDUTYFOGGNLVNK`
- MarketFactory `CAJQRGKOXPQMTJOPLWYOON3P7A2LYPNHYN7T4LH3NUG3KHTUNJWFQ2LP`
- CollateralVaultFactory `CDXWDCIRZO5JWTUHUTGAKI3BTV2IJMO2UE5T54QRDXCJL2YVEESOL5T7`
- [설정과 재실행 방법](README.md) · [마켓 생성 거래](../../tests/integration/src/market_pricing/README.md)
