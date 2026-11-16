/**
 * Pure rules for the monthly free-use limits (no DB, no Next imports), so
 * `node --test` loads them directly. The DB side is `monthly-limits.ts`.
 *
 * Min's order (2026-11-12): stop paying OpenAI, and give everyone except him a
 * monthly ceiling — 300 minutes of server transcription and a few dozen AI
 * chats — after which the server says no.
 *
 * What a "chat turn" is, in code: the iPhone/Mac app sends one
 * `POST /api/arca/cloud/messages` per model call. A single typed chat message
 * becomes 2+ of those (ChatRouter's quick routing call, then the ClaudeAgent
 * stream, plus one more round per tool call), and recordings add summary and
 * memory-extraction calls. The one request that maps 1:1 to "the user sent a
 * chat message" is the streamed agent round whose last message is the user's
 * own text (not a tool_result). `isChatTurn` recognises exactly that, and only
 * those count toward — and are blocked by — the chat cap. Meeting summaries,
 * routing and tool rounds stay free, so a capped user's recordings still get
 * notes (and an in-flight answer can still finish its tool calls).
 */

/** Matches against a lower-cased email: full address, or `@domain`. */
export type ExemptList = readonly string[];

/** Min's accounts and devices. Never capped. */
export const OWNER_EXEMPT: ExemptList = [
  "me@thezonebio.com",
  "@thezonebio.com",
  "dev-e4e9742e-1c5d-45ad-8b9f-4f7bd57670b4@arca.device",
  "dev-b8340d2e-391c-45de-a319-cf349d47116b@arca.device",
  "dev-9b803f5e-92e2-4580-bab5-0cea3dc413d9@arca.device",
  "dev-9f3d56c1-a562-4137-a0a0-f2b05db17649@arca.device",
];

/**
 * CHERIEXX (Cherie / LILY, Vivian) — a paying AX client. Exempt unless
 * `ARCA_CAP_CHERIE_EXEMPT=0`. Their devices carry no account link in the DB,
 * so they are listed by id (matched to their @cheriexx.com accounts by
 * co-occurring usage, see PR #49).
 */
export const CHERIE_ACCOUNTS: ExemptList = [
  "@cheriexx.com",
  "dev-a232b89b-b085-42e9-a296-62d8b9df4b6a@arca.device",
  "dev-8fd99012-5968-4102-8178-4d82d2c4dfe3@arca.device",
];

export const DEFAULT_TRANSCRIBE_MINUTES = 300;
export const DEFAULT_CHAT_TURNS = 50;

export interface MonthlyLimitConfig {
  transcribeSeconds: number; // 0 = no cap
  chatTurns: number; // 0 = no cap
  exempt: string[];
  cherieExempt: boolean;
}

function nonNegative(raw: string | undefined, fallback: number): number {
  const t = raw?.trim();
  if (!t) return fallback;
  const n = Number(t);
  return Number.isFinite(n) && n >= 0 ? n : fallback;
}

/**
 * Env knobs (all optional):
 *  ARCA_CAP_TRANSCRIBE_MINUTES  default 300, 0 = off
 *  ARCA_CAP_CHAT_TURNS          default 50, 0 = off
 *  ARCA_CAP_EXEMPT              extra comma-separated emails / @domains
 *  ARCA_CAP_CHERIE_EXEMPT       default 1; set 0 to cap CHERIEXX like everyone else
 * `ARCA_TRANSCRIBE_FREE_HOURS` (PR #49's knob) is still honoured when the
 * minutes knob is unset, so an existing preview/prod env keeps its meaning.
 */
export function limitConfigFrom(env: Record<string, string | undefined>): MonthlyLimitConfig {
  const legacyHours = env.ARCA_TRANSCRIBE_FREE_HOURS?.trim();
  const minutes = env.ARCA_CAP_TRANSCRIBE_MINUTES?.trim()
    ? nonNegative(env.ARCA_CAP_TRANSCRIBE_MINUTES, DEFAULT_TRANSCRIBE_MINUTES)
    : legacyHours
      ? nonNegative(legacyHours, DEFAULT_TRANSCRIBE_MINUTES / 60) * 60
      : DEFAULT_TRANSCRIBE_MINUTES;
  const cherieExempt = (env.ARCA_CAP_CHERIE_EXEMPT ?? "1").trim() !== "0";
  const extra = [env.ARCA_CAP_EXEMPT, env.ARCA_TRANSCRIBE_CAP_EXEMPT]
    .flatMap((raw) => (raw ?? "").split(","))
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean);
  return {
    transcribeSeconds: Math.round(minutes * 60),
    chatTurns: Math.floor(nonNegative(env.ARCA_CAP_CHAT_TURNS, DEFAULT_CHAT_TURNS)),
    exempt: [...OWNER_EXEMPT, ...(cherieExempt ? CHERIE_ACCOUNTS : []), ...extra],
    cherieExempt,
  };
}

export function isExemptEmail(email: string, list: ExemptList): boolean {
  const e = email.trim().toLowerCase();
  if (!e) return false;
  return list.some((entry) => (entry.startsWith("@") ? e.endsWith(entry) : e === entry));
}

