# OpenZeppelin Stellar Contracts 0.8.0

Source: https://github.com/OpenZeppelin/stellar-contracts/releases/tag/v0.8.0
Downloaded from crates.io: stellar-tokens, stellar-contract-utils, stellar-governance 0.8.0.
MIT license: LICENSE in this directory. Each package preserves Cargo.toml.orig,
README.md and a SHA-256 manifest for every original source file.

Local compatibility change: Cargo.toml changes soroban-sdk 28.0.0 to =29.0.1 and
uses local, version-pinned OpenZeppelin dependencies. Rust source is unchanged.
This is an SDK compatibility adaptation, not an upstream SDK-29 release or audit.
LendingVault reuses the token implementation, vault internal deposit/withdraw
operations and events. It overrides all price/limit methods for local receivables.
Run LendingVault tests and build after any dependency change; do not silently update.
