export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 120;

import { privateCredentials, privateDeviceAccount } from "@/lib/arca/private-credentials";
import { bearerSessionFromRequest } from "@/lib/arca/session";
import { authorizeInvite } from "@/lib/cloud";
import { meterCloud } from "@/lib/cloud-meter";
import { createConnectorHandler } from "@/lib/arca/connectors";

const forward = createConnectorHandler({
  async credentials(req) {
    const identity = await privateCredentials(req);
    if (identity instanceof Response) return identity;
    // An ambient session participates in conflict checks, but only an
    // explicit bearer can authorize connector actions by itself.
    const session = await bearerSessionFromRequest(req);
    if (session) return { sessionEmail: session.email, deviceEmail: null, owner: session.userId, organizationId: session.organizationId };
    if (!identity.account || !identity.deviceId) return { sessionEmail: null, deviceEmail: null };
    const account = await privateDeviceAccount(identity.deviceId, identity.account);
    if (account instanceof Response) return account;
    return { sessionEmail: null, deviceEmail: account.email, owner: account.userId, organizationId: account.organizationId };
  },
  inviteEmail: (req) => authorizeInvite(req)?.email ?? null,
  apiKey: () => process.env.COMPOSIO_API_KEY?.trim(),
  meter: (email) => meterCloud(email, "delegate"),
  fetch: (...args) => fetch(...args),
});

type Ctx = { params: Promise<{ path: string[] }> };
export async function GET(req: Request, ctx: Ctx) { return forward(req, (await ctx.params).path); }
export async function POST(req: Request, ctx: Ctx) { return forward(req, (await ctx.params).path); }
