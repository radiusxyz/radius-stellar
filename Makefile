.PHONY: default all build test fmt clean protocol-build protocol-test protocol-report

default: build

all: test

build: protocol-build

test: protocol-test

fmt clean:
	@for contract in collateral_vault collateral_vault_factory lending_vault participant_registry fixed_price_adapter price_adapter repo_router repo_market market_factory maturity_controller repo_types integration_tests; do \
		cargo $@ --manifest-path "$$contract/Cargo.toml" || exit $$?; \
	done

protocol-build:
	bash scripts/build_protocol.sh

protocol-test:
	python3 scripts/verify_protocol.py

protocol-report:
	python3 scripts/render_protocol_html.py
