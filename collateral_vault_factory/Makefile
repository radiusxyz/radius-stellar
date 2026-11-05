default: build
.PHONY: build test fmt clean
build:
	stellar contract build --out-dir ../artifacts
test:
	$(MAKE) -C ../collateral_vault build
	cargo test
fmt:
	cargo fmt --all
clean:
	cargo clean
