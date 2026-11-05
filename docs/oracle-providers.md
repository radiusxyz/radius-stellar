# Oracle providers: Mainnet / Testnet

기준: [Stellar 공식 Oracle Providers](https://developers.stellar.org/docs/data/oracles/oracle-providers),
조회일 2026-11-05. 주소와 가용성은 이후 변할 수 있습니다.

네트워크별 카탈로그:
[Mainnet](../config/oracles/mainnet.json), [Testnet](../config/oracles/testnet.json).
각 파일은 network passphrase, SHA-256 network_id, 공개 RPC, 공식 제공자 주소를 구분합니다.
[읽기 전용 RPC 증빙](oracle-network-probe.json)은 ABI와 네트워크 식별자 확인 결과입니다.
**현재 탐색 스크립트의 `abi_compatible`는 필수 함수명 존재만 비교한 결과입니다. 인자·반환 타입 전체 호환성을 검사하지 않습니다.**
**ABI 조회 성공은 실제 피드 지원·가격 최신성·제공자 신뢰성·배포 준비 완료를 뜻하지 않습니다.**

| 제공자 | PriceAdapter backend | Mainnet | Testnet |
| --- | --- | --- | --- |
| RedStone | Sep40 또는 RedStone multi-feed | 공식 SEP-40/multi-feed 주소 제공 | 공식 multi-feed 주소 제공 |
| Reflector | Sep40 | DEX·외부시장·fiat 3개 주소 | 동일 종류 3개 주소 |
| Band | Band get_ref_data, 9 decimals | 공식 주소·ABI 확인 | 공식 기재 주소가 현재 RPC에서 조회되지 않음 |
| DIA | Dia read_oracle_value, 8 decimals | 공식 목록에 주소 없음 | 공식 기재 주소가 현재 RPC에서 조회되지 않음 |
| Pyth | Pyth(channel), verifier + 캐시 | 공식 verifier 제공 | 공식 verifier 제공 |
| Chainlink | Chainlink latest_round, 18 decimals | 공식 Data Feeds proxy | 공식 Data Feeds proxy |

Mainnet/Testnet은 같은 계약이라고 가정하지 않습니다. 어댑터 생성·가격 조회·Pyth 업데이트에서
고정 `network_id`와 실행 원장의 network_id를 비교합니다. 잘못된 네트워크는 WrongNetwork입니다.
카탈로그의 주소는 코드에서 자동 fallback되는 목록이 아닙니다. 한 어댑터는 한 제공자·dataset·모드를 고정합니다.

## 제공자별 차이

- **RedStone/Reflector SEP-40:** base/decimals를 고정값과 대조하고 lastprice를 호출합니다.
  [SEP-40](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0040.md),
  [RedStone 안내](https://docs.redstone.finance/docs/technical-reference/non-evm-chains/stellar/).
- **RedStone multi-feed:** `read_price_data_for_feed(String)`의 U256 가격과 package_timestamp를 읽습니다.
  package_timestamp는 milliseconds이므로 초로 정규화합니다. write_timestamp로 최신성을 대신하지 않습니다.
  기준은 [공식 connector](https://github.com/redstone-finance/redstone-oracles-monorepo/tree/main/packages/stellar-connector)입니다.
- **Band:** `get_ref_data(Vec<Symbol>)`의 rate, resolve_time을 읽습니다. rate의 정밀도는 9입니다.
  [공식 소스](https://github.com/bandprotocol/band-std-reference-contracts-soroban).
- **DIA:** `read_oracle_value(String)`의 `(u128 price, u128 timestamp)`를 읽습니다.
  [공식 Stellar 가이드](https://www.diadata.org/docs/guides/chain-specific-guide/stellar).
  현재 공식 Testnet 주소가 조회되지 않으므로 실제 계약 재확인 전 사용 불가로 취급합니다.
- **Chainlink:** `latest_round(BytesN<32> data_id, 18)`의 round_id, I256 answer, timestamp를 읽습니다.
  `data_id`는 심볼이 아니라 공급자 지정 32-byte Feed ID입니다.
  [공식 온체인 가이드](https://docs.chain.link/data-feeds/stellar/using-data-feeds-on-chain).
  Data Streams는 별도의 allowlist/pull 제품이며 이 작업의 Data Feeds backend와 구분합니다.
- **Pyth:** `update_prices(payload)`에서 고정 verifier의 verify_update를 호출한 뒤 공식 SDK로 반환 payload를 파싱합니다.
  price/exponent/**per-feed** feed_update_timestamp를 사용하고 microseconds를 초로 정규화합니다.
  서명 데이터의 수신은 Pyth Pro 구독이 필요합니다. 구독·유료 API·자동 릴레이는 시작하지 않았습니다.
  [공식 Stellar 가이드](https://docs.pyth.network/pro/use-prices-on-blockchain/stellar).

## Pyth 업데이트

`OracleBackend::Pyth(channel)`에서 channel은 어댑터 설정 기준 0=RealTime,
1=50ms, 2=200ms, 3=1000ms입니다. 서버 구독과 일치해야 합니다.
SDK가 parse한 channel enum을 이 값과 비교합니다. wire의 channel byte는 이 값+1입니다.
가격·exponent·feedUpdateTimestamp를 구독 필드에 포함해야 합니다.

누구나 서명 payload를 제출할 수 있지만, 고정 verifier가 검증하기 전에는 캐시에 쓸 수 없습니다.
네트워크·channel·양수 가격·시각·max_age를 검사하고, 이전/동일한 per-feed timestamp는 거절합니다.
그 뒤 quote는 검증된 캐시만 읽습니다. 오래된 캐시에는 고정 가격 fallback이 없습니다.
[SDK 0.4.0 출처·SDK 29 조정](../vendor/pyth/README.md)을 보존했습니다.
로컬 테스트의 verifier mock은 실제 공급자 서명 검증이나 실제 구독을 대신하지 않습니다.

## WTGXX / USDM1: 아직 준비되지 않은 부분

제공자가 Stellar에 배포되어 있다고 해서 해당 자산의 가격이 있다는 뜻은 아닙니다.
현재 두 프로필의 `repo_wtgxx_usdm1`은 자산 주소·feed key·max_age·지원 증빙을 **null/false**로 둡니다.
BTC, ETH, USDC, USD의 가격을 WTGXX NAV나 USDM1로 자동 연결하지 않습니다.
피드가 없으면 해당 제공자와 custom feed를 협의하거나 별도의 검증된 발행자 NAV 소스가 필요합니다.

일반적으로 heartbeat가 다른데도 max_age=300을 공통 운영값으로 넣으면 정상 피드도 거절될 수 있습니다.
시장 정책과 실제 공급자 heartbeat를 검토한 max_age_seconds를 명시해야 합니다.

## 재현 및 구성

```sh
# 카탈로그 형식/주소/네트워크 해시 검증. deployment_ready는 false.
python3 scripts/oracle_profiles.py validate --network mainnet
python3 scripts/oracle_profiles.py validate --network testnet

# 계약 ABI와 RPC network 식별자만 조회. 자금·키·거래 제출 불필요.
python3 scripts/probe_oracles.py --network both

# 프로필의 실제 자산/피드/지원 증빙/Factory/max_age를 검토해 채운 후
python3 scripts/oracle_profiles.py prepare --network testnet \
  --provider reflector --dataset external --out out/oracle-testnet.constructor.json
python3 scripts/oracle_profiles.py prepare --network mainnet \
  --provider redstone --dataset sep40 --out out/oracle-mainnet.constructor.json
```

`prepare`는 선택된 공식 주소의 ABI·RPC network 확인도 요구합니다. 현재 기본 템플릿은
WTGXX/USDM1 설정이 없으므로 prepare가 실패하는 것이 정상입니다. 이 명령은 배포하지 않습니다.
같은 backend의 양쪽 가격을 같은 quote 통화·정밀도로 읽어 비율을 계산합니다.
오류 시 신규 개시·마진평가·청산은 거절하고, 가격을 사용하지 않는 상환·자유 담보 인출은 유지합니다.

## DIA Testnet 조회 실패 재확인

공식 문서는 여전히 `CAEDPEZDRCEJCF73ASC5JGNKCIJDV2QJQSW6DJ6B74MYALBNKCJ5IFP4`를 Testnet 주소로 안내합니다. 공개 Testnet RPC에서 캐시를 끄고 `stellar contract info interface`로 다시 조회했으며 `Contract not found`를 반환했습니다. 가격 함수 실행 전 인터페이스 조회 단계에서 실패한 것입니다. Testnet 리셋·미재배포·아카이브 중 어느 원인인지는 이 결과만으로 확정하지 않습니다.

공식 자료: https://www.diadata.org/docs/guides/chain-specific-guide/stellar
