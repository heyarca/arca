// Resolves the authenticated owner of ARCA Brain records.
// Anonymous provider grants never authorize access to stored records.

import { eq } from "drizzle-orm";

import { deviceIdFromRequest } from "@/lib/arca/device";
import { authorizeInvite, isFreeTier } from "@/lib/cloud";
import { sessionFromRequest } from "@/lib/arca/session";
import { db } from "@/lib/db/client";
import { devices } from "@/lib/db/schema";

const credentials = {
  async sessionUser(req: Request) {
    return (await sessionFromRequest(req).catch(() => null))?.userId ?? null;
  },
  deviceId: deviceIdFromRequest,
  async deviceUser(deviceId: string) {
    const client = db();
    if (!client) return null;
    const [row] = await client.select({ userId: devices.userId }).from(devices).where(eq(devices.id, deviceId)).limit(1);
    return row?.userId ?? null;
  },
  invite: authorizeInvite,
};

export async function resolveOwner(req: Request, verify = credentials): Promise<string | null> {
  const userId = await verify.sessionUser(req);
  if (userId) return `user:${userId}`;

  const deviceId = verify.deviceId(req);
  const linked = deviceId ? await verify.deviceUser(deviceId) : null;
  if (linked) return `user:${linked}`;

  // Preserve invite-owned records, but only under an approved personal invite.
  const invite = verify.invite(req);
  if (invite && !isFreeTier(invite.email)) return `email:${invite.email}`;
  return deviceId ? `device:${deviceId}` : null;
}
