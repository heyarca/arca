import { privateCredentials } from "../arca/private-credentials.ts";

/** Max requires a claimed device; a session cannot override its owner. */
export async function maxUserFromRequest(request: Request): Promise<{ userId: string; deviceId: string } | null | Response> {
  const identity = await privateCredentials(request);
  if (identity instanceof Response) return identity;
  return identity.account && identity.deviceId ? { userId: identity.account.userId, deviceId: identity.deviceId } : null;
}
