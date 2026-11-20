import { eq } from "drizzle-orm";
import { deviceIdFromRequest } from "@/lib/arca/device";
import { readDeviceAccount } from "@/lib/arca/identity";
import { sessionFromRequest } from "@/lib/arca/session";
import { db } from "@/lib/db/client";
import { devices } from "@/lib/db/schema";

type DeviceClaim = { userId: string; organizationId: string };
const authError = (error: string, status: number) => Response.json({ error }, { status, headers: { "cache-control": "no-store" } });
const unavailable = () => authError("unavailable", 503);
const conflict = () => authError("account_identity_conflict", 403);

/** Read only the link needed for authorization, not either account's personal data. */
async function deviceClaim(deviceId: string): Promise<DeviceClaim | null> {
  const database = db();
  if (!database) throw new Error("Device account storage unavailable.");
  const [row] = await database.select({ userId: devices.userId, organizationId: devices.organizationId })
    .from(devices).where(eq(devices.id, deviceId)).limit(1);
  if (!row || (!row.userId && !row.organizationId)) return null;
  if (!row.userId || !row.organizationId) throw new Error("Incomplete device account.");
  return { userId: row.userId, organizationId: row.organizationId };
}

const verified = { session: sessionFromRequest, deviceId: deviceIdFromRequest, account: deviceClaim };

/** Private requests may use either credential but cannot mix different account owners. */
export async function privateCredentials(req: Request, verify = verified) {
  const session = await verify.session(req);
  const deviceId = verify.deviceId(req);
  try {
    const account = deviceId ? await verify.account(deviceId) : null;
    if (session && account && session.userId !== account.userId) return conflict();
    return { session, deviceId, account };
  } catch {
    console.error("arca.private.device_lookup_failed");
    return unavailable();
  }
}

/** Only routes that need name/plan details read them after resolving the private principal. */
export async function privateDeviceAccount(deviceId: string, claim: DeviceClaim) {
  try {
    const account = await readDeviceAccount(deviceId, claim);
    return account ?? conflict();
  } catch {
    console.error("arca.private.device_account_failed");
    return unavailable();
  }
}
