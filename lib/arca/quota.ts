/** Shared request quota for organization and device provider routes. */

import { and, eq, gte, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { organizations, usageEvents } from "@/lib/db/schema";
import { beginUsageAttempt, type UsageAttempt } from "@/lib/arca/usage";
import { meterUnavailable, type UsageAdmission } from "@/lib/cloud-meter";
import { transactionNow, withTransactionLock, type DbTransaction } from "@/lib/db/lock";
import type { Identity } from "@/lib/arca/identity";
import { limitsFor, type Plan } from "@/lib/arca/plans";

interface QuotaSubject {
  scope: "organization" | "device";
  id: string;
  plan: Plan;
}

async function resolveQuotaSubject(identity: Identity): Promise<QuotaSubject> {
  if (identity.kind === "device") {
    return { scope: "device", id: identity.deviceId, plan: "free" };
  }
  const database = db();
  let plan: Plan = "free";
  if (database) {
    try {
      const [org] = await database
        .select({ plan: organizations.plan })
        .from(organizations)
        .where(eq(organizations.id, identity.organizationId))
        .limit(1);
      if (org) plan = org.plan;
    } catch (err) {
      // A transient DB error shouldn't crash the request — fall back to the
      // most restrictive plan rather than silently trusting an unverified one.
      console.error("arca.quota.resolve_subject_failed", err instanceof Error ? err.message : err);
    }
  }
  return { scope: "organization", id: identity.organizationId, plan };
}

export type QuotaDenial =
  | { reason: "rate_limited"; retryAfterSeconds: number; limit: number }
  | { reason: "quota_exceeded"; limit: number; plan: Plan };

async function readQuota(database: DbTransaction, subject: QuotaSubject, now: Date): Promise<QuotaDenial | null> {
  const limits = limitsFor(subject.plan);
  const subjectFilter = subject.scope === "organization"
    ? eq(usageEvents.organizationId, subject.id)
    : and(eq(usageEvents.deviceId, subject.id), sql`${usageEvents.organizationId} is null`);
  const oneMinuteAgo = new Date(now.getTime() - 60_000);
  const [{ value: recentCount }] = await database
    .select({ value: sql<number>`count(*)::int` })
    .from(usageEvents)
    .where(and(subjectFilter, gte(usageEvents.at, oneMinuteAgo)));
  if (recentCount >= limits.requestsPerMinute) {
    return { reason: "rate_limited", retryAfterSeconds: 60, limit: limits.requestsPerMinute };
  }
  const startOfMonth = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), 1));
  const [{ value: monthCount }] = await database
    .select({ value: sql<number>`count(*)::int` })
    .from(usageEvents)
    .where(and(subjectFilter, gte(usageEvents.at, startOfMonth)));
  return monthCount >= limits.monthlyRequests
    ? { reason: "quota_exceeded", limit: limits.monthlyRequests, plan: subject.plan }
    : null;
}

/** Atomically debit one request against the existing organization/device limits. */
export async function reserveQuota(identity: Identity, event: Pick<UsageAttempt, "kind" | "model">): Promise<UsageAdmission> {
  try {
    const database = db();
    if (!database) return { response: meterUnavailable() };
    const subject = await resolveQuotaSubject(identity);
    return await withTransactionLock(database, `arca:plan-usage:${subject.scope}:${subject.id}`, async (tx) => {
      const now = await transactionNow(tx);
      const denial = await readQuota(tx, subject, now);
      if (denial) return { response: Response.json(quotaDenialResponseBody(denial), { status: 429 }) };
      return { attempt: await beginUsageAttempt(tx, {
        ...event, at: now,
        deviceId: identity.deviceId ?? undefined,
        ...(identity.kind === "tenant" ? { userId: identity.userId, organizationId: identity.organizationId } : {}),
      }) };
    });
  } catch (err) {
    console.error("arca.quota.reserve_failed", err instanceof Error ? err.message : err);
    return { response: meterUnavailable() };
  }
}

/** Shared 429 body shape for both chat and transcribe. */
export function quotaDenialResponseBody(denial: QuotaDenial) {
  if (denial.reason === "rate_limited") {
    return {
      error: `Too many requests — limit is ${denial.limit}/minute. Try again shortly.`,
      code: "rate_limited",
      retryAfterSeconds: denial.retryAfterSeconds,
    };
  }
  return {
    error: `Monthly quota exceeded — the ${denial.plan} plan includes ${denial.limit} requests/month.`,
    code: "quota_exceeded",
    plan: denial.plan,
    limit: denial.limit,
  };
}
