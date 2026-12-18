import { privateCredentials } from "@/lib/arca/private-credentials";
import { authorizeInvite, isFreeTier } from "@/lib/cloud";

const credentials = { resolve: privateCredentials, invite: authorizeInvite };

/** Provider-only grants do not authorize access to persistent records. */
export async function resolveOwner(req: Request, verify = credentials): Promise<string | Response> {
  const identity = await verify.resolve(req);
  if (identity instanceof Response) return identity;
  const userId = identity.session?.userId ?? identity.account?.userId;
  if (userId) return `user:${userId}`;
  const invite = verify.invite(req);
  if (invite && !isFreeTier(invite.email)) return `email:${invite.email}`;
  if (identity.deviceId) return `device:${identity.deviceId}`;
  return Response.json({ error: "unauthorized" }, { status: 401 });
}
