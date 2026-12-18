/**
 * AgentPact read-only SDK (Stellar / Soroban testnet).
 *
 * READ-ONLY BY DESIGN:
 * - No secret keys are accepted, stored, or needed anywhere in this file.
 * - Nothing is signed and nothing is sent to the network as a transaction.
 * - Contract reads use RPC `simulateTransaction` with a public source
 *   account only to build the (unsigned, never submitted) simulation
 *   envelope. A simulated/unsigned call is NOT a payment and moves no funds.
 * - `verifyReceipt` only reads an already-submitted transaction by hash.
 *
 * Runs on Node >= 22.18 / 24 via built-in TypeScript type stripping
 * (erasable syntax only: no enums, namespaces, or parameter properties).
 * The sole dependency is `@stellar/stellar-sdk` (already in the repo root).
 */
import {
  BASE_FEE,
  Contract,
  Networks,
  TransactionBuilder,
  nativeToScVal,
  rpc,
  scValToNative,
} from "@stellar/stellar-sdk";

export const DEFAULT_CONTRACT_ID =
  "CAXN26VWN4QZKCCTO3VRMJUHVL3OWD7ATF2A7JDPBBJ6ADWZ22WQOGAD";
export const DEFAULT_RPC_URL = "https://soroban-testnet.stellar.org";
export const DEFAULT_HORIZON_URL = "https://horizon-testnet.stellar.org";
/** Public owner account from evidence/testnet-run.json; simulation source only. */
export const DEFAULT_SOURCE_ACCOUNT =
  "GCTWJV3L53NXENTWABG4KMZXJPTFONFDPYR2PTNFEKQUM7GPN7ZJYUAL";

/** Agreement status codes, mirroring ST_* constants in the contract. */
export const AGREEMENT_STATUS_LABELS: Record<number, string> = {
  0: "Created",
  1: "Funded",
  2: "Active",
  3: "Completed",
  4: "Cancelled",
  5: "Disputed",
  6: "Settled",
};

/** Milestone status codes, mirroring MS_* constants in the contract. */
export const MILESTONE_STATUS_LABELS: Record<number, string> = {
  0: "Pending",
  1: "Submitted",
  2: "Released",
  3: "Refunded",
  4: "RevisionRequested",
  5: "Disputed",
};

export interface AgentPactClientOptions {
  contractId?: string;
  rpcUrl?: string;
  horizonUrl?: string;
  /** Public account used only as the simulation envelope source. No secret. */
  sourceAccount?: string;
  networkPassphrase?: string;
}

export interface MilestoneView {
  index: number;
  amountStroops: string;
  amountXlm: string;
  statusCode: number;
  status: string;
  /** Hex-encoded 32-byte evidence digest, or null if not submitted. */
  evidence: string | null;
}

export interface AgreementView {
  id: string;
  contractId: string;
  network: string;
  owner: string;
  worker: string;
  reviewer: string;
  resolver: string | null;
  deadline: string | null;
  asset: string;
  specHash: string;
  totalStroops: string;
  totalXlm: string;
  fundedStroops: string;
  fundedXlm: string;
  releasedStroops: string;
  releasedXlm: string;
  refundedStroops: string;
  refundedXlm: string;
  statusCode: number;
  status: string;
  milestones: MilestoneView[];
}

export interface AccountingView {
  id: string;
  contractId: string;
  network: string;
  fundedStroops: string;
  fundedXlm: string;
  releasedStroops: string;
  releasedXlm: string;
  refundedStroops: string;
  refundedXlm: string;
  remainingStroops: string;
  remainingXlm: string;
  /** funded === released + refunded + remaining, remaining >= 0 */
  invariantHolds: boolean;
}

export interface ReceiptView {
  txHash: string;
  found: boolean;
  successful: boolean | null;
  status: string;
  source: "soroban-rpc" | "horizon-testnet" | null;
  ledger: number | null;
  createdAt: string | number | null;
  applicationOrder?: number;
  feeBump?: boolean;
  returnValue?: unknown;
  sourceAccount?: string;
  feeChargedStroops?: string;
  operationCount?: number;
}

export class AgentPactError extends Error {
  code: string;
  constructor(code: string, message: string) {
    super(message);
    this.name = "AgentPactError";
    this.code = code;
  }
}

/** Convert stroops (1 XLM = 10^7 stroops) to a trimmed XLM decimal string. */
export function stroopsToXlm(stroops: bigint | string | number): string {
  const v = BigInt(stroops);
  const sign = v < 0n ? "-" : "";
  const abs = v < 0n ? -v : v;
  const whole = abs / 10_000_000n;
  const frac = (abs % 10_000_000n).toString().padStart(7, "0").replace(/0+$/, "");
  return frac ? `${sign}${whole}.${frac}` : `${sign}${whole}`;
}

