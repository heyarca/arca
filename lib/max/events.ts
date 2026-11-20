export const MAX_KINDS = ["user_msg","agent_msg","ack","route","worker_started","worker_step","worker_done","artifact","error"] as const;
export type MaxKind = (typeof MAX_KINDS)[number];
export type MaxEventInput = { kind: MaxKind; actor: string; projectId?: string | null; payload: Record<string, unknown>; refs?: string[]; clientId?: string };

const MAX_PAYLOAD_BYTES = 64_000;
// Shapes of tokens we never want in the relay (spec N3). Matches are rejected, not redacted.
const SECRET = /\b(sk-(ant-)?[A-Za-z0-9_-]{16,}|xox[abpr]-[A-Za-z0-9-]{10,}|ghp_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16})\b/;

export function containsRelaySecret(value: unknown): boolean {
  return SECRET.test(JSON.stringify(value));
}

export function validateEvent(x: unknown): { ok: true; value: MaxEventInput } | { ok: false; error: string } {
  if (!x || typeof x !== "object" || Array.isArray(x)) return { ok: false, error: "shape" };
  const e = x as Record<string, unknown>;
  if (!MAX_KINDS.includes(e.kind as MaxKind)) return { ok: false, error: "kind" };
  if (typeof e.actor !== "string" || !e.actor) return { ok: false, error: "actor" };
  if (!e.payload || typeof e.payload !== "object" || Array.isArray(e.payload)) {
    return { ok: false, error: "payload" };
  }
  const payload = e.payload as Record<string, unknown>;
  if (Buffer.byteLength(JSON.stringify(payload), "utf8") > MAX_PAYLOAD_BYTES) {
    return { ok: false, error: "size" };
  }
  if (e.kind === "user_msg" && !(typeof payload.text === "string" && payload.text.trim())) return { ok: false, error: "text" };
  const value: MaxEventInput = {
    kind: e.kind as MaxKind,
    // This is a display label, not an authenticated identity or authority.
    actor: e.actor,
    payload,
    refs: Array.isArray(e.refs) ? e.refs.filter((r): r is string => typeof r === "string").slice(0, 20) : undefined,
    projectId: typeof e.projectId === "string" ? e.projectId : null,
    clientId: typeof e.clientId === "string" ? e.clientId.slice(0, 64) : undefined,
  };
  if (containsRelaySecret(value)) return { ok: false, error: "secret" };
  return { ok: true, value };
}
