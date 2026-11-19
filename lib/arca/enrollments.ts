/**
 * Free-tier enrollment store: one row per device that has been handed a grant
 * by `/api/arca/cloud/enroll`. Lets the route tell a renewal (known device)
 * from a new identity, and count new identities per IP and per day.
 *
 * Migrations in this repo are applied by hand, so — like
 * lib/commitments/schema-bootstrap.ts — the first enroll request in each
 * runtime creates the table if it's missing. Mirrors
 * drizzle/0010_cloud_enrollments.sql.
 */

import { eq, gte, sql } from "drizzle-orm";

import { decideEnrollment, enrollIpHash, utcDayStart, type EnrollDecision } from "@/lib/arca/enroll-logic";
import { FREE_TIER_DOMAIN } from "@/lib/cloud";
import { db } from "@/lib/db/client";
import { transactionNow, withTransactionLock } from "@/lib/db/lock";
import { cloudEnrollments, usageEvents } from "@/lib/db/schema";

const STATEMENTS = [
  `CREATE TABLE IF NOT EXISTS "cloud_enrollments" (
     "device_id" text PRIMARY KEY NOT NULL,
     "ip_hash" text,
     "platform" text,
     "created_at" timestamp with time zone DEFAULT now() NOT NULL,
     "last_enrolled_at" timestamp with time zone DEFAULT now() NOT NULL,
     "enroll_count" integer DEFAULT 1 NOT NULL
   );`,
  `CREATE INDEX IF NOT EXISTS "cloud_enrollments_ip_created_idx" ON "cloud_enrollments" USING btree ("ip_hash","created_at");`,
  `CREATE INDEX IF NOT EXISTS "cloud_enrollments_created_idx" ON "cloud_enrollments" USING btree ("created_at");`,
];

const LOCK_KEY = "arca:cloud-enroll";
let ready: Promise<void> | undefined;

function ensureEnrollmentSchema(database: NonNullable<ReturnType<typeof db>>): Promise<void> {
  ready ??= withTransactionLock(database, LOCK_KEY, async (tx) => {
    for (const statement of STATEMENTS) await tx.execute(sql.raw(statement));
  }).catch((err: unknown) => {
    ready = undefined;
    throw err;
  });
  return ready;
}

export async function enrollDevice({ deviceId, platform, ip, ipPepper, perIpLimit, perDayLimit }: {
  deviceId: string;
  platform: string | null;
  ip: string | null;
  ipPepper: string;
  perIpLimit: number;
  perDayLimit: number;
}): Promise<EnrollDecision> {
  const database = db();
  if (!database) throw new Error("database unavailable");
  await ensureEnrollmentSchema(database);
  return withTransactionLock(database, LOCK_KEY, async (tx) => {
    const now = await transactionNow(tx);
    const ipHash = enrollIpHash(ip, ipPepper, now);
    const [existing] = await tx
      .select({ id: cloudEnrollments.deviceId })
      .from(cloudEnrollments)
      .where(eq(cloudEnrollments.deviceId, deviceId));
    if (existing) {
      await tx.update(cloudEnrollments)
        .set({ lastEnrolledAt: now, enrollCount: sql`${cloudEnrollments.enrollCount} + 1` })
        .where(eq(cloudEnrollments.deviceId, deviceId));
      return "admit";
    }

    // A legacy grant already in use is a renewal. Preserve the historic
    // first-seen time, not today's time, so renewals don't use today's slots.
    const [legacy] = await tx.select({ at: usageEvents.at }).from(usageEvents)
      .where(eq(usageEvents.owner, `email:dev-${deviceId}${FREE_TIER_DOMAIN}`))
      .orderBy(usageEvents.at).limit(1);
    if (!legacy) {
      const [{ perIp, total }] = await tx.select({
        perIp: sql<number>`count(*) filter (where ${cloudEnrollments.ipHash} = ${ipHash})::int`,
        total: sql<number>`count(*)::int`,
      }).from(cloudEnrollments).where(gte(cloudEnrollments.createdAt, utcDayStart(now)));
      const decision = decideEnrollment({ known: false, perIpToday: perIp, totalToday: total, perIpLimit, perDayLimit });
      if (decision !== "admit") return decision;
    }
    await tx.insert(cloudEnrollments).values({
      deviceId, ipHash: legacy ? null : ipHash, platform, createdAt: legacy?.at ?? now, lastEnrolledAt: now,
    });
    return "admit";
  });
}
