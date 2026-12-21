# RepoRouter와 참여 자격 검증

저장소 루트에서 `make test-repo-router`을 실행하면 이 디렉터리의 통합 테스트를 실행함
아래 번호는 트랜치 1 체크리스트와 같음. 단위 테스트는 `make test-unit`으로 별도 실행함

| 번호 | 완료 기준 | 대표 테스트 | 확인 범위와 남은 작업 |
| --- | --- | --- | --- |
| 01 | 한 거래에 보유자 승인 1회 | [`exact_borrower_tree_and_router_bypass_rejection`](permissions.rs#L33)<br>[`unsigned_open_and_factory_creation_are_rejected`](wasm_scenarios.rs#L74) | 로컬 승인 기록 1개와 무승인 요청 거절을 확인함. 실제 지갑의 서명 횟수 검증은 별도임 |
| 02 | 개설 순서와 최종 LTV 검사 | 단위 · [`mock_open_records_required_checks_and_call_order`](../../../../contracts/repo_router/src/test.rs#L270)<br>[`final_check_failure_reverts_collateral_cash_and_position`](opening.rs#L11) | 예치·잠금·개설·최종 검사 순서와 검사 실패 시 복원을 확인함 |
| 03 | 개설 실패 시 전체 복원 | [`each_open_stage_restores_balances_shares_debt_and_allocation`](wasm_scenarios.rs#L18) | 자격·만기·예치·잠금·현금 지급·최종 LTV에서 실패시킨 뒤 잔액, 지분, 채무와 할당을 비교함 |
| 04 | SAC 단독 참여 자격 | [`kyc_preflight_revocation_and_repayment_exit`](permissions.rs#L400)<br>단위 · [`sac_and_kyc_are_both_required`](../../../../contracts/participant_registry/src/test.rs#L268) | 설계 차이 있음. 현재는 SAC 승인과 별도 KYC 기록을 모두 요구함 |
| 05 | 개설 중지 중 상환과 인출 | [`pause_blocks_opening_but_not_repayment_withdrawal`](permissions.rs#L11)<br>단위 · [`mock_pause_and_ineligibility_reject_opening`](../../../../contracts/repo_router/src/test.rs#L339) | 개설을 차단해도 자산 전송 승인이 유효하면 만기 상환과 인출이 가능함 |
| 06 | Router 우회·만기 경과 차단 | [`exact_borrower_tree_and_router_bypass_rejection`](permissions.rs#L33)<br>단위 · [`maturity_rejects_first_and_additional_draws`](../../../../contracts/repo_market/src/test.rs#L313) | 직접 개설과 만기 도달 이후 최초·추가 차입을 거절함 |
| 07 | 보유자 승인 철회 후 상환과 인출 | [`frozen_collateral_still_allows_cash_repayment_and_unlock`](permissions.rs#L169) | 보유자와 볼트를 함께 동결하면 상환·잠금 해제는 가능하나 인출은 실패함. 보유자만 철회한 경우는 추가 검증 필요 |
| 08 | 중지·철회 중 청산 | [`maturity_boundaries_allow_full_third_party_repayment_and_keep_liquidation_disabled`](../market_pricing/repayment.rs#L160) | 현재 테스트는 청산 미지원 오류를 확인함. 실제 청산 성공 검증은 미구현임 |

[opening.rs](opening.rs)는 최초·추가 차입과 배치 개설을, [permissions.rs](permissions.rs)는 자격과 서명 조건을 검증함
[wasm_scenarios.rs](wasm_scenarios.rs)는 WASM 개설 실패 전후에 [공통 상태](../snapshot.rs)를 비교함
