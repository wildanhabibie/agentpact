// AGENTPACT read-only testnet dashboard.
// Reads live contract state via Soroban RPC simulateTransaction (no signing,
// no keys). Falls back to recorded evidence, clearly labelled, if RPC fails.

const RPC_URL = "https://soroban-testnet.stellar.org";
const CONTRACT_ID = "CAXN26VWN4QZKCCTO3VRMJUHVL3OWD7ATF2A7JDPBBJ6ADWZ22WQOGAD";
const DELIVERABLE_SHA256 =
  "b2a06d492eead633894a998936e4ff848e7da8c56cc8c2895df260352221b679";
// Public simulation source only (owner address from evidence). Never signed with.
const SIM_SOURCE = "GCTWJV3L53NXENTWABG4KMZXJPTFONFDPYR2PTNFEKQUM7GPN7ZJYUAL";
const STROOPS_PER_XLM = 10_000_000n;

// Exact bytes of examples/sample-worker/deliverable.json (225 bytes, trailing \n).
const SAMPLE_DELIVERABLE = `{
  "task": "AI-assisted documentation task",
  "artifact": "structured documentation report",
  "generatedBy": "deterministic sample worker (not a live AI model)",
  "checks": [
    "schema-valid",
    "links-checked"
  ]
}
`;

// Recorded evidence (evidence/testnet-run.json, 2026-12-18) — fallback only.
const EVIDENCE = {
  addresses: {
    owner: "GCTWJV3L53NXENTWABG4KMZXJPTFONFDPYR2PTNFEKQUM7GPN7ZJYUAL",
    worker: "GDU2RAI6ALN53DUHVSQQOOOER2GK4ZZCG2OCBQ3SINPWVEJJVGBKPACM",
    reviewer: "GAHOOUYUHPS3GULJG4IMYIKHOZJXK6NLNVKRHJYXPHBRC4FMYQVLOJGU",
    asset: "CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC",
  },
  agreements: {
    0: {
      status: 3, total: 1000000000n,
      milestones: [20, 50, 30].map((x) => ({
        amount: BigInt(x) * STROOPS_PER_XLM, status: 2, evidence: DELIVERABLE_SHA256,
      })),
      accounting: [1000000000n, 1000000000n, 0n, 0n],
    },
    1: {
      status: 4, total: 100000000n,
      milestones: [{ amount: 100000000n, status: 3, evidence: null }],
      accounting: [100000000n, 0n, 100000000n, 0n],
    },
  },
  steps: [
    ["upload-wasm", 6315103, "27bdefa6f66b7dcf076dbdf795fd87287a6ddc1cb2040e4500826299576a6ef4"],
    ["create-contract", 6315104, "a2772b4b9dd794ea14887dc19eec4de3070469230fec2a156df5d45f0605e34e"],
    ["agreement-create", 6315105, "e82b3b4ef2eb083daf453cecca19fcd6179d5ebe8bc8927c8f301a34a278dd8f"],
    ["agreement-fund-escrow", 6315106, "98b9c172f0bd017375d07d624d2c1c9d45019c97d1390be442f6670010eb98d8"],
    ["agreement-accept", 6315107, "3cd59a059d9af20a762192a88863869522afd429dddc2792d5699307733d8a7b"],
    ["milestone-0-submit-evidence", 6315108, "ae63c0baed251f3c9a585fe43b9a2d3910cadba023c33cbbb98dc5af078272e6"],
    ["milestone-0-approve-release", 6315109, "83751c4e81e05d22fe011b06270c28c1254a9285093f518f52f179732fcf8f6f"],
    ["milestone-1-submit-evidence", 6315110, "01339d2abb07d90d6d368a4c23a9b795fb62e2b853bca472a3b37c2c048fe2be"],
    ["milestone-1-approve-release", 6315111, "e0c758933c65690017fed8dac8e26e78432bf7772c3aba9f5054d5824644fb77"],
    ["milestone-2-submit-evidence", 6315112, "7108fa24171803e5a15737aa89ced92219ca44f92b9fb5dbcc1d3cbf5d6f54c2"],
    ["milestone-2-approve-release", 6315113, "6ff88be340c6804afb54f0d258fb99126402cac15b38e188151a1334d8f37880"],
    ["refund-agreement-create", 6315114, "e322f7c668db6b1575ae09f82fc5fed235c0db5176ada175c028b47c974c5401"],
    ["refund-agreement-fund", 6315115, "00a9a458538452a1ef7bd55844baaf72661b37ca91e0db926c940a0c4e694062"],
    ["refund-agreement-cancel", 6315116, "6461efe989f378a0af080aa361e6dac768969b9313f2ed2acd15095e4d501979"],
  ],
};

const AGREEMENT_STATUS = ["CREATED", "FUNDED", "ACTIVE", "COMPLETED", "CANCELLED", "DISPUTED", "SETTLED"];
const MILESTONE_STATUS = ["PENDING", "SUBMITTED", "RELEASED", "REFUNDED", "REVISION_REQUESTED", "DISPUTED"];
let chainDigest = null; // evidence digest read from chain (agreement 0)

