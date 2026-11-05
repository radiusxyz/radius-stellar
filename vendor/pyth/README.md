# Pyth Lazer Stellar SDK 0.4.0

Official source: https://github.com/pyth-network/pyth-lazer-public
Crate: https://crates.io/crates/pyth-lazer-stellar-sdk/0.4.0
Apache-2.0 license preserved in LICENSE. Source files are unchanged and recorded
in pyth-lazer-stellar-sdk/UPSTREAM-SHA256.json.

The only adaptation is soroban-sdk =26.1.0 -> =29.0.1 in Cargo.toml. The original
Cargo.toml.orig is preserved. This is a local compatibility adaptation, not an
upstream SDK-29 release or audit.

PriceAdapter calls the configured verifier's verify_update from inside the
contract before the SDK parses the returned payload. Standalone parse_payload
is never used to accept caller-supplied prices. Tests use a verifier mock and do
not replace a provider cryptographic-verification audit or real subscription.
