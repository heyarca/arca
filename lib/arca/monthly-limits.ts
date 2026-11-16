/**
 * Monthly free-use limits, DB side (rules + why in `monthly-limits-logic.ts`).
 *
 * Applies to ARCA Cloud invite / free-tier callers (`x-api-key` grant), which
 * is where all app traffic and all of its spend is: every such call is a
 * `usage_events` row under `email:<grant email>`.
 *  - transcription: summed `audio_seconds` of successful `transcribe` rows
 *    this KST month (only audio the server actually transcribed counts).
 *  - chat: `chat` rows whose model is tagged `turn:` (one per user message,
 *    see `isChatTurn`) this KST month.
 * Exempt: Min's accounts/devices, CHERIEXX unless ARCA_CAP_CHERIE_EXEMPT=0,
 * ARCA_CAP_EXEMPT, and any invite email whose account sits on a paid plan.
 * A DB error fails open (same posture as cloud-meter.ts).
 */

import { and, eq, gte, inArray, like, sql } from "drizzle-orm";

import { dbErrorText } from "@/lib/arca/db-error";
import {
  anthropicTextMessage,
  anthropicTextStream,
  chatCapText,
  isExemptEmail,
  limitConfigFrom,
  monthStartKst,
  over,
  transcribeCapBody,
} from "@/lib/arca/monthly-limits-logic";
import { isFreeTier } from "@/lib/cloud";
import { db } from "@/lib/db/client";
import { organizations, usageEvents, users } from "@/lib/db/schema";

export const CHAT_TURN_MODEL_PREFIX = "turn:";

async function onPaidPlan(email: string): Promise<boolean> {
  const database = db();
  if (!database || isFreeTier(email)) return false;
  const [paid] = await database
    .select({ plan: organizations.plan })
    .from(users)
    .innerJoin(organizations, eq(organizations.id, users.organizationId))
    .where(and(eq(users.email, email.toLowerCase()), inArray(organizations.plan, ["pro", "team"])))
    .limit(1);
  return Boolean(paid);
}

/** Null = allowed. Otherwise a 402 the app turns into on-device transcription. */
export async function checkTranscribeCap(email: string): Promise<Response | null> {
  const cfg = limitConfigFrom(process.env);
  if (cfg.transcribeSeconds === 0 || isExemptEmail(email, cfg.exempt)) return null;
  const database = db();
  if (!database) return null;
  try {
    if (await onPaidPlan(email)) return null;
    const [{ used }] = await database
      .select({ used: sql<number>`coalesce(sum(${usageEvents.audioSeconds}), 0)::float8` })
      .from(usageEvents)
      .where(
        and(
          eq(usageEvents.owner, `email:${email.toLowerCase()}`),
          eq(usageEvents.kind, "transcribe"),
          eq(usageEvents.ok, true),
          gte(usageEvents.at, monthStartKst()),
        ),
      );
    const usedSeconds = Number(used) || 0;
    if (!over(usedSeconds, cfg.transcribeSeconds)) return null;
    console.log(`arca.cap.transcribe_denied ${JSON.stringify({ email, usedSeconds: Math.round(usedSeconds), cap: cfg.transcribeSeconds })}`);
    return Response.json(transcribeCapBody(usedSeconds, cfg.transcribeSeconds), {
      status: 402,
      headers: { "cache-control": "no-store" },
    });
  } catch (err) {
    console.error("arca.cap.transcribe_failed", dbErrorText(err));
    return null;
  }
}

/**
 * For a request that `isChatTurn`: null = allowed (caller records the turn),
 * otherwise a 200 assistant reply that tells the user the month's chats are
 * used up — streamed when the request streamed. No provider is called.
 */
export async function checkChatCap(email: string, stream: boolean): Promise<Response | null> {
  const cfg = limitConfigFrom(process.env);
  if (cfg.chatTurns === 0 || isExemptEmail(email, cfg.exempt)) return null;
  const database = db();
  if (!database) return null;
  try {
    if (await onPaidPlan(email)) return null;
    const [{ n }] = await database
      .select({ n: sql<number>`count(*)::int` })
      .from(usageEvents)
      .where(
        and(
          eq(usageEvents.owner, `email:${email.toLowerCase()}`),
          eq(usageEvents.kind, "chat"),
          like(usageEvents.model, `${CHAT_TURN_MODEL_PREFIX}%`),
          gte(usageEvents.at, monthStartKst()),
        ),
      );
    const used = Number(n) || 0;
    if (!over(used, cfg.chatTurns)) return null;
    console.log(`arca.cap.chat_denied ${JSON.stringify({ email, used, cap: cfg.chatTurns })}`);
    const text = chatCapText(used, cfg.chatTurns);
    const headers = { "cache-control": "no-store", "x-arca-limit": "chat_monthly_cap" };
    if (stream) {
      return new Response(anthropicTextStream(text), { headers: { ...headers, "content-type": "text/event-stream" } });
    }
    return Response.json(anthropicTextMessage(text), { headers });
  } catch (err) {
    console.error("arca.cap.chat_failed", dbErrorText(err));
    return null;
  }
}
