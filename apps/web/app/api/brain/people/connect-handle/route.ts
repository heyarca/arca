export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { and, eq } from "drizzle-orm";

import { connectHandles } from "@/lib/db/schema";
import { normalizeArcaOwner, normalizeHandle } from "@/lib/people/logic";
import { errorResponse, isResponse, parseBody, peopleContext } from "@/lib/people/http";
import { connectHandleBodySchema } from "@/lib/people/schemas";

// ARCA-PEOPLE.md §3: the connect app records which relay owner this brain
// owner is, once it holds both credentials. GET lists the pairings (the web
// shows the user's ring link from it); PUT records one, refreshing the handle
// when the relay owner was renamed (handles are mutable on the relay).
//
// The relay owner id is not verified against the relay here — the relay
// does not expose a way to prove ownership to a third party. The pairing
// only lets this owner's people API recognise "that card is me"; it grants
// nothing on the relay and nothing to anyone else.

export async function GET(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const rows = await ctx.client.select().from(connectHandles).where(eq(connectHandles.owner, ctx.owner));
  return Response.json({ handles: rows.map((r) => ({ handle: r.handle, relayOwnerId: r.relayOwnerId, linkedAt: r.linkedAt.toISOString() })) });
}

export async function PUT(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const body = await parseBody(req, connectHandleBodySchema);
  if (isResponse(body)) return body;
  const handle = normalizeHandle(body.handle);
  const relayOwnerId = normalizeArcaOwner(body.relayOwnerId);
  if (!handle || !relayOwnerId) return Response.json({ error: "invalid handle or relay owner id" }, { status: 400 });
  try {
    await ctx.client
      .insert(connectHandles)
      .values({ owner: ctx.owner, handle, relayOwnerId })
      .onConflictDoUpdate({ target: [connectHandles.owner, connectHandles.relayOwnerId], set: { handle } });
    return Response.json({ handle, relayOwnerId });
  } catch (err) {
    return errorResponse(err, "connect_handle");
  }
}

export async function DELETE(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const relayOwnerId = normalizeArcaOwner(new URL(req.url).searchParams.get("relayOwnerId"));
  if (!relayOwnerId) return Response.json({ error: "relayOwnerId is required" }, { status: 400 });
  await ctx.client
    .delete(connectHandles)
    .where(and(eq(connectHandles.owner, ctx.owner), eq(connectHandles.relayOwnerId, relayOwnerId)));
  return Response.json({ ok: true });
}
