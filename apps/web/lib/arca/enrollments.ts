/**
 * Free-tier enrollment store: one row per device that has been handed a grant
 * by `/api/arca/cloud/enroll`. Lets the route tell a renewal (known device)
 * from a new identity, and count new identities per IP and per day.
 *
 * Migrations 0010 and 0014 provision server-only storage before deployment.
 */

import { eq, gte, sql } from "drizzle-orm";

import { decideEnrollment, enrollIpHash, utcDayStart, type EnrollDecision } from "@/lib/arca/enroll-logic";
import { db } from "@/lib/db/client";
import { transactionNow, withTransactionLock } from "@/lib/db/lock";
import { cloudEnrollments } from "@/lib/db/schema";

const LOCK_KEY = "arca:cloud-enroll";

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

    const [{ perIp, total }] = await tx.select({
      perIp: sql<number>`count(*) filter (where ${cloudEnrollments.ipHash} = ${ipHash})::int`,
      total: sql<number>`count(*)::int`,
    }).from(cloudEnrollments).where(gte(cloudEnrollments.createdAt, utcDayStart(now)));
    const decision = decideEnrollment({ known: false, perIpToday: perIp, totalToday: total, perIpLimit, perDayLimit });
    if (decision !== "admit") return decision;
    await tx.insert(cloudEnrollments).values({ deviceId, ipHash, platform, createdAt: now, lastEnrolledAt: now });
    return "admit";
  });
}
