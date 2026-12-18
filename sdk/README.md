# AgentPact SDK + CLI (read-only, Stellar testnet)

Query client for the AgentPact milestone-escrow contract on Soroban testnet:

- Contract: `CAXN26VWN4QZKCCTO3VRMJUHVL3OWD7ATF2A7JDPBBJ6ADWZ22WQOGAD`
- RPC: `https://soroban-testnet.stellar.org`
- Horizon fallback: `https://horizon-testnet.stellar.org`

## Read-only boundary (important)

- **No secret keys.** Nothing in `sdk/` or `cli/` accepts, stores, or needs a
  secret key, seed, or signer. The only account used is a *public* account
  (default: the owner address from `evidence/testnet-run.json`) as the source
  of the simulation envelope.
- **Nothing is signed or submitted.** Contract reads run through RPC
  `simulateTransaction` on an unsigned envelope that is never sent.
  **An unsigned or simulated call is not a payment** — it cannot move funds,
  fund escrow, release a milestone, or change any state.
- **No sign/send command exists** in the CLI, by design. Write operations
  (create/fund/accept/submit/approve/cancel) are out of scope here.
- `verifyReceipt` / `verify` only reads the receipt of a transaction that was
  already submitted by someone else.

## Requirements

- Node.js >= 22.18 (developed/tested on Node 24). `sdk/agentpact.ts` uses
  erasable TypeScript syntax only, so Node's built-in type stripping runs it
  directly — no build step, no `tsc`, no extra install.
- `@stellar/stellar-sdk` v17, already present in the repo root
  `node_modules` (resolved upward from `sdk/` and `cli/`).

## SDK API

```ts
import { AgentPactClient } from "./sdk/agentpact.ts";

const client = new AgentPactClient();
// optional overrides: { contractId, rpcUrl, horizonUrl, sourceAccount, networkPassphrase }

const agreement  = await client.inspectAgreement(0);   // get_agreement simulation
const accounting = await client.getAccounting(0);      // get_accounting simulation
const milestone  = await client.getMilestone(0, 1);    // one milestone of agreement 0
const receipt    = await client.verifyReceipt("98b9c172f0bd017375d07d624d2c1c9d45019c97d1390be442f6670010eb98d8");
```

All return values are plain JSON-serializable objects: `bigint` amounts become
stroop strings, byte arrays become hex, addresses become strkeys. Every amount
is given both in stroops and XLM (1 XLM = 10^7 stroops), and status codes come
with human labels.

| Method | Returns |
| --- | --- |
| `inspectAgreement(id)` | owner/worker/reviewer/asset, `specHash` (hex), total/funded/released/refunded (stroops + XLM), `statusCode` + `status`, `milestones[]` (amount, status, evidence hex or `null`) |
| `getAccounting(id)` | funded/released/refunded/remaining (stroops + XLM) and `invariantHolds` (`funded == released + refunded + remaining`) |
| `getMilestone(id, index)` | one milestone; throws `AgentPactError` code `MILESTONE_NOT_FOUND` if out of range |
| `verifyReceipt(txHash)` | `found`, `successful`, `status`, `source` (`soroban-rpc`, falling back to `horizon-testnet` on NOT_FOUND), `ledger`, `createdAt`, `returnValue` |

Status labels — agreement: `0 Created, 1 Funded, 2 Active, 3 Completed,
4 Cancelled`; milestone: `0 Pending, 1 Submitted, 2 Released, 3 Refunded`.
Helpers `stroopsToXlm()` and `toJsonSafe()` are also exported. Errors throw
`AgentPactError` with a machine-readable `code` (`INVALID_ID`,
`INVALID_TX_HASH`, `SIMULATION_FAILED`, `MILESTONE_NOT_FOUND`, ...).

Example (real testnet output, agreement 0):

```json
{
  "id": "0",
  "statusCode": 3,
  "status": "Completed",
  "totalStroops": "1000000000",
  "totalXlm": "100",
  "releasedStroops": "1000000000",
  "refundedStroops": "0",
  "milestones": [
    { "index": 0, "amountXlm": "20", "status": "Released" },
    { "index": 1, "amountXlm": "50", "status": "Released" },
    { "index": 2, "amountXlm": "30", "status": "Released" }
  ]
}
```

## CLI

```bash
node cli/pact.mjs inspect <agreementId>     # full agreement state
node cli/pact.mjs status <agreementId>      # status only
node cli/pact.mjs accounting <agreementId>  # escrow accounting
node cli/pact.mjs milestone <id> <index>    # one milestone
node cli/pact.mjs verify <txHash>           # verify a submitted tx receipt
node cli/pact.mjs --help
```

- Success: JSON on **stdout**, exit code `0`.
- Errors: JSON `{"error":{"code": "...", "message": "..."}}` on **stderr**,
  exit code `1`. `verify` exits `1` (JSON still on stdout) when the
  transaction is not found or failed.
- Env overrides: `AGENTPACT_CONTRACT_ID`, `AGENTPACT_RPC_URL`,
  `AGENTPACT_HORIZON_URL`, `AGENTPACT_SOURCE_ACCOUNT` (public key only).

## Evidence

`sdk/evidence-cli-output.json` contains verbatim output of real runs against
testnet: `inspect 0` (Completed, 100 XLM released across 3 milestones),
`status 1` (Cancelled), `accounting 0`
(`1000000000 / 1000000000 / 0 / 0` stroops), `accounting 1` (10 XLM funded,
fully refunded), `inspect 1`, `milestone 0 1`, and `verify` of the fund
transaction `98b9c172…98d8` (SUCCESS, ledger 6315106, via Soroban RPC).
