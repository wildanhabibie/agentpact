# AGENTPACT architecture

TESTNET ONLY prototype for Stellar Hacks: Full Orbit.

## Contract as authoritative ledger

`contracts/agentpact` (Rust, soroban-sdk 30) owns agreement state, escrow
accounting, and every authorized transition. Frontends and SDKs only prepare
transactions and visualize state; they can never authorize a payment.

## Lifecycle

Agreement: `Created -> Funded -> Active -> Completed`, or
`Created|Funded -> Cancelled` (owner cancel before acceptance refunds the
full remaining escrow exactly once).

Milestone: `Pending -> Submitted -> Released`, or `-> Refunded` on cancel.

Approval and payment release are one atomic transaction. A released
milestone can never be paid again (`AlreadySettled` / invalid state).

## Authorization

Every state-changing function calls `require_auth` on the acting address and
checks it against the role recorded at creation:

- create/fund/cancel: owner only
- accept/submit: designated worker only, accept exactly once
- approve: designated reviewer only (worker cannot self-approve unless the
  agreement explicitly names them reviewer)

## Accounting

Integer smallest-unit amounts only. Invariant after every transition:
`funded == released + refunded + remaining`, `remaining >= 0`. Milestone
count is bounded (1..=10), amounts must be positive, totals use checked
addition. Funds move through the Stellar Asset Contract token interface;
the demonstration asset is native testnet XLM (no monetary value).

## Evidence commitments

Milestone submission stores a 32-byte digest of the deliverable artifact.
Matching a digest proves integrity of that exact artifact, not quality,
authorship, or originality. Human reviewer acceptance stays explicit.

## Storage

Agreements live in persistent storage; TTL is extended on every write so
funded agreements remain recoverable. Long-term archival/restoration policy
for production is future work and is not claimed solved.

## Known limitations (honest)

- No dispute resolver yet; cancellation is only pre-acceptance.
- No deadlines/timeouts yet.
- No delegated agent spending policy / smart-account extension yet.
- Not professionally audited. Testnet prototype only.
