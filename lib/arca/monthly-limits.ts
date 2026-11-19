import { and, eq, gt, gte, inArray, like, or, sql } from "drizzle-orm";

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
import { USAGE_PENDING } from "@/lib/arca/usage";
import { isFreeTier } from "@/lib/cloud";
import type { DbTransaction } from "@/lib/db/lock";
import { organizations, usageEvents, users } from "@/lib/db/schema";

export const CHAT_TURN_MODEL_PREFIX = "turn:";

async function onPaidPlan(tx: DbTransaction, email: string): Promise<boolean> {
  if (isFreeTier(email)) return false;
  const [paid] = await tx.select({ plan: organizations.plan })
    .from(users)
    .innerJoin(organizations, eq(organizations.id, users.organizationId))
    .where(and(eq(users.email, email), inArray(organizations.plan, ["pro", "team"])))
    .limit(1);
  return Boolean(paid);
}

/** Run with the same transaction lock as the attempt insert. */
export async function checkTranscribeCap(tx: DbTransaction, owner: string, now: Date, verifiedPaid = false): Promise<Response | null> {
  const cfg = limitConfigFrom(process.env);
  const email = owner.slice("email:".length);
  if (cfg.transcribeSeconds === 0 || isExemptEmail(email, cfg.exempt) || verifiedPaid || await onPaidPlan(tx, email)) return null;
  const [{ used }] = await tx
    .select({ used: sql<number>`coalesce(sum(${usageEvents.audioSeconds}::float8), 0)` })
    .from(usageEvents)
    .where(and(
      eq(usageEvents.owner, owner),
      eq(usageEvents.kind, "transcribe"),
      eq(usageEvents.ok, true),
      gt(usageEvents.audioSeconds, 0),
      sql`${usageEvents.audioSeconds} < 'Infinity'::real`,
      gte(usageEvents.at, monthStartKst(now)),
    ));
  return over(used, cfg.transcribeSeconds)
    ? Response.json(transcribeCapBody(used, cfg.transcribeSeconds, now), { status: 402, headers: { "cache-control": "no-store" } })
    : null;
}

/** Run with the same transaction lock as the attempt insert. */
export async function checkChatCap(tx: DbTransaction, owner: string, now: Date, stream: boolean, verifiedPaid = false): Promise<Response | null> {
  const cfg = limitConfigFrom(process.env);
  const email = owner.slice("email:".length);
  if (cfg.chatTurns === 0 || isExemptEmail(email, cfg.exempt) || verifiedPaid || await onPaidPlan(tx, email)) return null;
  const [{ used }] = await tx
    .select({ used: sql<number>`count(*)::int` })
    .from(usageEvents)
    .where(and(
      eq(usageEvents.owner, owner),
      eq(usageEvents.kind, "chat"),
      like(usageEvents.model, `${CHAT_TURN_MODEL_PREFIX}%`),
      // Unknown outcomes count conservatively until month end. A known
      // failure releases the turn without erasing the attempted request.
      or(eq(usageEvents.ok, true), eq(usageEvents.error, USAGE_PENDING)),
      gte(usageEvents.at, monthStartKst(now)),
    ));
  if (!over(used, cfg.chatTurns)) return null;
  const text = chatCapText(used, cfg.chatTurns, now);
  const headers = { "cache-control": "no-store", "x-arca-limit": "chat_monthly_cap" };
  if (stream) {
    return new Response(anthropicTextStream(text), { headers: { ...headers, "content-type": "text/event-stream" } });
  }
  return Response.json(anthropicTextMessage(text), { headers });
}