const $ = (s) => document.querySelector(s);
const trunc = (s, a = 8, b = 6) => (s && s.length > a + b + 1 ? `${s.slice(0, a)}…${s.slice(-b)}` : s ?? "—");
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

function fmtXlm(stroops) {
  const v = BigInt(stroops);
  const whole = v / STROOPS_PER_XLM;
  const frac = (v % STROOPS_PER_XLM).toString().padStart(7, "0").replace(/0+$/, "");
  return frac ? `${whole}.${frac}` : `${whole}`;
}
const toHex = (v) =>
  v == null ? null
  : typeof v === "string" ? v
  : [...v].map((b) => b.toString(16).padStart(2, "0")).join("");

function addrRow(label, addr) {
  return `<div><dt>${label}</dt><dd><code title="${esc(addr)}">${esc(trunc(addr))}</code>
    <button type="button" class="copy" data-copy="${esc(addr)}" aria-label="Copy ${label} address">Copy</button></dd></div>`;
}

function renderAgreement(id, agreement, accounting, sourceLabel) {
  const statusName = AGREEMENT_STATUS[Number(agreement.status)] ?? `STATUS ${agreement.status}`;
  const [funded, released, refunded, remaining] = accounting.map(BigInt);
  const invariantOk = funded === released + refunded + remaining;
  const rows = agreement.milestones.map((m, i) => {
    const ms = MILESTONE_STATUS[Number(m.status)] ?? `STATUS ${m.status}`;
    const ev = toHex(m.evidence);
    return `<tr><td>#${i}</td>
      <td class="num">${fmtXlm(m.amount)} XLM<br><small>${BigInt(m.amount).toLocaleString("en-US")} stroops</small></td>
      <td><span class="ms-status ${ms.toLowerCase()}">${ms}</span></td>
      <td>${ev ? `<code title="${esc(ev)}">${esc(trunc(ev, 10, 6))}</code>
        <button type="button" class="copy" data-copy="${esc(ev)}" aria-label="Copy milestone ${i} evidence digest">Copy</button>` : "— none submitted"}</td></tr>`;
  }).join("");
  const accRow = (label, v) =>
    `<tr><td>${label}</td><td class="num"><strong>${fmtXlm(v)} XLM</strong></td>
     <td class="num">${v.toLocaleString("en-US")} stroops</td></tr>`;
  $(`#agreement-${id} .card-body`).innerHTML = `
    <p><span class="status-pill ${statusName.toLowerCase()}">STATUS: ${statusName}</span>
       <span class="source-tag">${esc(sourceLabel)}</span></p>
    <dl class="addr-list">
      ${addrRow("Owner", agreement.owner)}
      ${addrRow("Worker", agreement.worker)}
      ${addrRow("Reviewer", agreement.reviewer)}
      ${addrRow("Asset", agreement.asset)}
    </dl>
    <p>Total escrow: <strong>${fmtXlm(agreement.total)} test XLM</strong>
       (${BigInt(agreement.total).toLocaleString("en-US")} stroops)</p>
    <div class="table-wrap"><table class="mini-table">
      <thead><tr><th>Milestone</th><th class="num">Amount</th><th>Status</th><th>Evidence digest (SHA-256)</th></tr></thead>
      <tbody>${rows}</tbody></table></div>
    <div class="accounting">
      <h4>Accounting — get_accounting(${id})</h4>
      <table class="mini-table"><tbody>
        ${accRow("Funded", funded)}${accRow("Released to worker", released)}
        ${accRow("Refunded to owner", refunded)}${accRow("Remaining in escrow", remaining)}
      </tbody></table>
      <p class="invariant ${invariantOk ? "ok" : "bad"}">
        ${invariantOk ? "✓ Invariant holds" : "✗ Invariant BROKEN"}:
        funded (${fmtXlm(funded)}) = released (${fmtXlm(released)}) + refunded (${fmtXlm(refunded)}) + remaining (${fmtXlm(remaining)}) XLM
      </p>
    </div>`;
}

function renderFallback(reason) {
  for (const id of [0, 1]) {
    const a = EVIDENCE.agreements[id];
    renderAgreement(id, { ...EVIDENCE.addresses, ...a }, a.accounting,
      "recorded evidence — NOT live");
  }
  chainDigest = DELIVERABLE_SHA256;
  $("#chain-digest").textContent = `${trunc(chainDigest, 10, 6)} (from evidence file, RPC unreachable)`;
  const bar = $("#live-status");
  bar.className = "live-status error";
  $("#live-status-text").textContent =
    "RPC unreachable — showing recorded evidence from 2026-12-18, not live chain state.";
  const err = $("#rpc-error");
  err.hidden = false;
  err.textContent = `Live read failed: ${reason}. The figures below come from evidence/testnet-run.json and are labelled “not live”. Check your connection, then use “Re-read chain state”.`;
}

async function simulate(server, account, fn, id) {
  const { Contract, TransactionBuilder, BASE_FEE, Networks, nativeToScVal, rpc, scValToNative } = window.StellarSdk;
  const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: Networks.TESTNET })
    .addOperation(new Contract(CONTRACT_ID).call(fn, nativeToScVal(BigInt(id), { type: "u64" })))
    .setTimeout(60).build();
  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw new Error(`${fn}(${id}): ${sim.error}`);
  return scValToNative(sim.result.retval);
}

