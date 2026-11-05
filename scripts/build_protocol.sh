#!/usr/bin/env bash
# 명령 실패·미정의 변수·파이프 실패 시 즉시 중단하여 실패한 빌드를 성공으로 넘기지 않는다.
set -euo pipefail
# 어디서 실행해도 스크립트 위치에서 저장소 루트를 찾는다.
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
# WASM 빌드 캐시는 target/protocol에 모아 재사용한다.
export CARGO_TARGET_DIR="$repo_root/target/protocol"
# 9종 컨트랙트를 순서대로 빌드하여 artifacts/에 WASM을 저장한다. 업로드·배포는 하지 않는다.
for contract in collateral_vault collateral_vault_factory lending_vault participant_registry price_adapter repo_router repo_market market_factory maturity_controller; do
  stellar contract build --manifest-path "$repo_root/$contract/Cargo.toml" --out-dir "$repo_root/artifacts"
done
