// AGENTPACT testnet demonstration — real Stellar Testnet transactions.
// Identities are disposable testnet-only accounts created with the Stellar
// CLI under .stellar-local/ (gitignored). Secrets are read locally via the
// CLI and never printed or written to evidence files.
import { execSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import {
  Address, BASE_FEE, Contract, Keypair, Networks, Operation,
  TransactionBuilder, nativeToScVal, rpc, scValToNative, xdr,
} from "@stellar/stellar-sdk";

const RPC_URL = "https://soroban-testnet.stellar.org";
const PASSPHRASE = Networks.TESTNET;
const NATIVE_ASSET = "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC";
const STELLAR_BIN = process.env.STELLAR_BIN || `${process.env.HOME}/workspace/tools/stellar/stellar`;
const CFG = new URL("../.stellar-local", import.meta.url).pathname;

const server = new rpc.Server(RPC_URL);
const evidence = { network: "testnet", rpc: RPC_URL, startedAt: new Date().toISOString(), steps: [] };

function keypair(name) {
  const secret = execSync(`${STELLAR_BIN} keys secret ${name} --config-dir ${CFG}`, { encoding: "utf8" }).trim();
  return Keypair.fromSecret(secret);
}
const owner = keypair("ap-owner");
const worker = keypair("ap-worker");
const reviewer = keypair("ap-reviewer");
evidence.addresses = { owner: owner.publicKey(), worker: worker.publicKey(), reviewer: reviewer.publicKey(), asset: NATIVE_ASSET };

async function horizonBalance(pub) {
  const r = await fetch(`https://horizon-testnet.stellar.org/accounts/${pub}`);
  const j = await r.json();
  return j.balances?.find((b) => b.asset_type === "native")?.balance ?? null;
}

async function send(label, signer, operation) {
  const account = await server.getAccount(signer.publicKey());
  const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: PASSPHRASE })
    .addOperation(operation).setTimeout(120).build();
  const prepared = await server.prepareTransaction(tx);
  prepared.sign(signer);
  const sent = await server.sendTransaction(prepared);
  if (sent.status === "ERROR") throw new Error(`${label} send error: ${JSON.stringify(sent)}`);
  let got = await server.getTransaction(sent.hash);
  for (let i = 0; i < 30 && got.status === "NOT_FOUND"; i++) {
    await new Promise((r) => setTimeout(r, 2000));
    got = await server.getTransaction(sent.hash);
  }
  if (got.status !== "SUCCESS") throw new Error(`${label} tx ${sent.hash} status ${got.status}`);
  const value = got.returnValue ? scValToNative(got.returnValue) : null;
  evidence.steps.push({ label, txHash: sent.hash, ledger: got.ledger, returnValue: typeof value === "bigint" ? value.toString() : (value instanceof Uint8Array ? Buffer.from(value).toString("hex") : value) });
  console.log(label, sent.hash, "ledger", got.ledger, value !== null ? `-> ${value}` : "");
  return { hash: sent.hash, value, raw: got };
}

const addr = (pub) => new Address(pub).toScVal();
const bytes32 = (buf) => xdr.ScVal.scvBytes(buf);
const i128vec = (arr) => xdr.ScVal.scvVec(arr.map((v) => nativeToScVal(v, { type: "i128" })));

async function invoke(label, signer, contractId, fn, args) {
  const contract = new Contract(contractId);
  return send(label, signer, contract.call(fn, ...args));
}

async function simulate(contractId, fn, args) {
  const account = await server.getAccount(owner.publicKey());
  const contract = new Contract(contractId);
  const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: PASSPHRASE })
    .addOperation(contract.call(fn, ...args)).setTimeout(60).build();
  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw new Error(`simulate ${fn}: ${sim.error}`);
  return scValToNative(sim.result.retval);
}

// --- deploy ---
const wasm = readFileSync(new URL("../target/wasm32v1-none/release/agentpact.wasm", import.meta.url));
evidence.wasmSha256 = createHash("sha256").update(wasm).digest("hex");
evidence.wasmBytes = wasm.length;
const upload = await send("upload-wasm", owner, Operation.uploadContractWasm({ wasm }));
const wasmHash = Buffer.from(evidence.wasmSha256, "hex");
const salt = randomBytes(32);
const created = await send("create-contract", owner, Operation.createCustomContract({
  address: new Address(owner.publicKey()), wasmHash, salt,
}));
const contractId = Address.fromScVal(created.raw.returnValue).toString();
evidence.contractId = contractId;
console.log("CONTRACT_ID", contractId);