async function loadLive() {
  const bar = $("#live-status"), err = $("#rpc-error");
  bar.className = "live-status loading";
  $("#live-status-text").textContent = "Loading live contract state from Stellar Testnet RPC…";
  err.hidden = true;
  try {
    if (!window.StellarSdk) throw new Error("Stellar SDK bundle failed to load (serve from repo root so ../node_modules resolves)");
    const server = new window.StellarSdk.rpc.Server(RPC_URL);
    const account = await server.getAccount(SIM_SOURCE);
    const [a0, acc0, a1, acc1] = await Promise.all([
      simulate(server, account, "get_agreement", 0),
      simulate(server, account, "get_accounting", 0),
      simulate(server, account, "get_agreement", 1),
      simulate(server, account, "get_accounting", 1),
    ]);
    const when = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
    renderAgreement(0, a0, acc0, `live from RPC · ${when}`);
    renderAgreement(1, a1, acc1, `live from RPC · ${when}`);
    chainDigest = toHex(a0.milestones?.[0]?.evidence);
    $("#chain-digest").textContent = chainDigest ? trunc(chainDigest, 10, 6) : "none on chain";
    bar.className = "live-status live";
    $("#live-status-text").textContent =
      `Live: agreement #0 ${AGREEMENT_STATUS[Number(a0.status)]}, agreement #1 ${AGREEMENT_STATUS[Number(a1.status)]} — read from ${RPC_URL} at ${when}.`;
  } catch (e) {
    renderFallback(e?.message ?? String(e));
  }
}

// --- transaction evidence table ---
$("#tx-table tbody").innerHTML = EVIDENCE.steps.map(([label, ledger, hash]) => `
  <tr><td>${esc(label)}</td><td>${ledger.toLocaleString("en-US")}</td>
  <td><code title="${hash}">${trunc(hash, 12, 8)}</code>
      <button type="button" class="copy" data-copy="${hash}" aria-label="Copy ${esc(label)} transaction hash">Copy</button></td>
  <td><a href="https://stellar.expert/explorer/testnet/tx/${hash}" target="_blank" rel="noopener">stellar.expert ↗</a></td></tr>`).join("");

// --- copy buttons (event delegation, covers re-rendered cards) ---
document.addEventListener("click", async (e) => {
  const btn = e.target.closest("[data-copy]");
  if (!btn) return;
  try {
    await navigator.clipboard.writeText(btn.dataset.copy);
    const old = btn.textContent;
    btn.textContent = "Copied ✓";
    setTimeout(() => { btn.textContent = old; }, 1600);
  } catch { btn.textContent = "Copy failed"; }
});

// --- evidence verification ---
async function sha256Hex(bytes) {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

async function verify(bytes, sourceName) {
  const hash = await sha256Hex(bytes);
  const matchEvidence = hash === DELIVERABLE_SHA256;
  const matchChain = chainDigest ? hash === chainDigest : null;
  const match = matchEvidence && matchChain !== false;
  $("#verify-result").innerHTML = `
    <p class="verdict ${match ? "match" : "mismatch"}">${match ? "✓ MATCH" : "✗ MISMATCH"}</p>
    <p>${match
      ? "These exact bytes are the deliverable the worker committed on chain. Integrity verified — the artifact was not altered after submission. (Quality remains the reviewer's judgement.)"
      : "These bytes differ from the committed deliverable. Even one changed character or newline produces a different digest — check for copy/paste whitespace, or a genuinely different artifact."}</p>
    <dl class="digest-list">
      <div><dt>Computed SHA-256 (${esc(sourceName)}, ${bytes.length} bytes)</dt><dd><code>${hash}</code></dd></div>
      <div><dt>Expected (evidence file)</dt><dd><code>${DELIVERABLE_SHA256}</code> — ${matchEvidence ? "✓ match" : "✗ differs"}</dd></div>
      <div><dt>On chain (agreement #0 milestone evidence)</dt>
        <dd>${chainDigest ? `<code>${chainDigest}</code> — ${matchChain ? "✓ match" : "✗ differs"}` : "not loaded yet"}</dd></div>
    </dl>`;
}

$("#verify-btn").addEventListener("click", async () => {
  const file = $("#file-input").files?.[0];
  if (file) return verify(new Uint8Array(await file.arrayBuffer()), file.name);
  const text = $("#text-input").value;
  if (text) return verify(new TextEncoder().encode(text), "pasted text");
  $("#verify-result").innerHTML =
    `<p class="verdict mismatch">Nothing to verify</p><p>Choose a file, paste text, or load the sample deliverable first.</p>`;
});
$("#sample-btn").addEventListener("click", async () => {
  $("#text-input").value = SAMPLE_DELIVERABLE;
  $("#file-input").value = "";
  await verify(new TextEncoder().encode(SAMPLE_DELIVERABLE), "sample deliverable");
});
$("#refresh").addEventListener("click", loadLive);

loadLive();
