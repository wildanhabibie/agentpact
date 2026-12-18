#!/usr/bin/env node
/**
 * pact — AgentPact read-only CLI (Stellar / Soroban testnet).
 *
 * Read-only by design: there is deliberately NO sign/send/submit command.
 * Contract reads are unsigned RPC simulations (never submitted, move no
 * funds); `verify` only reads an existing transaction receipt. No secret
 * key is accepted or needed.
 *
 * Usage:
 *   node cli/pact.mjs inspect <agreementId>
 *   node cli/pact.mjs status <agreementId>
 *   node cli/pact.mjs accounting <agreementId>
 *   node cli/pact.mjs milestone <agreementId> <index>
 *   node cli/pact.mjs verify <txHash>
 *   node cli/pact.mjs --help
 *
 * Success prints JSON to stdout. Errors print JSON to stderr and exit 1.
 * `verify` also exits 1 when the transaction is not found or failed
 * (its JSON still goes to stdout, since the query itself succeeded).
 *
 * Env overrides: AGENTPACT_CONTRACT_ID, AGENTPACT_RPC_URL,
 * AGENTPACT_HORIZON_URL, AGENTPACT_SOURCE_ACCOUNT (public key only).
 */
import { AgentPactClient } from "../sdk/agentpact.ts";

const HELP = `pact — AgentPact read-only CLI (Stellar testnet)

Usage:
  node cli/pact.mjs inspect <agreementId>     Full agreement state (JSON)
  node cli/pact.mjs status <agreementId>      Agreement status only (JSON)
  node cli/pact.mjs accounting <agreementId>  Escrow accounting (JSON)
  node cli/pact.mjs milestone <id> <index>    One milestone (JSON)
  node cli/pact.mjs verify <txHash>           Verify a submitted tx receipt (JSON)
  node cli/pact.mjs --help                    This help

Read-only: no sign/send/submit command exists. Reads are unsigned RPC
simulations that are never submitted and move no funds; an unsigned or
simulated call is not a payment. No secret key is accepted or needed.

Env overrides: AGENTPACT_CONTRACT_ID, AGENTPACT_RPC_URL,
AGENTPACT_HORIZON_URL, AGENTPACT_SOURCE_ACCOUNT (public key only).
`;

function fail(code, message) {
  console.error(JSON.stringify({ error: { code, message } }, null, 2));
  process.exit(1);
}

const [command, ...args] = process.argv.slice(2);

if (!command || command === "--help" || command === "-h" || command === "help") {
  process.stdout.write(HELP);
  process.exit(command ? 0 : 1);
}

const client = new AgentPactClient({
  contractId: process.env.AGENTPACT_CONTRACT_ID || undefined,
  rpcUrl: process.env.AGENTPACT_RPC_URL || undefined,
  horizonUrl: process.env.AGENTPACT_HORIZON_URL || undefined,
  sourceAccount: process.env.AGENTPACT_SOURCE_ACCOUNT || undefined,
});

function needArgs(n, usage) {
  if (args.length !== n) fail("USAGE", `Usage: node cli/pact.mjs ${usage}`);
}

try {
  let result;
  switch (command) {
    case "inspect":
      needArgs(1, "inspect <agreementId>");
      result = await client.inspectAgreement(args[0]);
      break;
    case "status": {
      needArgs(1, "status <agreementId>");
      const a = await client.inspectAgreement(args[0]);
      result = {
        id: a.id,
        contractId: a.contractId,
        network: a.network,
        statusCode: a.statusCode,
        status: a.status,
      };
      break;
    }
    case "accounting":
      needArgs(1, "accounting <agreementId>");
      result = await client.getAccounting(args[0]);
      break;
    case "milestone":
      needArgs(2, "milestone <agreementId> <index>");
      result = await client.getMilestone(args[0], Number(args[1]));
      break;
    case "verify": {
      needArgs(1, "verify <txHash>");
      result = await client.verifyReceipt(args[0]);
      console.log(JSON.stringify(result, null, 2));
      process.exit(result.found && result.successful ? 0 : 1);
      break;
    }
    default:
      fail("UNKNOWN_COMMAND", `Unknown command: ${command}. Run with --help. (This CLI is read-only; there is no sign/send command.)`);
  }
  console.log(JSON.stringify(result, null, 2));
} catch (err) {
  fail(err?.code ?? "ERROR", err?.message ?? String(err));
}