/**
 * Start of the current calendar month in Korea (UTC+9, no DST) as a UTC
 * instant — the allowance resets at KST midnight on the 1st.
 */
export function monthStartKst(now: Date = new Date()): Date {
  const offset = 9 * 3600_000;
  const kst = new Date(now.getTime() + offset);
  return new Date(Date.UTC(kst.getUTCFullYear(), kst.getUTCMonth(), 1) - offset);
}

export function over(used: number, cap: number): boolean {
  return cap > 0 && used >= cap;
}

type Json = Record<string, unknown>;

/**
 * True when this Messages request is the user sending a chat message to the
 * agent: a streamed request whose final message is a user turn with real text
 * (no tool_result blocks). Router calls (`tool_choice` forced), tool-result
 * rounds, and non-streamed summary/extraction calls are not chat turns.
 */
export function isChatTurn(body: Json): boolean {
  if (body.stream !== true) return false;
  const tc = body.tool_choice as Json | undefined;
  if (tc && (tc.type === "tool" || tc.type === "any")) return false;
  const messages = body.messages as Json[] | undefined;
  if (!Array.isArray(messages) || messages.length === 0) return false;
  const last = messages[messages.length - 1];
  if (last?.role !== "user") return false;
  const content = last.content;
  if (typeof content === "string") return content.trim().length > 0;
  if (!Array.isArray(content)) return false;
  const blocks = content as Json[];
  if (blocks.some((b) => b?.type === "tool_result")) return false;
  return blocks.some((b) => (b?.type === "text" && String(b.text ?? "").trim()) || b?.type === "image");
}

/** ChatRouter's per-message routing call: a forced `route` tool. */
export function isChatRouter(body: Json): boolean {
  const tc = body.tool_choice as Json | undefined;
  return tc?.type === "tool" && tc.name === "route";
}

/** Months are shown as "다음 달 1일" in KST; the reset date is the 1st of next month. */
export function nextResetKst(now: Date = new Date()): string {
  const start = monthStartKst(now);
  const kst = new Date(start.getTime() + 9 * 3600_000);
  const next = new Date(Date.UTC(kst.getUTCFullYear(), kst.getUTCMonth() + 1, 1));
  return next.toISOString().slice(0, 10);
}

/**
 * 402 for transcription. The app treats 402 as non-transient, so
 * `FallbackTranscriber` moves straight to on-device recognition; the audio
 * file never leaves the device's store either way. `error.message` is what a
 * user can end up reading in the recording row.
 */
export function transcribeCapBody(usedSeconds: number, capSeconds: number, now = new Date()) {
  const minutes = Math.round(capSeconds / 60);
  return {
    type: "error",
    error: {
      type: "quota_exceeded",
      code: "transcribe_monthly_cap",
      message:
        `이번 달 무료 한도를 다 썼어요 (서버 받아쓰기 ${minutes}분). 녹음은 기기에 그대로 있고, 기기에서 받아 적을게요. ` +
        `다음 달 1일에 다시 열려요. / You've used this month's free limit (${minutes} min of server transcription). ` +
        "Your recording stays on this device and is transcribed on-device. It resets on the 1st.",
    },
    usedSeconds: Math.round(usedSeconds),
    capSeconds,
    resetsOn: nextResetKst(now),
  };
}

/**
 * The chat cap answers with a normal 200 assistant message, not an error.
 * Shipped builds show any non-2xx as "Chat failed (HTTP 402): …" and the
 * streamed path drops the body entirely, so a successful reply carrying the
 * notice is the only way the current App Store build shows the words cleanly.
 */
export function chatCapText(used: number, cap: number, now = new Date()): string {
  return (
    `이번 달 무료 한도를 다 썼어요 (AI 대화 ${cap}회 중 ${used}회 사용). 다음 달 1일(${nextResetKst(now)})에 다시 열려요. ` +
    "녹음과 회의 정리는 계속 돼요.\n\n" +
    `You've used this month's free limit (${used} of ${cap} AI chats). It resets on the 1st. Recording and meeting notes keep working.`
  );
}

/** Anthropic Messages response (non-stream) carrying a fixed assistant text. */
export function anthropicTextMessage(text: string, model = "arca-limit"): Json {
  return {
    id: `msg_limit_${Date.now()}`,
    type: "message",
    role: "assistant",
    model,
    content: [{ type: "text", text }],
    stop_reason: "end_turn",
    stop_sequence: null,
    usage: { input_tokens: 0, output_tokens: 0 },
  };
}

/** The same message as an Anthropic SSE stream (what ClaudeAgent reads). */
export function anthropicTextStream(text: string, model = "arca-limit"): string {
  const ev = (type: string, data: Json) => `event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`;
  return (
    ev("message_start", {
      message: { id: `msg_limit_${Date.now()}`, type: "message", role: "assistant", model, content: [], usage: { input_tokens: 0, output_tokens: 0 } },
    }) +
    ev("content_block_start", { index: 0, content_block: { type: "text", text: "" } }) +
    ev("content_block_delta", { index: 0, delta: { type: "text_delta", text } }) +
    ev("content_block_stop", { index: 0 }) +
    ev("message_delta", { delta: { stop_reason: "end_turn" }, usage: { output_tokens: 0 } }) +
    ev("message_stop", {})
  );
}
