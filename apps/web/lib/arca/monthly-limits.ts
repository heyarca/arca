import { and, eq, gt, gte, inArray, isNull, like, or, sql } from "drizzle-orm";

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
import { USAGE_PENDING, type UsageAttempt } from "@/lib/arca/usage";
import { isFreeTier } from "@/lib/cloud";
import { db } from "@/lib/db/client";
import { transactionNow, withTransactionLock, type DbTransaction } from "@/lib/db/lock";
import { meterUnavailable, cloudUsageLockKey, reserveCloudUsage } from "@/lib/cloud-meter";
import { checkProviderBinding, type ProviderAuth } from "@/lib/arca/provider-grants";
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

async function transcriptionLimit(tx: DbTransaction, owner: string, verifiedPaid: boolean): Promise<number> {
  const cfg = limitConfigFrom(process.env);
  const email = owner.slice("email:".length);
  return cfg.transcribeSeconds === 0 || isExemptEmail(email, cfg.exempt) || verifiedPaid || await onPaidPlan(tx, email)
    ? 0 : cfg.transcribeSeconds;
}

/** Includes successful minutes and outstanding reservations; failed attempts have no duration. */
async function durationDenial(tx: DbTransaction, owner: string, now: Date, limit: number, seconds = 0): Promise<Response | null> {
  if (!limit) return null;
  const [{ used }] = await tx
    .select({ used: sql<number>`coalesce(sum(${usageEvents.audioSeconds}::float8), 0)` })
    .from(usageEvents)
    .where(and(
      eq(usageEvents.owner, owner),
      eq(usageEvents.kind, "transcribe"),
      or(eq(usageEvents.ok, true), eq(usageEvents.error, USAGE_PENDING)),
      gt(usageEvents.audioSeconds, 0),
      sql`${usageEvents.audioSeconds} < 'Infinity'::real`,
      gte(usageEvents.at, monthStartKst(now)),
    ));
  if (!over(used, limit) && used + seconds <= limit) return null;
  const body = transcribeCapBody(used, limit, now);
  if (used < limit) {
    body.error.message = "이 녹음은 이번 달 남은 클라우드 받아쓰기 시간을 넘어요. 기기에서 받아 적을게요. / This clip exceeds your remaining cloud transcription time. Your recording stays on this device.";
  }
  return Response.json(body, { status: 402, headers: { "cache-control": "no-store" } });
}

export async function admitInviteTranscription(invite: ProviderAuth, model: string) {
  let monthlySeconds = 0;
  const admission = await reserveCloudUsage(invite, "transcribe", {
    model,
    checkMonthly: async (tx, owner, now, paid) => {
      monthlySeconds = await transcriptionLimit(tx, owner, paid);
      return durationDenial(tx, owner, now, monthlySeconds);
    },
  });
  return "response" in admission ? admission : { ...admission, monthlySeconds };
}

/** Store a prospective charge in the original attempt row before dispatch. */
export async function reserveTranscribeDuration(attempt: UsageAttempt, invite: ProviderAuth, limit: number, seconds: number): Promise<Response | null> {
  const database = db();
  const { owner } = attempt;
  if (!database || !owner || !Number.isFinite(seconds) || seconds <= 0 || !limit) return meterUnavailable();
  try {
    return await withTransactionLock(database, cloudUsageLockKey("transcribe", owner), async (tx) => {
      if (invite.binding && await checkProviderBinding(tx, invite.binding) === "stale") {
        return Response.json({ error: { code: "provider_grant_stale", message: "Renew ARCA Cloud access in the app." } }, { status: 401 });
      }
      const now = await transactionNow(tx);
      const denied = await durationDenial(tx, owner, now, limit, seconds);
      if (denied) return denied;
      const [row] = await tx.update(usageEvents).set({ audioSeconds: seconds }).where(and(
        eq(usageEvents.id, attempt.id), eq(usageEvents.owner, owner), eq(usageEvents.kind, "transcribe"),
        eq(usageEvents.error, USAGE_PENDING), isNull(usageEvents.audioSeconds), gte(usageEvents.at, monthStartKst(now)),
      )).returning({ id: usageEvents.id });
      // A preflight that crosses KST midnight can be retried as a new attempt.
      // Never attach a new-month reservation to an old-month attempt row.
      return row ? null : meterUnavailable();
    });
  } catch {
    return meterUnavailable();
  }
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
