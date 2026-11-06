export const MAX_KINDS = ["user_msg","agent_msg","ack","route","worker_started","worker_step","worker_done","artifact","error"] as const;
export type MaxKind = (typeof MAX_KINDS)[number];
export type MaxEventInput = { kind: MaxKind; actor: string; projectId?: string | null; payload: Record<string, unknown>; refs?: string[]; clientId?: string };

const MAX_PAYLOAD = 64_000;
// Shapes of tokens we never want in the relay (spec N3). Matches are rejected, not redacted.
const SECRET = /\b(sk-(ant-)?[A-Za-z0-9_-]{16,}|xox[abpr]-[A-Za-z0-9-]{10,}|ghp_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16})\b/;

export function validateEvent(x: unknown): { ok: true; value: MaxEventInput } | { ok: false; error: string } {
  if (!x || typeof x !== "object") return { ok: false, error: "shape" };
  const e = x as Record<string, unknown>;
  if (!MAX_KINDS.includes(e.kind as MaxKind)) return { ok: false, error: "kind" };
  if (typeof e.actor !== "string" || !e.actor) return { ok: false, error: "actor" };
  const payload = e.payload && typeof e.payload === "object" ? (e.payload as Record<string, unknown>) : null;
  if (!payload) return { ok: false, error: "payload" };
  const raw = JSON.stringify(payload);
  if (raw.length > MAX_PAYLOAD) return { ok: false, error: "size" };
  if (SECRET.test(raw)) return { ok: false, error: "secret" };
  if (e.kind === "user_msg" && !(typeof payload.text === "string" && payload.text.trim())) return { ok: false, error: "text" };
  const refs = Array.isArray(e.refs) ? e.refs.filter((r): r is string => typeof r === "string").slice(0, 20) : undefined;
  return { ok: true, value: {
    kind: e.kind as MaxKind, actor: e.actor, payload, refs,
    projectId: typeof e.projectId === "string" ? e.projectId : null,
    clientId: typeof e.clientId === "string" ? e.clientId.slice(0, 64) : undefined,
  } };
}
