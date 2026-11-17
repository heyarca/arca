import { deviceIdFromRequest } from "../arca/device.ts";
import { deviceAccount } from "../arca/identity.ts";

/** userId for a claimed device token, else null. Same token the Teams app uses (x-arca-device / Bearer). */
export async function maxUserFromRequest(request: Request): Promise<{ userId: string; deviceId: string } | null> {
  const deviceId = deviceIdFromRequest(request);
  if (!deviceId) return null;
  const acct = await deviceAccount(deviceId);
  return acct ? { userId: acct.userId, deviceId } : null;
}
