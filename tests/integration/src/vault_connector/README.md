# Vault Connector 검증

[담보 300 예치 테스트](approved_deposit.rs#L9)에서 보유자와 전용 볼트의 승인을 각각 조회하고 두 마켓을 열어 A만 상환함
로컬 Soroban SDK 원장과 테스트 SAC를 사용하며 실제 WisdomTree 승인이나 공개 Testnet 거래는 검증하지 않음
수량은 모두 테스트 자산의 최소 단위임

## #76 기초 담보 볼트의 지급 전 승인과 최종 재검사

[차입 테스트](draw_authorization.rs)와 [만기 종료 테스트](../repo_router/exits.rs)에서 다음을 확인함

| 조건 | 기대 결과 |
|---|---|
| 사전 예치한 10,000을 잠그고 최초 9,000 차입 | 볼트 또는 보유자 한쪽만 미승인이어도 차입을 거절하고 최초 차입자 지정을 남기지 않음 |
| 기존 포지션에 예치와 잠금 없이 원금 50 추가 | 단독 호출과 배치에서 모두 거절함. 승인 복원 후 같은 요청으로 50만 지급함 |
| 지급 전 조회 오류 또는 지급 후 최종 조회 거절 및 오류 | 현금, 할당, 지분, 채무, 포지션과 차입자 지정이 호출 전과 일치함 |
| 볼트 동결 상태에서 만기 상환 | 현금 상환과 잠금 해제는 가능함. 담보는 승인 복원 후 인출함 |

승인 철회와 복원은 테스트 SAC로 실행함. 조회 오류와 지급 후 거절은 Registry 대역이 차입자의 현금 잔액 변화를 기준으로 재현함

```sh
make protocol-build
cargo test --locked --offline -p radius-integration-tests --lib vault_connector::draw_authorization
cargo test --locked --offline -p radius-integration-tests --lib repo_router::exits
```

## #75 계약 연결과 배포 실패

[wiring.rs](wiring.rs)에서 로컬 WASM과 테스트용 SAC로 다음 다섯 가지를 검증함

| 시나리오 | 완료 기준 |
|---|---|
| 같은 원장의 두 배포 구성 | 계약을 순차 조회하고 사전 승인된 각 예측 주소에 볼트를 배포함. 양방향 조회가 서로 일치함 |
| 서로 다른 주소 연결 또는 Factory 승인 철회 | 일곱 가지 잘못된 설정에서 배포를 거절함. 예측 주소에 계약이 없고 두 조회 결과가 모두 비어 있음 |
| 지원하지 않는 자산 | 생성자가 실패해 볼트와 두 등록 기록이 남지 않음 |
| 양방향 등록 직후 상위 호출 실패 | 두 기록과 볼트가 함께 취소됨. 이전 거래의 SAC 사전 승인은 유지되고 같은 주소로 다시 배포할 수 있음 |
| 차입자 승인 철회 또는 개설 중지 | 소유자 SAC 철회, 내부 승인 철회, 신규 개설 중지를 개별 적용함. 기초 담보와 지분의 빈 볼트 생성은 성공하고 차입은 거절됨 |

```sh
make protocol-build
cargo test --locked --offline -p radius-integration-tests --lib vault_connector::wiring
```

설정 오류는 테스트 환경에서만 `register_at`으로 구성함. WisdomTree의 실제 KYC/KYB 연동은 [#106](https://github.com/radiusxyz/repo-market-stellar/issues/106)에서 별도로 추적함

## 담보 300 예치부터 A 상환까지 직접 확인하기

저장소 루트에서 실행함. 최신 계약의 WASM을 이미 빌드했다면 첫 명령을 생략할 수 있음

```sh
make protocol-build
cargo test -p radius-integration-tests --locked --offline -- \
  --exact test::vault_connector::approved_deposit::approved_vault_deposits_300_and_releases_only_market_a --nocapture
```

1. [보유자 승인](../test.rs#L277)에서 담보 SAC의 보유 권한을 부여함. 로컬 KYC 기록과 별개로 처리함
2. [볼트 사전 승인](../test.rs#L302)에서 보유자와 자산으로 주소를 계산하고 발행자가 해당 주소를 승인한 뒤 볼트를 배포함
3. [승인과 소유권 조회](approved_deposit.rs#L9)에서 두 주소의 승인 여부, 소유자, 기초 자산, 예측 주소, 중복 배포 거절을 검사함
4. 300을 한 번만 예치하고 A에 100, B에 150을 잠금. 만기에는 A의 채무만 상환함

| 실행 시점 | 볼트 SAC 잔액 | 자유 담보 | A 할당 | B 할당 |
| --- | ---: | ---: | ---: | ---: |
| 예치 직후 | 300 | 300 | 0 | 0 |
| A 개설 직후 | 300 | 200 | 100 | 0 |
| B 개설 직후 | 300 | 50 | 100 | 150 |
| A만 상환한 직후 | 300 | 150 | 0 | 150 |

`--nocapture`를 사용하면 위 네 단계가 순서대로 출력됨
A 상환으로 풀린 100은 볼트에 남고 보유자가 별도로 인출할 수 있는 자유 담보가 됨

## 체크리스트별 코드 위치

- `make test-vault-connector`는 이 디렉터리의 통합 테스트를 실행함
- `make test-vault-checklist`는 위 통합 테스트와 CollateralVault·CollateralVaultFactory의 단위 테스트까지 실행함
- 기존 단위 테스트는 [Fixture::new](../../../../contracts/collateral_vault/src/test.rs#L109)에서 두 주소를 승인하고 [Fixture::fund](../../../../contracts/collateral_vault/src/test.rs#L171)에서 300을 예치함. M1과 M5가 각각 A와 B에 해당함

| 번호 | 검증 항목 | 직접 확인할 테스트 | 결과와 범위 |
| --- | --- | --- | --- |
| 01 | 보유자별 승인과 할당 분리 | 통합 [300 예치와 A 상환](approved_deposit.rs#L9) · 단위 [A만 잠금 해제](../../../../contracts/collateral_vault/src/test.rs#L209) | 상환 후 자유 담보 150과 B 할당 150을 확인함 |
| 02 | 서로 다른 대여자와 동시 거래 | 통합 [A만 상환하고 B 상태 대조](shared_vault.rs#L275) | 별도 사례에서 A에 10,000, B에 15,000을 잠금. A 상환 전후 B의 채무·할당·현금·대여자 지분이 일치함 |
| 03 | 사전 승인과 조합별 유일성 | 단위 [예측 주소 승인과 중복 배포 거절](../../../../contracts/collateral_vault_factory/src/test.rs#L73) · [다른 보유자 또는 자산](../../../../contracts/collateral_vault_factory/src/test.rs#L157) | 동일 조합으로 다시 배포할 수 없고 보유자나 자산이 다르면 주소가 달라짐 |
| 04 | 클로백 후 장부 갱신 | 단위 [회수와 재동기화](../../../../contracts/collateral_vault/src/test.rs#L270) | 첫 sync_balance에서 손실을 반영하고 재호출 시 중복 차감하지 않음 |
| 05 | 자유 담보 우선 손실 배분 | 단위 [회수량별 비교](../../../../contracts/collateral_vault/src/test.rs#L270) · 통합 [두 대여자의 연속 회수와 상환](clawback.rs#L7) | 자유 담보를 먼저 차감한 뒤 초과분만 할당 비율로 반영함 |
| 06 | 활성 할당 최대 10개 | 통합 [10개 평가와 11번째 개설 거절](limits.rs#L7) · 단위 [한도 및 재사용](../../../../contracts/collateral_vault/src/test.rs#L355) | 11번째 할당 거절 후 기존 할당 하나를 해제하면 새 마켓이 그 자리를 사용함 |
| 07 | 자기 할당 한도 내 압류 | 통합 [호출자와 압류 한도](limits.rs#L51) · 단위 [타 마켓·초과 거절 및 91 압류](../../../../contracts/collateral_vault/src/test.rs#L227) · [정확히 100 압류](../../../../contracts/collateral_vault/src/test.rs#L249) | A 전액 압류 시 수령자 잔액이 100 증가하고 B와 자유 담보는 유지됨. SDK로 마켓 호출자를 지정해 볼트의 seize만 검증함 |
| 08 | 발행사 승인 철회와 복원 | 통합 [입금](approved_deposit.rs#L62) · 통합 [동결 중 상환과 복원 후 인출](limits.rs#L80) | 보유자 승인을 유지하고 볼트만 동결함. 입출금 실패 시 잔액이 보존되고 승인 복원 후 같은 금액을 전송할 수 있음 |

## 04·05 클로백 후 손실 배분 검증

각 단위 테스트는 자유 담보 50, A 100, B 150에서 독립적으로 시작함
동기화 전 조회와 동기화 후의 결과가 일치하며 두 번째 동기화는 `(0, 0)`을 반환함

| 회수량 | 동기화 후 장부 | 자유 담보 | A 할당 | B 할당 |
| ---: | ---: | ---: | ---: | ---: |
| 40 | 260 | 10 | 100 | 150 |
| 50 | 250 | 0 | 100 | 150 |
| 51 | 249 | 0 | 99 | 149 |
| 80 | 220 | 0 | 88 | 132 |
| 300 | 0 | 0 | 0 | 0 |

- 51 회수 시 각 할당의 환산액을 내림해 표시 합계는 248임. 나머지 1은 볼트 잔액에 남음
- 80 회수 시 자유 담보 50이 소진되고 초과 손실 30을 A 12, B 18로 나눔
- 전액 회수 후에도 잠긴 지분과 마켓 목록을 유지해 건전성 검사에서 빠지지 않도록 함
- [WASM 통합 테스트](clawback.rs#L7)는 같은 볼트에서 40 → 10 → 30을 순서대로 회수함. 누적 회수량 80에서 두 마켓은 차입 한도 92%를 초과하지만 만기 채무는 81과 122로 유지됨. A만 상환하면 자유 담보는 88, B 할당은 132가 됨
- [기부 후 환율과 이벤트](../../../../contracts/collateral_vault/src/test.rs#L863) 및 [인출 시 자동 정산](../../../../contracts/collateral_vault/src/test.rs#L901)도 별도로 검증함

## 마켓별 LLTV 판정

[통합 테스트](clawback.rs#L57)에서 담보와 현금을 1 대 1로 환산함. 회수량 80에서 자유 담보 50을 먼저 소진함

| 마켓 | 회수 전 할당 | 할당 손실 | 남은 담보 | P2 | 표시 LTV | LLTV | 결과 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| A | 100 | 12 | 88 | 81 | 92.05% | 95.00% | 임계값 이내 |
| B | 150 | 18 | 132 | 122 | 92.43% | 92.30% | 청산 대상 |

- 차입 한도 92%는 두 마켓 모두 초과함. LLTV를 초과하는 마켓은 B뿐이며 청산 실행이나 채무 감액은 발생하지 않음
- [자유 담보만 차감·LLTV 동률·전액 회수·만기 상환](clawback.rs#L102)과 [가격 장애 후 재평가](clawback.rs#L131)를 별도 검증함
- 직접 실행하려면 WASM 빌드 후 `cargo test -p radius-integration-tests --locked --offline test::vault_connector::`를 사용함

## 추가 시나리오

- [shared_vault.rs](shared_vault.rs)에서 직접 인출 우회, 가격 장애, 한도 경계, 누락된 공유 마켓의 롤백을 검증함
- [wasm_scenarios.rs](wasm_scenarios.rs)에서 3단계 재담보 해소와 상환 후 담보 지분 환매를 검증함
