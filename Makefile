.PHONY: default all build test fmt clean protocol-build protocol-test protocol-report
.PHONY: test-unit test-mock test-wasm test-auth test-accounting test-rollback test-regression test-properties
.PHONY: test-integration test-vault-connector test-vault-checklist test-repo-router test-market-pricing
.PHONY: test-market-creation test-opening test-repayment test-permissions test-shared-vault test-pricing

# All crates share the workspace build cache.
export CARGO_TARGET_DIR := $(CURDIR)/target

default: build

all: test

build: protocol-build

test: protocol-test

fmt clean:
	cargo $@

protocol-build:
	bash scripts/build_protocol.sh

protocol-test:
	python3 scripts/verify_protocol.py

protocol-report:
	python3 scripts/render_protocol_html.py

# 모든 계약과 공통 계산의 개별 테스트. Factory/LendingVault 일부는 실제 WASM도 사용한다.
test-unit: protocol-build
	cargo test --workspace --exclude radius-integration-tests --locked --offline

# Mock 검사 호출 순서·조건부 생략·실패 전파. 실제 토큰 회계와 구분한다.
test-mock:
	cargo test --manifest-path contracts/repo_router/Cargo.toml --locked --offline

# 모듈 경계까지 지정해 pricing 필터가 pricing_parity 등 다른 묶음에 일치하지 않도록 함
INTEGRATION_TEST := cargo test -p radius-integration-tests --locked --offline

test-integration: protocol-build
	$(INTEGRATION_TEST)

test-vault-connector: protocol-build
	$(INTEGRATION_TEST) test::vault_connector::

# 볼트 승인, 배포, 압류, 클로백 등 계약별로 검증하는 항목도 포함함
test-vault-checklist: test-vault-connector
	cargo test --locked --offline -p radius-collateral-vault -p radius-collateral-vault-factory

test-repo-router: protocol-build
	$(INTEGRATION_TEST) test::repo_router::

test-market-pricing: protocol-build
	$(INTEGRATION_TEST) test::market_pricing::

test-market-creation: protocol-build
	$(INTEGRATION_TEST) test::market_pricing::market_creation::

test-opening: protocol-build
	$(INTEGRATION_TEST) test::repo_router::opening::

test-repayment: protocol-build
	$(INTEGRATION_TEST) test::market_pricing::repayment::

test-permissions: protocol-build
	$(INTEGRATION_TEST) -- test::repo_router::permissions:: test::repo_router::eligibility:: test::repo_router::exits::

test-shared-vault: protocol-build
	$(INTEGRATION_TEST) test::vault_connector::shared_vault::

test-pricing: protocol-build
	$(INTEGRATION_TEST) test::market_pricing::pricing::

# 실제 전체 WASM을 연결한 거래 흐름·권한·회계·롤백 묶음.
test-wasm: protocol-build
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline wasm_scenarios

# WASM 권한 거부와 기존 정확한 보유자 승인 트리 성공 검증을 함께 실행한다.
test-auth: protocol-build
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline wasm_scenarios::authority
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline exact_borrower_tree_and_router_bypass_rejection

# 업무 회계: 현금·채권·지분·담보 할당의 전후 정합성.
test-accounting: protocol-build
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline wasm_scenarios::accounting

# 실패 지점별 업무 상태 복원. 이전에 확정된 별도 거래는 롤백 대상이 아니다.
test-rollback: protocol-build
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline wasm_scenarios::rollback

# 기초 담보 자격 철회 후에도 고정 대여자의 자유 LV 지분 반환이 가능한지 검증한다.
test-regression: protocol-build
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline review_revoked_holder

# 볼트의 1,000개 상태 전이 시퀀스와 정수 계산의 반올림·단조성 속성.
test-properties: protocol-build
	cargo test --manifest-path contracts/collateral_vault/Cargo.toml --locked --offline randomized_sequences
	cargo test --manifest-path tests/integration/Cargo.toml --locked --offline arithmetic_property_sequences

.PHONY: test-protocol-config
# ProtocolConfig 권한·설정·TTL 단위 검증
test-protocol-config:
	cargo test --manifest-path contracts/protocol_config/Cargo.toml --locked --offline

.PHONY: test-storage-keeper
# TTL 유지 계약과 오프체인 복원·연장·실패 보고 흐름 검증
test-storage-keeper: test-protocol-config
	cargo test -p radius-repo-market -p radius-lending-vault --locked --offline keep_alive
	cargo test -p radius-permission-adapter --locked --offline storage_retention_does_not_extend_kyc_validity
	cargo test -p radius-keepers --locked --offline storage::

.PHONY: test-keepers
test-keepers: protocol-build
	cargo test -p radius-keepers --locked --offline
	cargo test -p radius-integration-tests --locked --offline --lib test::keepers
