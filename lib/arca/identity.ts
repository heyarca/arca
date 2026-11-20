/**
 * Resolves "who is calling" for the metered routes (chat, transcribe),
 * across both credential types this app now accepts:
 *
 *  - A session Bearer token (Phase 2): a signed-in tenant. The session
 *    identifies the user; quota reads their current organization from the DB.
 *  - A device token (unchanged from the original device.ts model): an
 *    anonymous install with no account. Usage is attributed to the device id
 *    and treated as the implicit free tier — otherwise Phase 4's quota would
 *    be trivially bypassed by never signing in.
 *
 * A request can carry both (a claimed device that's also sending its device
 * token); the session wins, since it's the more specific identity.
 */

import { createHash } from "node:crypto";
import { and, eq, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import type { DbTransaction } from "@/lib/db/lock";
import { devices, organizations, users } from "@/lib/db/schema";
import { deviceIdFromRequest } from "@/lib/arca/device";
import { FREE_TIER_DOMAIN } from "@/lib/cloud";
import type { Plan } from "@/lib/arca/plans";
import { sessionFromRequest } from "@/lib/arca/session";

export type Identity =
  | { kind: "tenant"; userId: string; deviceId: string | null }
  | { kind: "device"; deviceId: string };

export async function resolveIdentity(request: Request): Promise<Identity | null> {
  const session = await sessionFromRequest(request);
  if (session) {
    return {
      kind: "tenant",
      userId: session.userId,
      deviceId: deviceIdFromRequest(request),
    };
  }
  const deviceId = deviceIdFromRequest(request);
  if (deviceId) return { kind: "device", deviceId };
  return null;
}

type Database = NonNullable<ReturnType<typeof db>>;
type ClaimReceipt = { deviceId: string; userId: string; organizationId: string; epoch: string };

/** Keep a membership decision valid through the transaction's write. */
export async function lockCurrentMembership(tx: DbTransaction, userId: string) {
  const [membership] = await tx
    .select({ organizationId: organizations.id, plan: organizations.plan })
    .from(users)
    .innerJoin(organizations, eq(organizations.id, users.organizationId))
    .where(eq(users.id, userId))
    .for("share", { of: users });
  return membership ?? null;
}

/** Persists the current device owner; callers may include this write in their transaction. */
export async function writeDeviceClaim(
  database: Pick<Database, "insert">,
  deviceId: string,
  userId: string,
  organizationId: string,
): Promise<ClaimReceipt> {
  const [{ epoch }] = await database
    .insert(devices)
    .values({ id: deviceId, userId, organizationId, claimedAt: sql`clock_timestamp()` })
    .onConflictDoUpdate({
      target: devices.id,
      set: {
        userId,
        organizationId,
        // The locked current row provides a strictly newer claim even if the clock repeats or moves backward.
        claimedAt: sql`greatest(clock_timestamp(), ${devices.claimedAt} + interval '1 microsecond')`,
      },
    })
    .returning({ epoch: devices.maxClaimEpoch });
  return { deviceId, userId, organizationId, epoch };
}

/** Relinking cannot race an anonymous-state transfer, and stale receipts move nothing. */
export async function promoteDeviceClaim(database: Database, claim: ClaimReceipt): Promise<boolean> {
  const { promoteOwner } = await import("@/lib/people/promote");
  return database.transaction(async (tx) => {
    const [current] = await tx.select({ id: devices.id }).from(devices).where(and(
      eq(devices.id, claim.deviceId), eq(devices.userId, claim.userId),
      eq(devices.organizationId, claim.organizationId), eq(devices.maxClaimEpoch, claim.epoch),
    )).for("update");
    if (!current) return false;
    await promoteOwner(tx, `device:${claim.deviceId}`, `user:${claim.userId}`, claim.userId);
    return true;
  });
}

export async function promoteClaimedDevice(claim: ClaimReceipt): Promise<void> {
  const database = db();
  if (!database) return;
  // Bootstrap outside the claim transaction; it may use its own database connection.
  try {
    const { ensurePeopleSchema } = await import("@/lib/people/schema-bootstrap");
    await ensurePeopleSchema();
    await promoteDeviceClaim(database, claim);
  } catch {
    console.error("arca.people.promote_failed");
  }
}

/** Attaches an anonymous device to an account, or moves it to another account on sign-in. */
export async function claimDevice(deviceId: string, userId: string, organizationId: string): Promise<void> {
  const database = db();
  if (!database) return;
  const claim = await writeDeviceClaim(database, deviceId, userId, organizationId);
  await promoteClaimedDevice(claim);
}

/** Explicit links from an existing session must not copy its old organization claim. */
export async function claimDeviceForMember(deviceId: string, userId: string): Promise<boolean> {
  const database = db();
  if (!database) throw new Error("Membership storage unavailable.");
  const claim = await database.transaction(async (tx) => {
    const membership = await lockCurrentMembership(tx, userId);
    return membership ? writeDeviceClaim(tx, deviceId, userId, membership.organizationId) : null;
  });
  if (!claim) return false;
  await promoteClaimedDevice(claim);
  return true;
}

export interface DeviceAccount {
  userId: string;
  organizationId: string;
  email: string;
  plan: Plan;
}

/**
 * The account a claimed device belongs to, or null while it's still anonymous.
 *
 * This is the read the Swift app needs and `isDeviceClaimedBy` can't serve: the
 * app holds a device token and nothing else — no session, no email, no idea
 * whether the browser half of onboarding ever completed. Answering "who am I
 * linked to?" from the token alone is what makes the link loop closeable from
 * the app's side.
 */
/** Unlike the UI convenience read, this distinguishes a missing claim from storage failure. */
export async function readDeviceAccount(deviceId: string, expected?: { userId: string; organizationId: string }): Promise<DeviceAccount | null> {
  const database = db();
  if (!database) throw new Error("Device account storage unavailable.");
  const [row] = await database.select({
    userId: devices.userId, organizationId: devices.organizationId, email: users.email, plan: organizations.plan,
  }).from(devices)
    .leftJoin(users, eq(users.id, devices.userId))
    .leftJoin(organizations, eq(organizations.id, devices.organizationId))
    .where(and(eq(devices.id, deviceId), expected ? and(eq(devices.userId, expected.userId), eq(devices.organizationId, expected.organizationId)) : undefined)).limit(1);
  if (!row || (!row.userId && !row.organizationId)) return null;
  if (!row.userId || !row.organizationId || !row.email || !row.plan) throw new Error("Incomplete device account.");
  return { userId: row.userId, organizationId: row.organizationId, email: row.email, plan: row.plan };
}

export async function deviceAccount(deviceId: string): Promise<DeviceAccount | null> {
  if (!db()) return null;
  try {
    return await readDeviceAccount(deviceId);
  } catch {
    console.error("arca.identity.device_account_failed");
    return null;
  }
}

/** True once a device row exists and is claimed — used to short-circuit a
 *  device already tied to the caller's own account. */
export async function isDeviceClaimedBy(
  deviceId: string,
  organizationId: string,
): Promise<boolean> {
  const database = db();
  if (!database) return false;
  const [row] = await database
    .select()
    .from(devices)
    .where(and(eq(devices.id, deviceId), eq(devices.organizationId, organizationId)))
    .limit(1);
  return Boolean(row);
}

/** Only the holder of the device-row lock may initialize an unclaimed device. */
export function initializeDeviceUser(database: Database, deviceId: string) {
  return database.transaction(async (tx) => {
    await tx.insert(devices).values({ id: deviceId }).onConflictDoNothing({ target: devices.id });
    const [device] = await tx.select({ userId: devices.userId, organizationId: devices.organizationId })
      .from(devices).where(eq(devices.id, deviceId)).for("update");
    if (!device) throw new Error("Device row missing after initialization.");
    if (device.userId && device.organizationId) return { userId: device.userId, claim: null };
    if (device.userId || device.organizationId) throw new Error("Incomplete device claim.");

    // IDs are case-sensitive. Key new synthetic profile accounts by the exact ID,
    // not by an email that lowercases two possible IDs into the same account.
    const email = `dev-${createHash("sha256").update(deviceId).digest("hex").slice(0, 48)}${FREE_TIER_DOMAIN}`;
    let [user] = await tx.select({ id: users.id, organizationId: users.organizationId })
      .from(users).where(eq(users.email, email)).limit(1);
    if (!user) {
      const [{ id: organizationId }] = await tx.insert(organizations).values({ name: email }).returning({ id: organizations.id });
      [user] = await tx.insert(users).values({ email, organizationId })
        .returning({ id: users.id, organizationId: users.organizationId });
    }
    const claim = await writeDeviceClaim(tx, deviceId, user.id, user.organizationId);
    return { userId: claim.userId, claim };
  });
}

/** Returns the device profile owner; query failures never become anonymous claims. */
export async function ensureDeviceUser(deviceId: string): Promise<{ userId: string } | null> {
  const database = db();
  if (!database) return null;
  const { userId, claim } = await initializeDeviceUser(database, deviceId);
  if (claim) await promoteClaimedDevice(claim);
  return { userId };
}