/** Make any scValToNative result JSON-serializable: bigint->string, bytes->hex, Address->strkey. */
export function toJsonSafe(value: unknown): unknown {
  if (typeof value === "bigint") return value.toString();
  if (value instanceof Uint8Array) {
    return Array.from(value, (b) => b.toString(16).padStart(2, "0")).join("");
  }
  if (Array.isArray(value)) return value.map(toJsonSafe);
  if (value !== null && typeof value === "object") {
    // Stellar Address objects stringify to their strkey (G.../C...).
    const ctor = (value as { constructor?: { name?: string } }).constructor?.name;
    if (ctor === "Address") return String(value);
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value as Record<string, unknown>)) {
      out[k] = toJsonSafe(v);
    }
    return out;
  }
  return value;
}

function parseId(id: string | number | bigint): bigint {
  try {
    const v = BigInt(id);
    if (v < 0n) throw new Error("negative");
    return v;
  } catch {
    throw new AgentPactError("INVALID_ID", `Agreement id must be a non-negative integer, got: ${String(id)}`);
  }
}

export class AgentPactClient {
  readonly contractId: string;
  readonly rpcUrl: string;
  readonly horizonUrl: string;
  readonly sourceAccount: string;
  readonly networkPassphrase: string;
  private readonly server: rpc.Server;

  constructor(options: AgentPactClientOptions = {}) {
    this.contractId = options.contractId ?? DEFAULT_CONTRACT_ID;
    this.rpcUrl = options.rpcUrl ?? DEFAULT_RPC_URL;
    this.horizonUrl = (options.horizonUrl ?? DEFAULT_HORIZON_URL).replace(/\/$/, "");
    this.sourceAccount = options.sourceAccount ?? DEFAULT_SOURCE_ACCOUNT;
    this.networkPassphrase = options.networkPassphrase ?? Networks.TESTNET;
    this.server = new rpc.Server(this.rpcUrl);
  }

  /**
   * Simulate a read-only contract call. The envelope is unsigned and is
   * never submitted; simulation cannot move funds or change state.
   */
  private async simulate(method: string, args: unknown[]): Promise<unknown> {
    const account = await this.server.getAccount(this.sourceAccount);
    const contract = new Contract(this.contractId);
    const tx = new TransactionBuilder(account, {
      fee: BASE_FEE,
      networkPassphrase: this.networkPassphrase,
    })
      .addOperation(contract.call(method, ...(args as never[])))
      .setTimeout(30)
      .build();
    const sim = await this.server.simulateTransaction(tx);
    if (rpc.Api.isSimulationError(sim)) {
      throw new AgentPactError(
        "SIMULATION_FAILED",
        `${method} simulation failed: ${sim.error}`,
      );
    }
    if (!sim.result) {
      throw new AgentPactError("SIMULATION_FAILED", `${method} simulation returned no result`);
    }
    return scValToNative(sim.result.retval);
  }

  /** Full agreement state via `get_agreement` simulation. */
  async inspectAgreement(id: string | number | bigint): Promise<AgreementView> {
    const agreementId = parseId(id);
    const raw = toJsonSafe(
      await this.simulate("get_agreement", [nativeToScVal(agreementId, { type: "u64" })]),
    ) as Record<string, unknown>;
    const milestonesRaw = (raw.milestones as Array<Record<string, unknown>>) ?? [];
    const statusCode = Number(raw.status);
    const money = (v: unknown): [string, string] => {
      const s = String(v ?? "0");
      return [s, stroopsToXlm(s)];
    };
    const [totalStroops, totalXlm] = money(raw.total);
    const [fundedStroops, fundedXlm] = money(raw.funded);
    const [releasedStroops, releasedXlm] = money(raw.released);
    const [refundedStroops, refundedXlm] = money(raw.refunded);
    return {
      id: agreementId.toString(),
      contractId: this.contractId,
      network: "testnet",
      owner: String(raw.owner),
      worker: String(raw.worker),
      reviewer: String(raw.reviewer),
      resolver: raw.resolver == null ? null : String(raw.resolver),
      deadline: raw.deadline == null ? null : String(raw.deadline),
      asset: String(raw.asset),
      specHash: String(raw.spec_hash ?? raw.specHash ?? ""),
      totalStroops,
      totalXlm,
      fundedStroops,
      fundedXlm,
      releasedStroops,
      releasedXlm,
      refundedStroops,
      refundedXlm,
      statusCode,
      status: AGREEMENT_STATUS_LABELS[statusCode] ?? `Unknown(${statusCode})`,
      milestones: milestonesRaw.map((m, index) => {
        const [amountStroops, amountXlm] = money(m.amount);
        const msCode = Number(m.status);
        return {
          index,
          amountStroops,
          amountXlm,
          statusCode: msCode,
          status: MILESTONE_STATUS_LABELS[msCode] ?? `Unknown(${msCode})`,
          evidence: m.evidence == null ? null : String(m.evidence),
        };
      }),
    };
  }

