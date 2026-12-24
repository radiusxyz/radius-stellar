# radius-stellar

Fixed-term repo markets on Stellar, built with Rust and Soroban smart contracts.

A lender supplies cash to one borrower until a fixed maturity. The borrower pledges collateral, such as WTGXX, and draws cash at a fixed APR. The lender receives shares in the market's lending vault and can pledge those shares to borrow in another market.

The local sandbox uses mock USDC, USDM1 and WTGXX. The [Stellar Testnet asset deployment](#stellar-testnet-assets) registers USDC and USDM1 for lending and WTGXX as collateral. The separate [Testnet console](#testnet-console) issues RCASH and RCOLL for isolated tests.

## Background

The EVM version of [repo-market](https://github.com/radiusxyz/repo-market) uses the Ethereum Vault Connector (EVC) to coordinate a draw. On Stellar, [`RepoRouter`](contracts/repo_router/src/lib.rs) coordinates the draw and schedules the final collateral checks. Two rules explain the call order.

- **No cross-contract reentry.** The [Soroban host](https://docs.rs/soroban-env-host/latest/src/soroban_env_host/host/frame.rs.html#1150-1181) rejects `A → B → A` while the first invocation of A is active, even if the second call only reads state. Once A returns, the same transaction can call it again.
- **One operation per smart contract transaction.** A [Stellar contract invocation](https://developers.stellar.org/docs/learn/fundamentals/transactions/operations-and-transactions) uses a single `InvokeHostFunction` operation. That operation can make many nested calls.

| Design choice | repo-market (EVM) | radius-stellar (Soroban) |
|---|---|---|
| Schedule a check | [`borrow`](https://github.com/radiusxyz/repo-market/blob/6acd39b2970518b07f6bade1cbc3ade40a59b0b7/src/market/modules/MarketBorrowing.sol#L51-L72) calls back into the active EVC to request a check. The market guards `borrow` itself with `nonReentrant`. | The router collects affected markets before and after the draw. Each vault call returns before the router asks a market to read that vault. |
| Combine actions | The EVC runs [`checkAccountStatus`](https://github.com/radiusxyz/repo-market/blob/6acd39b2970518b07f6bade1cbc3ade40a59b0b7/src/market/Market.sol#L186-L201) at the end of a call or batch. | `RepoRouter.open` bundles a draw into one invocation. For custom sequences, `RepoRouter.batch` accepts 1–16 supported actions. The router sets this limit. |
| Authorize a draw | The market borrows on behalf of the account identified by the EVC. | Both [`lock`](contracts/collateral_vault/src/lib.rs#L518-L529) and [`open_position`](contracts/repo_market/src/lib.rs#L225-L231) use `require_auth` to verify the configured router and the holder. |

## Architecture

The lender funds the lending vault. The borrower pledges assets in a separate collateral vault and draws cash through the router. The market tracks the debt and releases the pledge once a payer settles it in full at or after maturity.

[Lender view](#lender-view) · [Borrower view](#borrower-view) · [One draw, in call order](#one-draw-in-call-order)

![One repo market from creation to repayment. MarketFactory deploys RepoMarket and LendingVault together. RepoRouter coordinates the borrower’s collateral vault and the market. LendingVault pays the borrower directly.](assets/diagrams/architecture.svg)

**How to read the three maps**

| Arrow | Meaning | Direction |
|---|---|---|
| Solid blue | Contract call | Caller to the contract that executes the named function |
| Dashed purple | Contract deployment | Factory to the contract it creates |
| Solid green | Asset transfer | Sender to recipient of cash or collateral |

Each map spans several transactions. A green arrow from `LendingVault` to the borrower shows payment of the loan principal. It does not imply a callback into the borrower.

- **Markets.** An approved `MarketFactory` deploys a `RepoMarket` and a `LendingVault` together. The market tracks debt and maturity. The vault holds cash and issues shares. `MarketRegistry` records which factory created each pair.
- **Collateral.** `CollateralVaultFactory` deploys one vault per owner and collateral asset. A vault can lock separate portions of its shares for different markets.
- **Router.** `RepoRouter` can deposit collateral, lock shares, draw cash and check every affected position in one transaction. If any check fails, the entire transaction rolls back.
- **Config.** `ProtocolConfig` sets lending policies, collateral profiles and loan-to-value (LTV) limits by depth. The factory copies the applicable terms into each new market. Changing the defaults leaves existing terms in place.
- **Shared services.** `ParticipantRegistry` checks who may enter. `FixedPriceAdapter` values collateral. `NavOracle` supplies the net asset value (NAV) used to decide whether deposits and draws can proceed.

### Lender view

The lender interacts directly with [`LendingVault`](contracts/lending_vault/src/lib.rs) to fund the market and redeem shares. Only the market can instruct the vault to pay out a loan or settle a debt.

![The lender creates a market through MarketFactory and deposits cash into LendingVault. RepoMarket directs the vault to pay the borrower and collect repayment.](assets/diagrams/architecture-lender.svg)

- **Fund before maturity.** The designated lender uses `deposit` to specify cash or `mint` to specify the desired `rlVault` shares. The vault checks the share recipient and the NAV floor.
- **Recover cash.** Use `withdraw` for a cash amount or `redeem` for a share count. Idle cash can be withdrawn before maturity. Check `max_withdraw` or `max_redeem` first because outstanding loans can limit liquidity.

### Borrower view

The borrower holds collateral in a [`CollateralVault`](contracts/collateral_vault/src/lib.rs) and uses [`RepoRouter`](contracts/repo_router/src/lib.rs) to borrow against it. The vault tracks which `rcVAULT` shares are free and which are locked for each market.

![The borrower uses RepoRouter to pledge collateral and draw cash. Full repayment releases this market’s lock. A separate router withdrawal returns the collateral to the borrower.](assets/diagrams/architecture-borrower.svg)

- **Prepare and draw.** Reuse the vault for this owner and asset, or call `CollateralVaultFactory.deploy` once. `RepoRouter.open` can deposit assets, lock shares and draw cash in one transaction. Use `top_up` to add collateral without borrowing more.
- **Release the pledge.** At or after maturity, any payer can call `RepoMarket.repay` for the full debt. The market unlocks only its own allocation. The assets stay in the vault.
- **Recover collateral.** Use `RepoRouter.withdraw` for an asset amount or `RepoRouter.redeem` for a share count. Only free shares can be used. The router checks all affected markets before the exit commits.

### One draw, in call order

![RepoRouter.open locks collateral, opens the position, syncs the vault and checks affected markets. Each step returns before the next begins.](assets/diagrams/call-order.svg)

For a draw with new collateral, `CollateralVault.lock` has already returned when `RepoMarket.open_position` reads `CollateralVault.allocation`. After the market returns, the router syncs the vault and calls [`check_account_status`](contracts/repo_router/src/lib.rs#L88-L97) for each affected market. If any check fails, the lock, debt and cash transfer all roll back together.

## How a market works

![Market lifecycle](assets/diagrams/market-lifecycle.svg)

- **Create.** The lender authorizes `MarketFactory.create_market(request)`. The request can name a borrower. Otherwise, the first successful draw fixes the borrower for the life of the market.
- **Fund.** Only the designated lender can deposit cash into `LendingVault`. Each deposit issues `rlVault` shares to that lender.
- **Draw.** The borrower prepares a collateral vault and calls `RepoRouter.open`. The first draw must meet both the minimum principal and the minimum fraction of available cash. Later draws can reuse locked collateral or add more.
- **Accrue interest.** Each draw earns simple interest from its own draw time to maturity, using the market's ACT/360 or ACT/365 basis. `debtOf(account)` reports debt accrued so far. `position(account).due` gives the full amount due at maturity.
- **Repay.** At the exact maturity timestamp, deposits and draws close, interest stops and full repayment opens. Any payer can authorize `RepoMarket.repay(account, payer)`. Early and partial repayment are unsupported.
- **Exit.** Repayment clears the position and unlocks that market's collateral. The borrower can then withdraw the released assets. The lender can redeem vault shares for available cash, including interest net of protocol fees.

If the protocol fee transfer fails, the vault sets the fee aside and repayment still completes. Anyone can call `RepoMarket.collect_fees()` to retry payment to the original recipient.

### Market terms

The [creation request](crates/repo_types/src/lib.rs) has eleven fields. `MarketFactory.create_market` returns the market and lending vault addresses together.

| Fields | How to set them |
|---|---|
| `lender`, `designated_borrower` | Supply the lender address. Leave the borrower unset for an open first draw. |
| `asset`, `collateral`, `collateral_market` | Choose a listed cash SAC and collateral. For a base asset, leave the lower market unset. For lending shares, name their issuing market. |
| `maturity`, `apr` | Use a future Unix timestamp in seconds and a positive annual rate in basis points. Both must fit the configured limits. |
| `borrow_ltv`, `min_first_draw_bps` | Use 1–10,000 basis points. The borrow LTV must fit the limit for this asset and depth and stay below the LLTV. |
| `liquidation_ltv` | On a base market, set the fixed liquidation threshold in basis points. It must exceed `borrow_ltv`, and its sum with the collateral's liquidation discount must not exceed 10,000. On a re-pledge market, pass 0 to inherit the lower market's value. |
| `grace_period` | On a base market, set the seconds between maturity and the opening of liquidation for nonpayment, within the configured bounds. On a re-pledge market, pass 0 to inherit the lower market's value. |

`ProtocolConfig` supplies the lender priority period and the collateral's liquidation discount. A re-pledge market copies both from its lower market, so a collateral chain keeps one set of liquidation terms. `liquidation_opens_at()` returns maturity plus the grace period, and `public_liquidation_opens_at()` adds the lender priority period. Repayment still opens at maturity.

### Borrow limit and NAV

A draw succeeds only if the **debt due at maturity** is strictly below the borrow limit. The market keeps the price ratio through the comparison, with LTV in basis points.

```text
debt_due × 10,000 < quoted_collateral_value × borrow_ltv_bps
```

For example, the local adapter values 1,000 mock WTGXX at 1,000 mock USDC. At 92% LTV, the limit is 920 USDC. A 900 USDC draw at 6% APR for 30 days on ACT/360 owes 904.50 USDC at maturity and passes this check. A debt of exactly 920 USDC fails.

- **Valuation.** The default adapter converts listed base assets at 1:1 after adjusting for decimals. For pledged shares, the market adds available cash to the smaller of the lower market’s net accrued receivable and collateral value. It applies the vault’s virtual asset and share offsets before valuing the pledged fraction.
- **NAV floor.** Cash deposits, share mints and every draw require a positive NAV at or above the configured floor. A missing or stale feed blocks entry. The local deployment uses `LocalNav`. The Testnet console expects a compatible on-chain USD feed.
- **Source changes.** The owner can propose a source, wait for the configured delay, approve it and activate it. All markets using that `NavOracle` then read the new source while retaining their own floor.

## Vaults and shares

![Two funded positions. Ben lends to Alice in market 1 and pledges his lending shares to borrow from Cara in market 2.](assets/diagrams/vaults-and-shares.svg)

- **Collateral shares (`rcVAULT`).** The owner receives non-transferable shares for deposits. Locking shares allocates collateral to a market. Only free shares can be withdrawn or redeemed. A net shortfall burns free shares first. Only the excess reduces the value of pledged shares in proportion to their allocations.
- **Lending shares (`rlVault`).** A share represents a proportional claim on accounted cash plus accrued debt, less fees. Redemptions depend on available cash. An unpaid loan can leave the vault short of cash even when its shares have value.
- **Collateral chain.** The base market has depth 1. Ben can deposit his market 1 lending shares into his own collateral vault and pledge them in market 2. The next market must use the same lending asset, router and maturity, inherit the base NAV policy and set a strictly lower borrow LTV. The maximum depth is 3.

| Amount | Decimals | Example |
|---|---|---|
| Stellar asset | 7 | 1 USDC = `10000000` units |
| Lending shares | 13 | 1 `rlVault` = `10000000000000` units |
| Collateral shares | Underlying decimals + 6 | 13 for WTGXX, 19 for pledged `rlVault` |

Use `withdraw` to specify the amount of underlying assets to receive. Use `redeem` to specify the number of shares to burn.

## Eligibility and KYC

- **Lenders.** Any account authorized by the cash SAC can create a market without Radius KYC/KYB. Only that market's designated lender can fund its LendingVault. Receiving its shares as the lender requires the same cash authorization.
- **Borrowers.** The factory checks a designated borrower at creation. Each draw requires authorization from the base collateral SAC and a current KYC/KYB record in `PermissionAdapter`. This also applies when a lender uses shares as collateral in another market.
- **New openings.** `can_lend` and `can_borrow` both enforce the openings pause. The legacy `can_enter` retains the borrower checks.

![Borrower eligibility and the openings pause](assets/diagrams/eligibility.svg)

- **Issuer authorization.** The Stellar Asset Contract (SAC) exposes `authorized(participant)`. For a wallet holding an issuer-controlled asset, creating a trustline and obtaining the issuer's approval are separate steps.
- **Radius approval.** The designated updater records KYC approval for a participant and base SAC in `PermissionAdapter`. Both `is_address_whitelisted` and the compatibility method `is_approved` return false for missing, revoked or expired records.
- **Existing debt.** A pause or expired KYC record does not prevent collateral top-ups or repayment. The issuer's transfer restrictions still apply to any asset movement.

A wallet marked Approved in WisdomTree Connect does not establish either on-chain result by itself. See [PermissionAdapter](contracts/permission_adapter/README.md) for the read-only query and [the Sandbox checklist](https://github.com/radiusxyz/radius-stellar/issues/65) for integration progress.

## Liquidation

**Liquidation eligibility is evaluated per market.** After an issuer clawback, anyone can call `RepoRouter.sync_and_assess(holder, collateral)`. It syncs the vault, absorbs the shortfall with free collateral and checks all allocations if a loss remains. The SAC does not call the router automatically.

- `RepoMarket.liquidation_status(holder)` compares P2 with the current allocation value in cash units. The position crosses its LLTV when `P2 × 10,000 > collateral_value × liquidation_ltv`. Equality stays within the threshold. Outstanding debt with zero allocated collateral qualifies.
- A failed market evaluation returns an unavailable entry in the router report. Retry with `assess_vault` after prices recover or if the vault was already synced. An empty report from `sync_and_assess` means no new allocation loss triggered a check.
- The [two-market test](tests/integration/src/vault_connector/clawback.rs) covers separate thresholds, debt preservation and full collateral loss.

**Direct liquidation runs through the router.** The administrator can set a base collateral LLTV cap. The lender chooses a fixed threshold within that cap and the discount limit. New re-pledge markets must inherit the threshold and meet the current cap. Existing markets retain their terms.

1. Read `RepoMarket.position_health(holder)` for both limits and health factors. Use `RepoRouter.preview_liquidation(market, request)` to estimate payment and seizure.
2. The liquidator authorizes `RepoRouter.liquidate(market, request)` with a recipient, maximum cash, maximum shares and minimum collateral receipt. The router verifies the market and the market recalculates the quote. Margin breaches bypass lender priority. For nonpayment, the lender can act after the grace period and eligible third parties after the priority period.
3. Withdraw available lower-vault cash first. Cover the balance with current-market shares and cash. Transfer collateral only up to the allocation, release the remainder and close the position atomically. A failed fee transfer becomes a deferred fee.

An exhausted allocation still requires full payment. The legacy market entry points `liquidate` and `settle_exhausted` remain disabled. See the [local settlement tests and accounting examples](tests/integration/src/liquidation/README.md). These changes require a fresh deployment.

## Contracts

| Folder | Contents |
|---|---|
| [`market_factory`](contracts/market_factory/), [`market_registry`](contracts/market_registry/) | Market and lending vault deployment, factory approval and share provenance |
| [`repo_market`](contracts/repo_market/) | Borrower selection, debt, maturity, repayment and protocol fee collection |
| [`repo_router`](contracts/repo_router/) | Atomic draws, top-ups, collateral exits and batches of up to 16 actions |
| [`collateral_vault_factory`](contracts/collateral_vault_factory/), [`collateral_vault`](contracts/collateral_vault/) | Owner and asset lookup, custody, share accounting and market allocations |
| [`lending_vault`](contracts/lending_vault/) | Cash, loan receivables, lending shares, withdrawals and deferred fees |
| [`protocol_config`](contracts/protocol_config/) | Asset listings, day-count conventions, limits and fee policy |
| [`participant_registry`](contracts/participant_registry/), [`permission_adapter`](contracts/permission_adapter/) | Entry checks, issuer authorization and expiring KYC records |
| [`fixed_price_adapter`](contracts/fixed_price_adapter/) | Base asset and lending share valuation |
| [`nav_oracle`](contracts/nav_oracle/), [`price_feed_adapter`](contracts/price_feed_adapter/) | NAV source selection and SEP-40 USD feed validation |
| [`repo_types`](crates/repo_types/), [`integration_tests`](tests/integration/) | Shared types, contract clients, arithmetic and cross-contract tests |

The standard build produces 13 protocol WASMs and a separate [legacy price adapter](contracts/price_adapter/) for regression tests. The [local NAV contract](mocks/local_nav/) is built separately for standalone deployments.

New deployments support [restricted upgrades](docs/contract-upgrades.ko.md). Only `PermissionAdapter` and `NavOracle` can replace their code after at least 24 hours. Changes to shared adapters can affect existing markets. `MarketFactory` selects a versioned code pair for new markets. Existing markets and vaults keep their code.

## Keepers

Build [the Rust keeper binary](crates/keepers/README.md) with `cargo build --locked -p radius-keepers`. Run one of three commands per process. All start in read-only mode. Use `--execute` to allow Stellar CLI submissions and `--watch SECONDS` to repeat a scan.

| Command | Purpose | Network |
|---|---|---|
| `radius-keepers storage` | Check TTL, restore archived entries and extend storage | [Configured RPC and passphrase](config/maintenance/README.md) |
| `radius-keepers fee` | Retry deferred fees after the recipient regains authorization | Standalone |
| `radius-keepers liquidation` | Preview and settle eligible positions within configured limits | Standalone |

## Build and test

Install Rust through rustup, Stellar CLI 30.0.1, Make and Python 3. The console also requires Node.js 22.23.4 or newer and npm. The [toolchain file](rust-toolchain.toml) selects Rust 1.91.1 and the `wasm32v1-none` target.

```bash
git clone https://github.com/radiusxyz/radius-stellar.git
cd radius-stellar
```

Each contract has its own Cargo manifest. Fetch the test dependencies on a fresh checkout because the test runner uses Cargo's offline mode.

```bash
cargo fetch --locked --manifest-path tests/integration/Cargo.toml
make build
```

```bash
make test

# Optional console checks
npm ci
npm run console:test
```

`make test` rebuilds the WASMs, runs the local suites and writes `out/protocol-verification/protocol-validation.json` and the [implementation report](docs/protocol-implementation.ko.html). Open the HTML file locally to explore the contract map and call sequences. Run `make protocol-report` to regenerate it from the last results.

| Command | Checks |
|---|---|
| `make test-wasm` | End-to-end calls across compiled Soroban contracts |
| `make test-auth` | Required signatures and rejected authorization paths |
| `make test-accounting` | Principal, interest, cash, shares and collateral allocations |
| `make test-rollback` | State restoration when a transaction fails |
| `make test-properties` | Randomized vault operations and arithmetic invariants |

## Deploy

### Stellar Local

Use the [Stellar sandbox CLI](https://github.com/radiusxyz/repo-market-sandbox/tree/feat/stellar-sandbox) alongside this checkout. The default native runtime needs compatible Stellar Core and Stellar RPC binaries, Bash, `curl`, `jq` and `shasum`. The sandbox CLI uses Rust 1.94.1 or newer. See the [runtime guide](https://github.com/radiusxyz/repo-market-sandbox/blob/feat/stellar-sandbox/docs/stellar-sandbox.md#local) for native, Docker Quickstart and external nodes.

From the `radius-stellar` root, build the contracts and check the deployment tools. Skip the clone if the sibling checkout already contains the Stellar profiles.

```bash
make build
bash scripts/DEPLOY_LOCAL.sh --check
git clone --branch feat/stellar-sandbox https://github.com/radiusxyz/repo-market-sandbox.git ../repo-market-sandbox
cd ../repo-market-sandbox
cargo build --release
```

```bash
sb=./target/release/repo-market-sandbox
profile=profiles/stellar-local.yaml

"$sb" --profile "$profile" doctor
"$sb" --profile "$profile" start
"$sb" --profile "$profile" ready && "$sb" --profile "$profile" test all
"$sb" --profile "$profile" stop
```

The sandbox starts the node and calls [`DEPLOY_LOCAL.sh`](scripts/DEPLOY_LOCAL.sh). The script verifies the standalone network, funds development accounts, issues mock assets and applies lending, collateral and NAV policies. The local demo keys are publicly reproducible. Never fund them on a public network.

The native runtime keeps the v2 address book in `.sandbox/stellar-local/native/deployment/state.json` and the deployment journal in the adjacent `steps.json`. Run `start` again to resume an interrupted deployment. `stop` preserves the ledger and deployment files.

### Stellar Testnet with mock assets

[repo-market-sandbox](https://github.com/radiusxyz/repo-market-sandbox/blob/main/docs/stellar-testnet.md) deploys the contracts to Testnet with [`DEPLOY_TESTNET.sh`](scripts/DEPLOY_TESTNET.sh), keeps the public address book in git and serves the frontend on it. The deployer issues mock USDC, USDM1 and WTGXX, and the policies are those of the local deployment. From `repo-market-sandbox`:

```bash
profile=profiles/stellar-testnet.yaml

"$sb" --profile "$profile" deploy
"$sb" --profile "$profile" start --frontend
```

### Stellar Testnet assets

The [asset profile](config/assets/repo-wisdomtree-sandbox.json) lists each issuer and its Stellar Asset Contract (SAC). The frontend and the sandbox must resolve the same three contract IDs.

| Address book key | Role | Issuer source |
|---|---|---|
| `contracts.cash` | USDC lending | [Circle Testnet](https://developers.circle.com/stablecoins/usdc-contract-addresses) |
| `contracts.usdm1` | USDM1 lending | The frontend's `STELLAR_TESTNET_USDM1_ISSUER`. Publisher affiliation is unverified. |
| `contracts.collateral` | WTGXX collateral | [WisdomTree Connect Sandbox](https://docs.wisdomtreeconnect.com/smart-contracts/addresses?chain=stellar&env=sandbox) |

Run `node scripts/console/testnet-assets.mjs check` with the shared Testnet address book installed. It checks the two lending policies, factory registration, collateral routing and fixed 1:1 test quotes without submitting transactions.

**Market readiness.** Asset registration alone cannot enable borrowing. The deployment keeps `ready: false` until a verified WTGXX NAV policy is in place. Each participant also needs the relevant issuer authorization and Radius approval. See the [deployment procedure](scripts/README.md#stellar-testnet-assets).

### Testnet console

The console in [`apps/web`](apps/web/) signs and submits Stellar Testnet transactions using local test accounts. It deploys a separate RCASH/RCOLL environment. For the deployment that the frontend uses, see [Stellar Testnet with mock assets](#stellar-testnet-with-mock-assets).

From the `radius-stellar` root, prepare a **new** deployment directory and configuration file.

```bash
npm ci
npm run setup
make build
export CONSOLE_DIRECTORY="$PWD/out/console-current-v2"
export CONSOLE_BOOTSTRAP_CONFIG="$PWD/out/bootstrap.json"
mkdir -p "$CONSOLE_DIRECTORY"
cp -n scripts/console/bootstrap.example.json "$CONSOLE_BOOTSTRAP_CONFIG"
```

Edit `out/bootstrap.json` before running the next commands. Set `nav.feed` to a compatible Testnet feed contract and match `nav.feedAsset` and `nav.decimals` to that feed. Verify the USD base, freshness limit and floor. The example WTGXX symbol is a placeholder. Bootstrap rejects a missing feed address before submitting transactions.

Bootstrap funds test accounts through Friendbot, creates the mock assets and trustlines, deploys the contracts, sets test approvals and creates the first market. It writes the address book to `$CONSOLE_DIRECTORY/state.json`.

```bash
npm run console:bootstrap
npm run console
```

Open [the local console](http://127.0.0.1:4321). Keep `keys.json` private. Run one CLI or web process at a time against the same directory. To resume, keep the same keys, configuration, WASMs and deployment namespace. Older layouts with a maturity controller require a fresh deployment and updated bindings.

## Documentation

- [Interactive implementation status and transaction flows](docs/visualizations/radius-stellar-browser.html#status) (Korean, open locally)
- [Implementation report](docs/protocol-implementation.ko.html) · [Technical architecture](docs/repo-infra-on-stellar-technical-architecture.ko.html) · [Stellar asset concepts](docs/stellar-sac-concepts.ko.html) (Korean, open locally)
- [Vault authorization](docs/vault-authorization.md) · [Deployment and maintenance scripts](scripts/README.md)
- [Original design and processing flows](https://carpal-coin-287.notion.site/Stellar-v0-0-1-4210727039a6806084a8e902dfc6b1a8) · [Deployment walkthrough](https://app.notion.com/p/40f0727039a6812395fce0d9957973fb) · [Maturity and liquidation roadmap](https://github.com/radiusxyz/radius-stellar/issues/63)

## Dependencies

Soroban SDK 29.0.1, Stellar JavaScript SDK 16.x, [OpenZeppelin Stellar Contracts 0.8.0](vendor/openzeppelin/README.md) and [Pyth Lazer Stellar SDK 0.4.0](vendor/pyth/README.md). The vendored libraries document their local SDK compatibility changes.

## License

[Apache-2.0](LICENSE). Vendored code retains the [OpenZeppelin MIT license](vendor/openzeppelin/LICENSE) and the [Pyth Apache-2.0 license](vendor/pyth/LICENSE). The original Hello World example was based on [stellar/soroban-examples](https://github.com/stellar/soroban-examples).
