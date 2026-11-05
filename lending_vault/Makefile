default: build
.PHONY: build test fmt clean
build:
	stellar contract build --out-dir ../artifacts
test: build
	cargo test
fmt:
	cargo fmt --all
clean:
	cargo clean
