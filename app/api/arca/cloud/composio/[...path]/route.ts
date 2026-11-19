export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 120;

import { deviceIdFromRequest } from "@/lib/arca/device";
import { deviceAccount } from "@/lib/arca/identity";
import { verifySession } from "@/lib/arca/session";
import { authorizeInvite } from "@/lib/cloud";
import { meterCloud } from "@/lib/cloud-meter";
import { createConnectorHandler } from "@/lib/arca/connectors";

const forward = createConnectorHandler({
  async sessionEmail(req) {
    // Provider actions require an explicit credential, not ambient browser cookies.
    const bearer = req.headers.get("authorization");
    if (!bearer?.toLowerCase().startsWith("bearer ")) return null;
    return (await verifySession(bearer.slice(7).trim()))?.email ?? null;
  },
  inviteEmail: (req) => authorizeInvite(req)?.email ?? null,
  async deviceEmail(req) {
    const id = deviceIdFromRequest(req);
    return id ? (await deviceAccount(id))?.email ?? null : null;
  },
  apiKey: () => process.env.COMPOSIO_API_KEY?.trim(),
  meter: (email) => meterCloud(email, "delegate"),
  fetch: (...args) => fetch(...args),
});

type Ctx = { params: Promise<{ path: string[] }> };
export async function GET(req: Request, ctx: Ctx) { return forward(req, (await ctx.params).path); }
export async function POST(req: Request, ctx: Ctx) { return forward(req, (await ctx.params).path); }
