# 원문 v1.1 기준 Vault 및 승인 경로

기준: [기술 아키텍처](repo-infra-on-stellar-technical-architecture.ko.html)의 2.1, 4.1, 4.2, 5.3.

## 승인 모델 정정

기존 `운용자 + Router + 차입자` 대출 승인은 원문과 달랐다.
운용자 역할·서명·임의 write_off API를 제거했다.

| 작업 | 승인 |
| --- | --- |
| 시장 생성·현금 예치 | 시장의 대여자 |
| 개시 | 차입자의 Router 호출 트리 서명 |
| Router → Market.open_position | 고정 Router 직접 호출 권한 + 차입자 승인 |
| Market → LendingVault.pay_out | 고정 Market 직접 호출 권한 |
| 일반 상환 | 지급자 승인; Market이 약정액 검증 |
| 발생이자 기준 조기 상환 | 지급자 + 시장 대여자 공동 승인; Market에서 검사 |
| Market → LendingVault.settle | 고정 Market + 실제 현금 지급자 및 하위 token.transfer |
| 담보 lock | 고정 Router + 담보 소유자 |
| 담보 release/seize | 해당 등록 시장 |
| 지분 withdraw/redeem | operator 승인; owner와 다르면 지분 allowance도 필요 |
| 지분 transfer/transfer_from | from 또는 allowance spender 승인 + 수령 자격 |

`require_auth()`는 함수와 정확한 인자 및 필요한 하위 호출을 검사한다.
직접 호출자 컨트랙트의 권한은 자동 충족되지만, 중간 컨트랙트를 거친 권한은
자동 전파되지 않는다. 필요할 경우 호출자가 `authorize_as_current_contract`로
하위 호출을 명시해야 한다. 트랜잭션 수수료 납부만으로 다른 주소 권한을 얻지 않는다.

```text
차입자 승인: Router.open → Market.open_position
Market 직접 권한: Market → LendingVault.pay_out
Vault 직접 권한: LendingVault → SAC.transfer(Vault, 차입자, 원금)
```

## LendingVault

- 고정 lender·market·registry·SAC. 시장 하나당 Vault 하나.
- 대여자만 deposit/mint의 from이 될 수 있다. 별도 operator를 쓰더라도 대여자 승인과
  현금 토큰 allowance가 필요하다. SEP-56의 operator는 프로토콜 운용자가 아니다.
- OpenZeppelin 0.8.0 토큰, allowance, 이벤트, Vault 내부 발행·소각을 재사용한다.
  [SDK 29 호환 조정 및 원본 해시](../vendor/openzeppelin/README.md)를 참고한다.
- SEP-56 deposit/mint/withdraw/redeem, preview, convert, max 조회를 제공한다.
- 대출 중에도 추가 예치 및 유휴 현금 한도 출금이 가능하다. max_withdraw/max_redeem에 반영한다.
- 현금 + 시장이 기록한 잔존 청구액으로 총자산을 계산한다. 원문을 해석해 개시 시
  약정 P2를 청구액으로 기록한다. 현금만 쓰는 OpenZeppelin 기본 가격 함수를 그대로 쓰지 않는다.
- 포지션별 청구액은 별도 persistent 항목이며, 시장이 여러 보유자를 처리할 수 있다.
- settle은 시장이 검증한 지급액·잔존 채권을 반영한다. paid가 줄어든 채권보다 클 수 없다.
  이자 할인·손실의 정당성 및 만기/부도 판단은 반드시 고정 Market이 검사해야 한다.
- Vault는 Market에 콜백하지 않는다. 임의 Market 교체, 관리자 인출, 업그레이드 함수가 없다.
- 지분 이전/발행은 can_receive를 검사한다. 출금·상환에는 별도 자격 게이트가 없다.
- SAC 승인/동결은 별개이며 실제 전송에서 적용된다. direct deposit에는 사전 allowance가 불필요하다.

## CollateralVault와 인터페이스 차이

기존 담보 소유자별 구현·시장별 allocation을 유지한다. 실제 LendingVault 지분의
예치·인출을 통합 테스트한다. 원문의 seize(to, amount)는 이 저장소에서
seize(market, recipient, amount)로 시장을 명시하고 그 주소의 require_auth를 확인한다.
Factory의 compute_address는 원문의 vault_address와 같은 역할이다.

## 통합 가격 어댑터

기존 FixedPriceAdapter는 `PriceAdapter` 하나로 통합했습니다. 배포 시 Fixed 비율 또는
SEP-40 Oracle 모드를 고정하며, mode/feed/base/decimals/max_age/자산 매핑 변경 API는 없습니다.
평가 실패 시 자동 고정 가격 전환은 없습니다. 상환·자유 담보 인출에는 가격을 조회하지 않고,
만기 도달 자체의 부도 선언도 가격 없이 처리합니다. 만기 전 담보 부족 판단과 청산은
유효한 가격이 필요합니다. 실제 제공자·피드는 미선정이며 테스트는 MockFeed입니다.
[설정·검증 상세](../price_adapter/README.md)를 참고하세요.

## 전체 구현 및 검증 범위

2.1의 9개 컨트랙트가 별도 WASM으로 구현되었습니다. `repo_router`, `repo_market`,
`market_factory`, `participant_registry`, `maturity_controller`, `price_adapter`가
실제 Vault와 연결됩니다. `integration_tests`는 실제 구현을 사용하며 9개 전부 WASM으로
실행하는 개시·상환·부도·청산 사례도 포함합니다.
기존 `lending_vault/src/test.rs`의 작은 Router/Market/Registry는 Vault 단위 테스트 대역으로 유지합니다.

[구현 HTML](protocol-implementation.ko.html)과 [검증 증빙](protocol-validation.json)을 참고하세요.
네트워크 배포, 외부 감사, 실제 발행자 승인, 90% 커버리지, 모든 불변식별 상태기반
1,000개 시퀀스 검증은 완료되지 않았습니다. 기존 CollateralVault의 1,000개 시퀀스와
새 계산 속성 시퀀스는 이 전체 검증 요구사항을 대신하지 않습니다.
원문의 P2 장부가로 출금하는 모델은 미실현 손실을 자동 평가하지 않습니다.

테스트는 MockAuth로 호출 트리 검사를 수행하며 실제 서명 암호학/네트워크 통합 검증은 아니다.
기존 ABI와 호환되지 않으므로 기존 배포 업그레이드가 아닌 신규 배포·바인딩 생성이 필요하다.

```sh
make -C lending_vault test
make -C lending_vault build
make -C collateral_vault test
```
