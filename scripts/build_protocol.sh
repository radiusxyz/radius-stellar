#!/usr/bin/env bash
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
export CARGO_TARGET_DIR="$repo_root/target/protocol"
for contract in collateral_vault collateral_vault_factory lending_vault participant_registry price_adapter repo_router repo_market market_factory maturity_controller; do
  stellar contract build --manifest-path "$repo_root/$contract/Cargo.toml" --out-dir "$repo_root/artifacts"
done
