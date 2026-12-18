# Testnet demonstration — exact commands

TESTNET ONLY. Disposable identities, friendbot-funded, no monetary value.

Toolchain used for the recorded run (18 Dec 2026):
Rust 1.100.1, Cargo 1.100.1, `wasm32v1-none` target, soroban-sdk 30.0.0,
Stellar CLI 30.1.0, Node 24, `@stellar/stellar-sdk` 17.x.
Testnet RPC `https://soroban-testnet.stellar.org` reported healthy;
native XLM Stellar Asset Contract on testnet:
`CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC`.

```bash
# 1. Identities (isolated, gitignored config dir)
stellar keys generate ap-owner    --config-dir .stellar-local --network testnet
stellar keys generate ap-worker   --config-dir .stellar-local --network testnet
stellar keys generate ap-reviewer --config-dir .stellar-local --network testnet
# fund each via the official friendbot:
curl "https://friendbot.stellar.org/?addr=<PUBLIC_ADDRESS>"

# 2. Contract tests + WASM build
cargo test -p agentpact
stellar contract build --manifest-path contracts/agentpact/Cargo.toml

# 3. Deploy + full lifecycle on Stellar Testnet
npm install
node scripts/testnet-demo.mjs
```

Note: in the recorded environment the Stellar CLI's own RPC client could
not connect through the egress proxy (`client error (Connect)`), while
curl/Node reached the same RPC fine. Deployment therefore used the
official JavaScript SDK against the same testnet RPC; the CLI was used for
identity generation and the WASM build. This is an environment networking
limitation, not a Stellar limitation.

The script uploads the WASM, creates the contract, then runs:
create agreement (100 testnet XLM, milestones 20/50/30) → fund escrow →
worker accept → submit evidence digest → reviewer approve/release ×3 →
independent `get_accounting` simulation → a second agreement that is
funded then cancelled pre-acceptance for a full refund.

Recorded evidence: `evidence/testnet-run.json` and
`evidence/deployment-manifest.json` (contract ID, every transaction hash,
ledgers, accounting, balances before/after). Verify any hash at
`https://horizon-testnet.stellar.org/transactions/<HASH>`.
