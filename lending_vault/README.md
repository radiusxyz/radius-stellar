# LendingVault

시장별 고정 대여자·현금 SAC·RepoMarket을 갖는 Vault입니다.
[아키텍처 2.1](../docs/repo-infra-on-stellar-technical-architecture.ko.html) 및
[승인 규칙과 구현 범위](../docs/vault-authorization.md)를 따릅니다.

## 인터페이스

생성자: `__constructor(lender, asset, market, registry)` — lender 승인 필요.
Market과 Registry는 배포된 WASM이어야 합니다. 설정 교체·업그레이드 API는 없습니다.

| 함수 | 결과 및 권한 |
| --- | --- |
| deposit(assets, receiver, from, operator) | 지분 반환. from은 고정 대여자, from/operator 승인 |
| mint(shares, receiver, from, operator) | 필요한 현금 반환. 예치와 같은 권한 |
| withdraw(assets, receiver, owner, operator) | 소각 지분 반환. operator 승인, 타인 지분이면 allowance 필요 |
| redeem(shares, receiver, owner, operator) | 지급 현금 반환. 출금과 같은 권한 |
| pay_out(holder, principal, due) | 고정 Market만. 현금 지급 및 포지션별 P2 기록 |
| settle(holder, payer, paid, remaining) | 고정 Market만. paid > 0이면 payer 및 하위 전송 승인 |
| pay_fee(recipient, amount) | 고정 Market만. 상환 이자 수수료 즉시 전송, 실패 시 전체 거래 취소 |
| transfer / transfer_from | OpenZeppelin SEP-41 전송 + 수령자 자격 검사 |
| approve / allowance / burn / burn_from | OpenZeppelin 승인·소각 규칙 |
| convert_to_* / preview_* / max_* | 현금 + 잔존 청구액 기준 변환·미리보기·한도 |
| available_cash / outstanding / position_due | 유휴 현금·전체 청구액·개별 청구액 조회 |
| keep_alive(holder) | 권한 없이 회계·포지션 TTL 연장 |

발행·지분 수령은 Registry의 `can_receive(share_asset, recipient)`를 검사합니다.
계약 주소라는 이유만으로 수령을 허용하지 않습니다. Registry의 실제 SAC 자격 및
CollateralVault 출처 확인은 운영 Registry가 구현해야 합니다.
상환·인출에는 별도 자격 게이트가 없지만 현금 SAC의 승인·동결은 실제 전송에 적용됩니다.

총자산은 현금과 만기 약정 잔존 채권(P2)의 합계이며, 미실현 손실을 자동 평가하지 않습니다. Market.debtOf의 현재 발생액 조회와는 다릅니다. 상환 수수료 전송은 현금을 감소시킵니다.
Market이 검증한 상환·할인 상환·청산 손실을 settle로 반영해야 합니다.
대출 중에도 유휴 현금과 지분 가치 한도에서 출금할 수 있습니다.

## 이벤트와 오류

OpenZeppelin transfer, approve, burn, deposit, withdraw 이벤트와
`DebtChanged(holder, previous, current, cash)`를 발행합니다.
`cash`는 개시에서는 지급 원금, 정산에서는 수취 현금입니다.
이자·청산의 업무 이벤트는 실제 Market이 별도로 발행해야 합니다.

자체 오류: InvalidAmount(1), InvalidContract(2), UnsupportedAsset(3), Ineligible(4),
NotLenderAccount(5), InsufficientCash(6), Overflow(7), MissingAccounting(8),
PositionExists(9), UnknownPosition(10), TransferMismatch(11), InvalidSettlement(12).
OpenZeppelin 및 SAC가 발생시키는 오류는 호출자에게 전파됩니다.

## 빌드·테스트

```sh
make -C lending_vault build
make -C lending_vault test
```

`test`는 먼저 WASM을 빌드합니다. 테스트에는 실제 WASM 실행과 실제 CollateralVault에
지분을 예치·인출하는 경로가 포함됩니다. 이 폴더의 단위 테스트는 작은 대역을 쓰며,
`integration_tests`에서는 실제 Router·Market·Registry 및 전체 WASM을 연결합니다.

OpenZeppelin 0.8.0 소스는 [vendor](../vendor/openzeppelin/README.md)에 MIT 라이선스와
원본 해시를 보존했습니다. SDK 29 호환 조정에 대한 별도 보안 감사는 수행하지 않았습니다.

## 예치 만기

생성자는 Market과 같은 `maturity`를 받아 저장합니다. `maturity()`로 조회할 수 있으며 Market으로 역호출하지 않습니다.

- 만기 직전까지 기존 조건으로 deposit/mint 가능.
- 정확한 만기부터 deposit/mint는 Matured 오류, max_deposit/max_mint는 0.
- 별도 유예 기간 없이 정확한 만기부터 예치·mint를 거부합니다. 만기 상환 가능 여부는 RepoMarket.isMatured()가 같은 maturity로 판정합니다.
- withdraw/redeem에는 만기 제한을 추가하지 않으며 기존 현금·승인 조건 적용.

생성자 ABI가 변경되어 새 WASM 및 Factory와 함께 배포해야 합니다.
