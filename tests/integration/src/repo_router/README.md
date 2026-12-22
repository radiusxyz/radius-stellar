# RepoRouter와 참여 자격 검증

저장소 루트에서 `make test-repo-router`을 실행하면 이 디렉터리의 통합 테스트를 실행함
아래 번호는 트랜치 1 체크리스트와 같음. 단위 테스트는 `make test-unit`으로 별도 실행함

| 번호 | 완료 기준 | 대표 테스트 | 확인 범위와 남은 작업 |
| --- | --- | --- | --- |
| 01 | 한 거래에 보유자 승인 1회 | [`exact_borrower_tree_and_router_bypass_rejection`](permissions.rs#L45)<br>[`unsigned_open_and_factory_creation_are_rejected`](wasm_scenarios.rs#L74) | 전체 WASM에서 보유자 승인 1개와 무승인·원금 변경 요청 거절을 확인함. [Testnet 거래 검증](../../../../scripts/console/verify-open.mjs)과 [지갑 대역 검증](../../../../scripts/console/open.test.mjs)을 분리함. 실제 지갑 검증은 10번에서 진행함 |
| 02 | 개설 순서와 최종 LTV 검사 | 단위 · [`mock_open_records_required_checks_and_call_order`](../../../../contracts/repo_router/src/test.rs#L279)<br>[`final_check_failure_reverts_collateral_cash_and_position`](opening.rs#L11) | 예치·잠금·개설·최종 검사 순서와 검사 실패 시 복원을 확인함 |
| 03 | 개설 실패 시 전체 복원 | [`each_open_stage_restores_balances_shares_debt_and_allocation`](wasm_scenarios.rs#L18) | 자격·만기·예치·잠금·현금 지급·최종 LTV에서 실패시킨 뒤 잔액, 지분, 채무와 할당을 비교함 |
| 04 | 대여자와 차입자의 자격 분리 | [역할별 WASM 테스트 3건](eligibility.rs) · [차입자 철회 후 상환](permissions.rs#L420) · [단위 테스트](../../../../contracts/participant_registry/src/test.rs#L289) | 로컬 검증 완료. 대여자는 현금 SAC 승인만 필요함. 차입자는 기초 담보 SAC 승인 및 유효한 KYC/KYB 기록이 필요함. 현금 승인 철회·복원과 재담보 차입 시 역할 전환도 검증함 |
| 05 | 개설 중지 중 상환과 인출 | [`pause_blocks_opening_but_not_repayment_withdrawal`](permissions.rs#L8)<br>단위 · [`mock_pause_and_ineligibility_reject_opening`](../../../../contracts/repo_router/src/test.rs#L354) | 만기 전에 최초·추가 차입이 중지 중 거절되고 재개 후 동일한 입력으로 성공함. 다시 중지해도 상환과 인출이 가능함 |
| 06 | Router 우회·만기 경과 차단 | [`exact_borrower_tree_and_router_bypass_rejection`](permissions.rs#L45)<br>단위 · [`maturity_rejects_first_and_additional_draws`](../../../../contracts/repo_market/src/test.rs#L317) | 직접 개설과 만기 도달 이후 최초·추가 차입을 거절함 |
| 07 | 승인 철회 후 상환·잠금 해제·담보 회수 | [WASM 종료 테스트 4건](exits.rs) | 보유자만 동결, 볼트만 동결, 동시 동결 및 개설 중지, KYC/KYB 기록 철회를 구분해 검증함 |
| 08 | **남은 작업** · 청산 | [현재 미지원 동작](../market_pricing/repayment.rs#L160) | 실제 청산과 손실 정산은 별도 계획으로 보류함 |
| 09 | **남은 작업** · WisdomTree KYC/KYB 연동 | [PermissionAdapter](../../../../contracts/permission_adapter/README.md) | 승인 결과를 조회할 API 기능과 접근 권한을 확보한 뒤 차입자 주소·담보 매핑, 승인·만료·철회 반영 및 대조가 필요함. 모의 기록은 실제 승인 증거에서 제외함 |
| 10 | **남은 작업** · 실제 Stellar Wallet 서명 요청 1회 확인 | [지갑 검증 절차](../../../../apps/web/README.md) | 지갑 연결 방식은 추후 결정함. 연결 동의를 제외한 보유자 서명 요청 1회와 원장 거래 1건을 대조해야 함 |

[기초 담보 볼트의 별도 승인 검사 #76](../vault_connector/draw_authorization.rs)에서 최초 및 추가 차입, 배치 최종 검사와 지급 실패 시 상태 복원을 검증함

## 07 · 승인 철회 시 종료 순서

| 상태 | 만기 상환과 담보 회수 |
| --- | --- |
| KYC/KYB 기록만 철회, 담보 전송 가능 | 개설 중지 여부와 관계없이 상환과 인출을 한 배치로 완료함 |
| 보유자 또는 볼트의 담보 SAC 승인 철회 | 현금 전송이 가능하면 상환만 먼저 실행함. 채무와 할당은 0이 되고 자유 담보 10,000과 지분이 유지됨 |
| 담보 전송 불가 상태에서 상환·인출을 같은 배치로 실행 | 인출 실패로 배치 전체가 취소되어 채무와 할당이 남음 |
| 발행자가 필요한 양쪽 승인을 복원 | 개설 중지 중에도 보유자가 담보 전액을 인출할 수 있음 |

[Stellar 자산 전송 제한](https://developers.stellar.org/docs/tokens/control-asset-access)이 적용되는 동안 즉시 수령은 불가능함. 07의 완료 범위는 상환·해제, 인출 실패 시 잔액 보존, 승인 복원 후 수령까지임

[opening.rs](opening.rs)는 최초·추가 차입과 배치 개설을, [permissions.rs](permissions.rs)는 자격과 서명 조건을 검증함
[wasm_scenarios.rs](wasm_scenarios.rs)는 WASM 개설 실패 전후에 [공통 상태](../snapshot.rs)를 비교함

## 담보 보충과 실패 복원 · [#70](https://github.com/radiusxyz/repo-market-stellar/issues/70)

- [단위 테스트](../../../../contracts/repo_router/src/test.rs#L448)에서 포지션이 없는 경우와 정식 볼트가 누락된 경우의 오류를 구분함. 볼트 조회 실패는 단독 호출과 배치 모두 예치 전에 거절함
- [WASM 통합 테스트](exits.rs#L132)에서 보충 예치 100 후 101을 잠그려는 단독 호출과 배치가 모두 실패하고 현금·담보·지분·채무가 유지됨. 잠금량 100으로 재시도하면 할당이 10,100으로 증가함
- [개설 중지 및 가격 장애](../vault_connector/shared_vault.rs#L90)가 겹쳐도 기존 포지션의 보충과 만기 상환이 가능함

## 01 · 이전 Testnet 배포의 자동 검증 기록

아래 결과는 역할별 자격 분리 전 배포본에 해당함. 현재 소스의 Testnet 재배포와 실제 지갑 검증은 별도임

- [원장 6375140의 개설 거래](https://stellar.expert/explorer/testnet/tx/da9271b26595c1db07261566c661a0197bb41dbed48fcdc5fb4bc90e34b7afbc)에서 보유자 서명 1개, 승인 1개, `RepoRouter.open` 오퍼레이션 1개 확인
- 콘솔 테스트 키로 100 RCOLL을 한 번에 예치·잠금하고 80 RCASH를 수령함. 사전 대여자 현금 공급은 별도 거래임
- 독립된 v3 테스트 마켓에서 mock RCOLL의 NAV 검사에 Testnet EUR/USD 피드를 사용함. 실제 WTGXX 가격 검증은 범위 밖임
- [콘솔 UI 검사](../../../../scripts/console/ui-check.mjs)는 Chrome에서 지갑 대역의 서명 요청 1회를 확인함. 실제 Stellar Wallet에서의 서명 요청 횟수는 별도 검증 대상임
