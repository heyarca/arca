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

import { and, eq, gte, sql } from "drizzle-orm";

import { FREE_TIER_DOMAIN } from "@/lib/cloud";
import { db } from "@/lib/db/client";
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

let ready: Promise<void> | null = null;

export function ensureEnrollmentSchema(): Promise<void> {
  if (ready) return ready;
  ready = (async () => {
    const database = db();
    if (!database) return;
    for (const statement of STATEMENTS) {
      try {
        await database.execute(sql.raw(statement));
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        if (!/already exists|duplicate/i.test(message)) {
          ready = null;
          throw err;
        }
      }
    }
  })();
  return ready;
}

/**
 * A device counts as known if it enrolled through this table before, or if
 * its free-tier grant has already been used (installs that enrolled before
 * the table existed) — those re-enroll without touching the new-device limits.
 */
export async function isKnownDevice(deviceId: string): Promise<boolean> {
  const database = db();
  if (!database) return false;
  const [row] = await database
    .select({ id: cloudEnrollments.deviceId })
    .from(cloudEnrollments)
    .where(eq(cloudEnrollments.deviceId, deviceId))
    .limit(1);
  if (row) return true;
  const [used] = await database
    .select({ id: usageEvents.id })
    .from(usageEvents)
    .where(eq(usageEvents.owner, `email:dev-${deviceId}${FREE_TIER_DOMAIN}`))
    .limit(1);
  return Boolean(used);
}

export async function newEnrollmentCounts(ipHash: string | null, since: Date): Promise<{ perIp: number; total: number }> {
  const database = db();
  if (!database) return { perIp: 0, total: 0 };
  const [{ total }] = await database
    .select({ total: sql<number>`count(*)::int` })
    .from(cloudEnrollments)
    .where(gte(cloudEnrollments.createdAt, since));
  let perIp = 0;
  if (ipHash) {
    [{ perIp }] = await database
      .select({ perIp: sql<number>`count(*)::int` })
      .from(cloudEnrollments)
      .where(and(eq(cloudEnrollments.ipHash, ipHash), gte(cloudEnrollments.createdAt, since)));
  }
  return { perIp, total };
}

export async function recordEnrollment(deviceId: string, ipHash: string | null, platform: string | null): Promise<void> {
  const database = db();
  if (!database) return;
  await database
    .insert(cloudEnrollments)
    .values({ deviceId, ipHash, platform })
    .onConflictDoUpdate({
      target: cloudEnrollments.deviceId,
      set: { lastEnrolledAt: new Date(), enrollCount: sql`${cloudEnrollments.enrollCount} + 1` },
    });
}
