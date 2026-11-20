import { createHash } from "node:crypto";
import { and, eq } from "drizzle-orm";

import { signGrant, verifyGrant } from "@/lib/beta";
import { authorizeInvite, enrollmentEmail, FREE_TIER_DOMAIN, parseInvite } from "@/lib/cloud";
import { db } from "@/lib/db/client";
import type { DbTransaction } from "@/lib/db/lock";
import { devices, organizations, users } from "@/lib/db/schema";

const WIRE_FORM = /^m1-([0-9a-f]{32})-(free|[0-9a-f]{24})@arca\.device$/;
const ISSUED_DEVICE = /^[a-zA-Z0-9_-]{16}$/;
type Claim = { deviceId: string; tag: string };
export type ProviderAuth = { email: string; binding?: Claim };

type ClaimReader = DbTransaction | NonNullable<ReturnType<typeof db>>;

async function currentClaim(database: ClaimReader, deviceId: string) {
  const [claim] = await database
    .select({ user: users.id, org: organizations.id, epoch: devices.maxClaimEpoch, since: devices.claimedAt, plan: organizations.plan })
    .from(devices)
    .innerJoin(users, and(eq(devices.userId, users.id), eq(devices.organizationId, users.organizationId)))
    .innerJoin(organizations, eq(users.organizationId, organizations.id))
    .where(eq(devices.id, deviceId))
    .limit(1);
  if (!claim?.since) return null;
  const tag = createHash("sha256").update(JSON.stringify([claim.user, claim.org, claim.epoch])).digest("hex").slice(0, 24);
  return { tag, paid: claim.plan === "pro" || claim.plan === "team" };
}

export async function issueProviderGrant(deviceId: string, days: number) {
  const database = db();
  if (!database || !ISSUED_DEVICE.test(deviceId)) throw new Error("enrollment identity unavailable");
  const claim = await currentClaim(database, deviceId);
  const wire = `m1-${Buffer.from(deviceId).toString("hex")}-${claim?.tag ?? "free"}${FREE_TIER_DOMAIN}`;
  return signGrant(wire, days, "metered-provider");
}

function providerWire(request: Request) {
  return parseInvite(request.headers.get("x-arca-token") ?? request.headers.get("x-api-key"));
}

export function authorizeProvider(request: Request): ProviderAuth | null {
  const parsed = providerWire(request);
  const fields = parsed && WIRE_FORM.exec(parsed.email);
  if (!fields) return authorizeInvite(request);
  const [, encodedDevice, tag] = fields;
  const deviceId = Buffer.from(encodedDevice, "hex").toString("utf8");
  if (!ISSUED_DEVICE.test(deviceId)) return null;
  try {
    return parsed && verifyGrant(parsed.email, parsed.exp, parsed.sig, "metered-provider")
      ? { email: enrollmentEmail(deviceId), binding: { deviceId, tag } }
      : null;
  } catch {
    return null;
  }
}

/** Renewal ownership is proved via d1, not via the old provider grant. */
export function existingProviderDevice(email: string): string | null {
  const fields = WIRE_FORM.exec(email);
  return fields ? Buffer.from(fields[1], "hex").toString("utf8") : null;
}

export async function checkProviderBinding(tx: DbTransaction, binding: Claim): Promise<"free" | "paid" | "stale"> {
  const claim = await currentClaim(tx, binding.deviceId);
  if (binding.tag === "free") return "free";
  if (claim?.tag !== binding.tag) return "stale";
  return claim.paid ? "paid" : "free";
}
