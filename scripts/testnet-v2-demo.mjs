// AGENTPACT v2 testnet demonstration — revision, dispute, deadline expiry.
// Real Stellar Testnet transactions, disposable identities in .stellar-local/
// (gitignored). Secrets are read locally via the Stellar CLI, never printed.
import { execSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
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
const evidence = { network: "testnet", version: 2, rpc: RPC_URL, startedAt: new Date().toISOString(), steps: [] };

function keypair(name) {
  const secret = execSync(`${STELLAR_BIN} keys secret ${name} --config-dir ${CFG}`, { encoding: "utf8" }).trim();
  return Keypair.fromSecret(secret);
}
const owner = keypair("ap-owner"), worker = keypair("ap-worker");
const reviewer = keypair("ap-reviewer"), resolver = keypair("ap-resolver");
evidence.addresses = { owner: owner.publicKey(), worker: worker.publicKey(), reviewer: reviewer.publicKey(), resolver: resolver.publicKey(), asset: NATIVE_ASSET };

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
  evidence.steps.push({ label, txHash: sent.hash, ledger: got.ledger, returnValue: typeof value === "bigint" ? value.toString() : value });
  console.log(label, sent.hash, "ledger", got.ledger);
  return { hash: sent.hash, value, raw: got };
}
const addr = (pub) => new Address(pub).toScVal();
const bytes32 = (buf) => xdr.ScVal.scvBytes(buf);
const i128vec = (arr) => xdr.ScVal.scvVec(arr.map((v) => nativeToScVal(v, { type: "i128" })));
const u64 = (v) => nativeToScVal(v, { type: "u64" });
const u32 = (v) => nativeToScVal(v, { type: "u32" });
const bool = (v) => nativeToScVal(v, { type: "bool" });
async function invoke(label, signer, contractId, fn, args) {
  return send(label, signer, new Contract(contractId).call(fn, ...args));
}
async function simulate(contractId, fn, args) {
  const account = await server.getAccount(owner.publicKey());
  const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: PASSPHRASE })
    .addOperation(new Contract(contractId).call(fn, ...args)).setTimeout(60).build();
  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw new Error(`simulate ${fn}: ${sim.error}`);
  return scValToNative(sim.result.retval);
}

// --- deploy v2 ---
const wasm = readFileSync(new URL("../target/wasm32v1-none/release/agentpact.wasm", import.meta.url));
evidence.wasmSha256 = createHash("sha256").update(wasm).digest("hex");
evidence.wasmBytes = wasm.length;
await send("upload-wasm-v2", owner, Operation.uploadContractWasm({ wasm }));
const created = await send("create-contract-v2", owner, Operation.createCustomContract({
  address: new Address(owner.publicKey()), wasmHash: Buffer.from(evidence.wasmSha256, "hex"), salt: randomBytes(32),
}));
const contractId = Address.fromScVal(created.raw.returnValue).toString();
evidence.contractId = contractId;
console.log("CONTRACT_ID_V2", contractId);

const XLM = 10_000_000n;
const specHash = createHash("sha256").update(JSON.stringify({ schema_version: 2, title: "Revision and dispute demonstration" })).digest();
const evHash = createHash("sha256").update(readFileSync(new URL("../examples/sample-worker/deliverable.json", import.meta.url))).digest();
const now = Math.floor(Date.now() / 1000);

// --- agreement A: revision -> approve, dispute -> release, dispute -> refund ---
const a = await invoke("a-create", owner, contractId, "create",
  [addr(owner.publicKey()), addr(worker.publicKey()), addr(reviewer.publicKey()), addr(NATIVE_ASSET),
   i128vec([5n * XLM, 5n * XLM, 5n * XLM]), bytes32(specHash), addr(resolver.publicKey()), u64(BigInt(now + 3600))]);
const idA = BigInt(a.value);
await invoke("a-fund", owner, contractId, "fund", [addr(owner.publicKey()), u64(idA)]);
await invoke("a-accept", worker, contractId, "accept", [addr(worker.publicKey()), u64(idA)]);
await invoke("a-m0-submit", worker, contractId, "submit", [addr(worker.publicKey()), u64(idA), u32(0), bytes32(evHash)]);
await invoke("a-m0-request-revision", reviewer, contractId, "request_revision", [addr(reviewer.publicKey()), u64(idA), u32(0)]);
await invoke("a-m0-resubmit", worker, contractId, "submit", [addr(worker.publicKey()), u64(idA), u32(0), bytes32(evHash)]);
await invoke("a-m0-approve-release", reviewer, contractId, "approve", [addr(reviewer.publicKey()), u64(idA), u32(0)]);
await invoke("a-m1-submit", worker, contractId, "submit", [addr(worker.publicKey()), u64(idA), u32(1), bytes32(evHash)]);
await invoke("a-m1-raise-dispute", worker, contractId, "raise_dispute", [addr(worker.publicKey()), u64(idA), u32(1)]);
await invoke("a-m1-resolve-release", resolver, contractId, "resolve_dispute", [addr(resolver.publicKey()), u64(idA), u32(1), bool(true)]);
await invoke("a-m2-submit", worker, contractId, "submit", [addr(worker.publicKey()), u64(idA), u32(2), bytes32(evHash)]);
await invoke("a-m2-raise-dispute", owner, contractId, "raise_dispute", [addr(owner.publicKey()), u64(idA), u32(2)]);
await invoke("a-m2-resolve-refund", resolver, contractId, "resolve_dispute", [addr(resolver.publicKey()), u64(idA), u32(2), bool(false)]);
evidence.agreementA = { id: idA.toString(), accounting: (await simulate(contractId, "get_accounting", [u64(idA)])).map(String),
  status: (await simulate(contractId, "get_agreement", [u64(idA)])).status };
console.log("A accounting", evidence.agreementA.accounting.join("/"), "status", evidence.agreementA.status);

// --- agreement B: deadline passes with milestone pending -> claim_expired ---
const deadlineB = Math.floor(Date.now() / 1000) + 25;
const b = await invoke("b-create-deadline", owner, contractId, "create",
  [addr(owner.publicKey()), addr(worker.publicKey()), addr(reviewer.publicKey()), addr(NATIVE_ASSET),
   i128vec([3n * XLM]), bytes32(specHash), addr(resolver.publicKey()), u64(BigInt(deadlineB))]);
const idB = BigInt(b.value);
await invoke("b-fund", owner, contractId, "fund", [addr(owner.publicKey()), u64(idB)]);
await invoke("b-accept", worker, contractId, "accept", [addr(worker.publicKey()), u64(idB)]);
const waitMs = Math.max(0, (deadlineB + 8) * 1000 - Date.now());
console.log("waiting for deadline, ms", waitMs);
await new Promise((r) => setTimeout(r, waitMs));
await invoke("b-claim-expired", owner, contractId, "claim_expired", [addr(owner.publicKey()), u64(idB), u32(0)]);
evidence.agreementB = { id: idB.toString(), deadline: deadlineB, accounting: (await simulate(contractId, "get_accounting", [u64(idB)])).map(String),
  status: (await simulate(contractId, "get_agreement", [u64(idB)])).status };
console.log("B accounting", evidence.agreementB.accounting.join("/"), "status", evidence.agreementB.status);

evidence.finishedAt = new Date().toISOString();
writeFileSync(new URL("../evidence/testnet-v2-run.json", import.meta.url), JSON.stringify(evidence, null, 2) + "\n");
console.log("EVIDENCE V2 WRITTEN");
