# WisdomTree WTGX / RedStone 확인 결과

확인일: 2026-11-05, Mainnet. 거래 제출 없이 조회·시뮬레이션만 실행했습니다.

## 자산 식별

- 펀드 식별자: WTGXX
- Stellar 자산 코드: WTGX
- 발행자: `GDMBNMFJ3TRFLASJ6UGETFME3PJPNKPU24C7KFDBEBPQFG2CI6UC3JG6`
- 계산한 Mainnet SAC: `CCDI4CNUSRI2UYQ2F44VVUB47WNYQL552SQLL5KT6JQHDTTOS4PAWQ5G`
- 발행자 home_domain: stellar.wisdomtree.com
- 현재 발행자 플래그: auth_required=true, auth_revocable=true, auth_clawback_enabled=true

출처: [WisdomTree stellar.toml](https://stellar.wisdomtree.com/.well-known/stellar.toml),
[Horizon 발행자 계정](https://horizon.stellar.org/accounts/GDMBNMFJ3TRFLASJ6UGETFME3PJPNKPU24C7KFDBEBPQFG2CI6UC3JG6).
소유자의 계정뿐 아니라 Vault의 보유·전송 승인도 별도로 필요합니다.

첨부본의 18개 CURRENCIES 항목을 [정규화된 목록](../config/assets/wisdomtree.mainnet.json)에 보존했습니다.
SAC 주소는 각 code + issuer + Mainnet passphrase로 계산했습니다. 다른 17개 자산의
실제 잔액·배포 상태를 모두 검증했다는 뜻은 아닙니다. 첨부본/공식 목록의 마지막 ACCOUNTS
문자열에는 닫는 따옴표 누락이 있어, 원문 전체를 조용히 수정하지 않고 CURRENCIES를 각각 읽었습니다.
이 목록은 발행 자산 메타데이터이며 실시간 NAV 피드가 아닙니다.

## RedStone Mainnet SEP-40

조회 계약: `CBMGLKUQZVSAIL5CPDDAWSUY7MAKXISHMOZEVLMBUWBMFGHRJSR4WYRF`

1. `assets()` 결과 21개에 정확한 WTGX SAC 주소가 없습니다.
2. `lastprice({"Stellar":"CCDI4CNUSRI2UYQ2F44VVUB47WNYQL552SQLL5KT6JQHDTTOS4PAWQ5G"})` 결과는 `null`입니다.
3. 첨부본의 다른 자산도 정확한 SAC 주소로 비교했을 때 21개 목록과 일치하지 않았습니다.

[원시 결과·발행자 플래그·비교 범위 JSON](../out/oracles/wisdomtree-redstone-review.json)을 참고하세요.
이 결과는 조회 시점의 해당 Stellar SEP-40 계약에 한정됩니다. RedStone의 다른 체인·별도
feed·custom feed가 없다는 뜻은 아닙니다. 같은 BTC/ETH/SPXU 코드의 다른 발행 자산과 혼동하지 않습니다.

[Cap의 WTGXX 통합 발표](https://www.cap.app/blog/wisdomtree-wtgxx-joins-the-cap-stablecoin-network)는
RedStone이 WTGXX reserve valuation에 관여한 별도 사례입니다. 이 발표만으로 Stellar WTGX
SAC의 SEP-40 가격이 제공된다고 판단할 수 없습니다.

## 반영한 설정

- Mainnet 선호 경로: RedStone SEP-40.
- Testnet 선호 경로: 공식 목록의 RedStone multi-feed. 두 방식의 차이는 PriceAdapter가 처리합니다.
- Mainnet WTGX의 정확한 자산 주소는 채웠지만 feed_key는 미설정, support_confirmed=false입니다.
- Testnet에는 해당 Mainnet 주소를 복사하지 않습니다. 별도 mock 자산과 피드 매핑이 필요합니다.
- USDM1 가격 지원도 여전히 미확인입니다. USD/USDC 가격으로 대신하지 않습니다.
- deployment_ready=false를 유지합니다. NAV $1 목표를 근거로 자동 Fixed 전환하지 않습니다.

실제 가격 연동을 마치려면 RedStone에서 Stellar WTGX의 정확한 자산 매핑, NAV 제공 방식,
업데이트 주기·max_age, Testnet 검증 경로를 확정해야 합니다. 외부 연락·피드 신청·배포는 실행하지 않았습니다.