  /** Escrow accounting via `get_accounting` simulation: (funded, released, refunded, remaining). */
  async getAccounting(id: string | number | bigint): Promise<AccountingView> {
    const agreementId = parseId(id);
    const raw = (await this.simulate("get_accounting", [
      nativeToScVal(agreementId, { type: "u64" }),
    ])) as bigint[];
    const [funded, released, refunded, remaining] = raw.map((v) => BigInt(v));
    return {
      id: agreementId.toString(),
      contractId: this.contractId,
      network: "testnet",
      fundedStroops: funded.toString(),
      fundedXlm: stroopsToXlm(funded),
      releasedStroops: released.toString(),
      releasedXlm: stroopsToXlm(released),
      refundedStroops: refunded.toString(),
      refundedXlm: stroopsToXlm(refunded),
      remainingStroops: remaining.toString(),
      remainingXlm: stroopsToXlm(remaining),
      invariantHolds: funded === released + refunded + remaining && remaining >= 0n,
    };
  }

  /** One milestone of an agreement (read via `get_agreement`). */
  async getMilestone(
    id: string | number | bigint,
    index: number,
  ): Promise<MilestoneView & { agreementId: string }> {
    if (!Number.isInteger(index) || index < 0) {
      throw new AgentPactError("INVALID_INDEX", `Milestone index must be a non-negative integer, got: ${index}`);
    }
    const agreement = await this.inspectAgreement(id);
    const milestone = agreement.milestones[index];
    if (!milestone) {
      throw new AgentPactError(
        "MILESTONE_NOT_FOUND",
        `Agreement ${agreement.id} has ${agreement.milestones.length} milestone(s); index ${index} does not exist`,
      );
    }
    return { agreementId: agreement.id, ...milestone };
  }

  /**
   * Verify an already-submitted transaction by hash. Primary source is
   * Soroban RPC `getTransaction`; falls back to Horizon testnet when RPC
   * reports NOT_FOUND (e.g. aged out of RPC retention) or errors.
   * This only reads a receipt; it never signs or submits anything.
   */
  async verifyReceipt(txHash: string): Promise<ReceiptView> {
    const hash = String(txHash).trim().toLowerCase();
    if (!/^[0-9a-f]{64}$/.test(hash)) {
      throw new AgentPactError("INVALID_TX_HASH", `Transaction hash must be 64 hex characters, got: ${txHash}`);
    }
    try {
      const tx = await this.server.getTransaction(hash);
      if (tx.status !== rpc.Api.GetTransactionStatus.NOT_FOUND) {
        const found = tx as rpc.Api.GetSuccessfulTransactionResponse &
          rpc.Api.GetFailedTransactionResponse;
        return {
          txHash: hash,
          found: true,
          successful: tx.status === rpc.Api.GetTransactionStatus.SUCCESS,
          status: tx.status,
          source: "soroban-rpc",
          ledger: found.ledger ?? null,
          createdAt: found.createdAt ?? null,
          applicationOrder: found.applicationOrder,
          feeBump: found.feeBump,
          returnValue:
            "returnValue" in found && found.returnValue
              ? toJsonSafe(scValToNative(found.returnValue))
              : null,
        };
      }
    } catch {
      // Fall through to Horizon.
    }
    const res = await fetch(`${this.horizonUrl}/transactions/${hash}`);
    if (res.status === 404) {
      return {
        txHash: hash,
        found: false,
        successful: null,
        status: "NOT_FOUND",
        source: null,
        ledger: null,
        createdAt: null,
      };
    }
    if (!res.ok) {
      throw new AgentPactError("HORIZON_ERROR", `Horizon lookup failed with HTTP ${res.status}`);
    }
    const body = (await res.json()) as Record<string, unknown>;
    return {
      txHash: hash,
      found: true,
      successful: Boolean(body.successful),
      status: body.successful ? "SUCCESS" : "FAILED",
      source: "horizon-testnet",
      ledger: typeof body.ledger === "number" ? body.ledger : null,
      createdAt: typeof body.created_at === "string" ? body.created_at : null,
      sourceAccount: typeof body.source_account === "string" ? body.source_account : undefined,
      feeChargedStroops: body.fee_charged != null ? String(body.fee_charged) : undefined,
      operationCount: typeof body.operation_count === "number" ? body.operation_count : undefined,
    };
  }
}

export default AgentPactClient;
