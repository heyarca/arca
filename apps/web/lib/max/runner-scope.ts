import { createHash, createHmac, timingSafeEqual } from "node:crypto";

const RUNNER_MODE_HEADER = "x-arca-max-runner";
const RUNNER_PROOF_HEADER = "x-arca-max-runner-proof";
export const RUNNER_SCOPE_HEADER = "x-arca-max-scope";
export type RunnerRequest = { proof: string; scope: string | null };

export class MaxRelayError extends Error {
  readonly status: 400 | 403 | 412;
  readonly code: string;

  constructor(status: 400 | 403 | 412, code: string) {
    super(code);
    this.status = status;
    this.code = code;
  }
}

export function runnerRequest(request: Request): RunnerRequest | null {
  const mode = request.headers.get(RUNNER_MODE_HEADER);
  const proof = request.headers.get(RUNNER_PROOF_HEADER);
  const scope = request.headers.get(RUNNER_SCOPE_HEADER);
  if (mode === null && proof === null && scope === null) return null;
  if (mode !== "1" || !proof) throw new MaxRelayError(403, "runner_proof_required");
  return { proof, scope };
}

export function boundRunnerScope(
  proof: string,
  credentialHash: string | null,
  claim: { deviceId: string; userId: string; organizationId: string; revision: string; generation: string },
): string {
  if (!credentialHash || !/^[a-f0-9]{64}$/.test(credentialHash) || !/^[A-Za-z0-9_-]{43}$/.test(proof)) {
    throw new MaxRelayError(403, "runner_proof_invalid");
  }
  const key = Buffer.from(proof, "base64url");
  if (key.toString("base64url") !== proof || !timingSafeEqual(createHash("sha256").update(key).digest(), Buffer.from(credentialHash, "hex"))) {
    throw new MaxRelayError(403, "runner_proof_invalid");
  }
  const material = JSON.stringify(["arca-max-runner:v1", claim.deviceId, claim.userId, claim.organizationId, claim.revision, claim.generation]);
  return `v1.${createHmac("sha256", key).update(material).digest("hex")}`;
}

export function requireRunnerScope(actual: string, expected: string | null) {
  if (expected === null || !/^v1\.[a-f0-9]{64}$/.test(expected)
    || !timingSafeEqual(Buffer.from(actual, "ascii"), Buffer.from(expected, "ascii"))) {
    throw new MaxRelayError(412, "runner_scope_changed");
  }
}
