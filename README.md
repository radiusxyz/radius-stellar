# radius-stellar
Stellar integration PoC for Radius, including Soroban contracts, TypeScript bindings, and an Astro frontend.


## Run locally

Node.js >=22.23.4 is required by the frontend.

```sh
npm run setup
npm run build:client
npm run dev
```

Open the URL printed by Astro. The page calls the configured Stellar Testnet
contract and displays `Hello Devs!`. Internet access and a live contract are required.
To build the static frontend, run `npm run build:web`.

## Layout

- `apps/web/`: Astro frontend
- `packages/hello_world/`: generated TypeScript client
- `hello_world/`, `increment/`, and other example folders: Soroban Rust examples
- `workspace/`: multi-contract Rust workspace example

Rust examples are built independently with `stellar contract build` in their
respective directories. Frontend startup does not deploy contracts.

## Upstream examples

This repository includes examples copied from `stellar/soroban-examples`.
See [the original guide](SOROBAN_EXAMPLES.md) and [LICENSE](LICENSE).
Upstream copyright and license notices are preserved. These are educational
examples, not audited production contracts.