// --- signature scenario: 100 testnet XLM, milestones 20/50/30 ---
const XLM = 10_000_000n;
const spec = { schema_version: 1, title: "AI-assisted documentation task", milestones: [20, 50, 30], asset: "native testnet XLM" };
const specHash = createHash("sha256").update(JSON.stringify(spec)).digest();
mkdirSync(new URL("../examples/sample-worker", import.meta.url), { recursive: true });
const deliverable = { task: spec.title, artifact: "structured documentation report", generatedBy: "deterministic sample worker (not a live AI model)", checks: ["schema-valid", "links-checked"] };
const deliverablePath = new URL("../examples/sample-worker/deliverable.json", import.meta.url);
writeFileSync(deliverablePath, JSON.stringify(deliverable, null, 2) + "\n");
const evidenceHash = createHash("sha256").update(readFileSync(deliverablePath)).digest();
evidence.specSha256 = specHash.toString("hex");
evidence.deliverableSha256 = evidenceHash.toString("hex");
evidence.balancesBefore = { owner: await horizonBalance(owner.publicKey()), worker: await horizonBalance(worker.publicKey()) };

const c = await invoke("agreement-create", owner, contractId, "create",
  [addr(owner.publicKey()), addr(worker.publicKey()), addr(reviewer.publicKey()), addr(NATIVE_ASSET), i128vec([20n * XLM, 50n * XLM, 30n * XLM]), bytes32(specHash)]);
const id = BigInt(c.value);
evidence.agreementId = id.toString();
await invoke("agreement-fund-escrow", owner, contractId, "fund", [addr(owner.publicKey()), nativeToScVal(id, { type: "u64" })]);
await invoke("agreement-accept", worker, contractId, "accept", [addr(worker.publicKey()), nativeToScVal(id, { type: "u64" })]);
for (let m = 0; m < 3; m++) {
  await invoke(`milestone-${m}-submit-evidence`, worker, contractId, "submit",
    [addr(worker.publicKey()), nativeToScVal(id, { type: "u64" }), nativeToScVal(m, { type: "u32" }), bytes32(evidenceHash)]);
  await invoke(`milestone-${m}-approve-release`, reviewer, contractId, "approve",
    [addr(reviewer.publicKey()), nativeToScVal(id, { type: "u64" }), nativeToScVal(m, { type: "u32" })]);
}
const accounting = await simulate(contractId, "get_accounting", [nativeToScVal(id, { type: "u64" })]);
evidence.accountingFinal = accounting.map((v) => v.toString());
const agreement = await simulate(contractId, "get_agreement", [nativeToScVal(id, { type: "u64" })]);
evidence.agreementStatusFinal = agreement.status;
console.log("ACCOUNTING funded/released/refunded/remaining (stroops):", evidence.accountingFinal.join("/"), "status", agreement.status);

// --- refund scenario: fund then cancel before acceptance ---
const c2 = await invoke("refund-agreement-create", owner, contractId, "create",
  [addr(owner.publicKey()), addr(worker.publicKey()), addr(reviewer.publicKey()), addr(NATIVE_ASSET), i128vec([10n * XLM]), bytes32(specHash)]);
const id2 = BigInt(c2.value);
evidence.refundAgreementId = id2.toString();
await invoke("refund-agreement-fund", owner, contractId, "fund", [addr(owner.publicKey()), nativeToScVal(id2, { type: "u64" })]);
await invoke("refund-agreement-cancel", owner, contractId, "cancel", [addr(owner.publicKey()), nativeToScVal(id2, { type: "u64" })]);
const acc2 = await simulate(contractId, "get_accounting", [nativeToScVal(id2, { type: "u64" })]);
evidence.refundAccountingFinal = acc2.map((v) => v.toString());
console.log("REFUND ACCOUNTING:", evidence.refundAccountingFinal.join("/"));

evidence.balancesAfter = { owner: await horizonBalance(owner.publicKey()), worker: await horizonBalance(worker.publicKey()) };
evidence.finishedAt = new Date().toISOString();
mkdirSync(new URL("../evidence", import.meta.url), { recursive: true });
writeFileSync(new URL("../evidence/testnet-run.json", import.meta.url), JSON.stringify(evidence, null, 2) + "\n");
writeFileSync(new URL("../evidence/deployment-manifest.json", import.meta.url), JSON.stringify({
  network: "Stellar Testnet", contractId, wasmSha256: evidence.wasmSha256, wasmBytes: evidence.wasmBytes,
  asset: NATIVE_ASSET, addresses: evidence.addresses, deployedAt: evidence.startedAt,
  note: "Testnet only. Assets have no monetary value. Redeploy with scripts/testnet-demo.mjs if testnet resets.",
}, null, 2) + "\n");
console.log("EVIDENCE WRITTEN");
