import { and, eq, gte, sql } from "drizzle-orm";

import { checkProviderBinding, type ProviderAuth } from "@/lib/arca/provider-grants";
import { dbErrorText } from "@/lib/arca/db-error";
import { beginUsageAttempt, finishUsageAttempt, type UsageAttempt, type UsageKind } from "@/lib/arca/usage";
import { isFreeTier } from "@/lib/cloud";
import { db } from "@/lib/db/client";
import { transactionNow, withTransactionLock, type DbTransaction } from "@/lib/db/lock";
import { usageEvents } from "@/lib/db/schema";

const LIMITS = {
  chat: { perMinute: 30, perDay: 400, invitePerDay: 1500 },
  delegate: { perMinute: 120, perDay: 3000, invitePerDay: 6000 },
  realtime: { perMinute: 4, perDay: 40, invitePerDay: 150 },
  transcribe: { perMinute: 40, perDay: 400, invitePerDay: 1500 },
} satisfies Partial<Record<UsageKind, { perMinute: number; perDay: number; invitePerDay: number }>>;

type MeteredKind = keyof typeof LIMITS;
export function cloudUsageLockKey(kind: MeteredKind, owner: string): string {
  return `arca:cloud-usage:${kind}:${owner}`;
}

export type UsageAdmission = { attempt: UsageAttempt } | { response: Response };

export function meterUnavailable(): Response {
  return Response.json(
    { type: "error", error: { type: "api_error", message: "ARCA Cloud usage tracking is temporarily unavailable." } },
    { status: 503, headers: { "retry-after": "30", "cache-control": "no-store" } },
  );
}

export async function reserveCloudUsage(
  caller: string | ProviderAuth,
  kind: MeteredKind,
  opts: {
    model?: string;
    checkMonthly?: (tx: DbTransaction, owner: string, now: Date, paid: boolean) => Promise<Response | null>;
  } = {},
): Promise<UsageAdmission> {
  try {
    const database = db();
    if (!database) return { response: meterUnavailable() };
    const { email, binding } = typeof caller === "string" ? { email: caller, binding: undefined } : caller;
    const owner = `email:${email.toLowerCase()}`;
    const limits = LIMITS[kind];
    return await withTransactionLock(database, cloudUsageLockKey(kind, owner), async (tx) => {
      const grant = binding ? await checkProviderBinding(tx, binding) : "free";
      if (grant === "stale") {
        return { response: Response.json({ type: "error", error: { type: "authentication_error", code: "provider_grant_stale", message: "Renew ARCA Cloud access in the app." } }, { status: 401, headers: { "cache-control": "no-store" } }) };
      }
      const now = await transactionNow(tx);
      const minuteAgo = new Date(now.getTime() - 60_000);
      const dayAgo = new Date(now.getTime() - 86_400_000);
      const [{ minute, day }] = await tx.select({
        minute: sql<number>`count(*) filter (where ${usageEvents.at} >= ${minuteAgo.toISOString()}::timestamptz)::int`,
        day: sql<number>`count(*)::int`,
      }).from(usageEvents).where(and(eq(usageEvents.owner, owner), eq(usageEvents.kind, kind), gte(usageEvents.at, dayAgo)));
      const perDay = isFreeTier(email) ? limits.perDay : limits.invitePerDay;
      if (minute >= limits.perMinute || day >= perDay) {
        return { response: Response.json(
          { type: "error", error: { type: "rate_limit_error", message: "ARCA Cloud 사용량 한도에 닿았어요. 잠시 뒤에 다시 시도해 주세요." } },
          { status: 429, headers: { "retry-after": "60", "cache-control": "no-store" } },
        ) };
      }
      const capped = await opts.checkMonthly?.(tx, owner, now, grant === "paid");
      if (capped) return { response: capped };
      return { attempt: await beginUsageAttempt(tx, { at: now, owner, kind, model: opts.model }) };
    });
  } catch (err) {
    console.error("arca.cloud.meter_failed", dbErrorText(err));
    return { response: meterUnavailable() };
  }
}

// The other invite proxies only use the short-window request brake.
export async function meterCloud(email: string | ProviderAuth, kind: "delegate" | "realtime"): Promise<Response | null> {
  const result = await reserveCloudUsage(email, kind);
  if ("response" in result) return result.response;
  await finishUsageAttempt(result.attempt, { ok: true });
  return null;
}
