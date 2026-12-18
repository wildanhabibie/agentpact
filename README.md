# AGENTPACT

Programmable work agreements and milestone escrow for humans, freelancers,
developers, and autonomous AI agents — on Stellar Testnet.

> **TESTNET ONLY.** Every asset shown by this prototype is a testnet asset
> without monetary value. Nothing here is deployed to Stellar Mainnet.

## What it does

A task owner creates a funded work agreement with bounded milestones. Funds
are escrowed in a Soroban smart contract. The designated worker accepts,
submits a deliverable commitment (a digest of the actual artifact), and a
designated reviewer approves. Approval releases exactly that milestone's
payment from escrow to the worker, atomically, exactly once. Before worker
acceptance, the owner can cancel and reclaim the full escrow.

The contract — not the frontend — is the authoritative ledger for agreement
state, escrow balances, and authorized transitions.

Accounting invariant, enforced and tested after every transition:

```
funded == released + refunded + remaining,  remaining >= 0
```

## Status (honest)

- Verified: Stellar Hacks: Full Orbit rules (Indonesia eligible, no entry
  fee, AI assistance not prohibited, deadline 30 Dec 2026 03:00 WIB).
- Implemented: Soroban contract `contracts/agentpact` (create, fund, accept,
  submit evidence commitment, approve+release, cancel/refund, accounting
  views; v2 adds request_revision, raise/resolve dispute, deadlines,
  claim_expired), authorization enforced per role, duplicate payment rejected.
- Deployed and exercised on Stellar Testnet (18 Dec 2026). Contract ID:
  `CAXN26VWN4QZKCCTO3VRMJUHVL3OWD7ATF2A7JDPBBJ6ADWZ22WQOGAD`.
  A 100 testnet XLM agreement (milestones 20/50/30) completed with
  accounting `funded 1000000000 / released 1000000000 / refunded 0 /
  remaining 0` stroops, plus a funded-then-cancelled agreement refunded in
  full. Every transaction hash is in `evidence/testnet-run.json`.
- v2 hardening deployed and exercised on Stellar Testnet (18 Dec 2026).
  Contract ID: `CBCGMR2P46GGGACFHKZSRBUT6LYJ7W3XICJPUXPCOD7PEFIHAIQTWGX4`.
  Adds reviewer revision requests (evidence cleared, resubmit allowed),
  a bounded dispute resolver (release or refund exactly the disputed
  milestone, nothing else), submission deadlines (ledger time), and
  `claim_expired` so unsubmitted milestones refund after the deadline
  instead of locking escrow. Exercised live: revision loop, dispute
  release, dispute refund ending `Settled` at
  `150000000 / 100000000 / 50000000 / 0` stroops, and a deadline-expiry
  refund ending `Settled` at `30000000 / 0 / 30000000 / 0`.
  Evidence: `evidence/testnet-v2-run.json`, script
  `scripts/testnet-v2-demo.mjs`. Contract tests: 19 passed.
- Frontend dashboard (`frontend/`): read-only, TESTNET badge, live
  `get_agreement`/`get_accounting` reads from testnet RPC, milestone and
  accounting views, transaction evidence, local SHA-256 evidence
  verification, unauthorized actions disabled with reasons, mobile
  responsive, reduced-motion. Serve from repo root:
  `python3 -m http.server 8000`, open `http://localhost:8000/frontend/`.
- TypeScript SDK + CLI (`sdk/`, `cli/pact.mjs`): read-only
  `inspect`, `status`, `accounting`, `milestone`, `verify` against real
  testnet RPC, JSON output, no secret handling, no signing.
  Example: `node cli/pact.mjs inspect 0`.
- Not yet: delegated agent spending policies, wallet signing in the
  dashboard. These are future work, not claimed.

## Why Stellar

Soroban contracts give programmable escrow with explicit `require_auth`
authorization per participant, token transfers via the Stellar Asset
Contract interface, and a free public testnet with friendbot funding — so
judges can verify real contract IDs and transaction hashes at zero cost.

A deliverable digest proves a file matches the recorded commitment
("integrity verified"). It does not prove quality, authorship, or
originality; a human reviewer remains responsible for acceptance.

## Build and test

Prerequisites: Rust >= 1.91 with the `wasm32v1-none` target, Stellar CLI.

```bash
cargo test -p agentpact
stellar contract build --manifest-path contracts/agentpact/Cargo.toml
```

## Testnet demonstration

See `docs/testnet-demo.md` for the exact commands used to generate testnet
identities, fund them via friendbot, deploy, and run the full
create → fund → accept → submit → approve → release lifecycle, plus the
cancel/refund scenario. Secret keys are never committed; demo identities
are disposable testnet-only accounts.

## AI assistance disclosure

This project was built with substantial AI assistance (Muse Spark)
under human direction, during the hackathon submission period, as disclosed
for Stellar Hacks: Full Orbit.

## License

MIT. See `LICENSE`.
