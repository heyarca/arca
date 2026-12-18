export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { errorResponse, isResponse, parseBody, peopleContext, UUID_RE } from "@/lib/people/http";
import { conversationBodySchema } from "@/lib/people/schemas-conversation";
import { recordConversation } from "@/lib/people/writers";

type Ctx = { params: Promise<{ id: string }> };

// POST → one arca-connect conversation summary for a known person
// (ARCA-PEOPLE.md §6 steps 2b, 2c). Writes the encounter, the person-linked
// facts, and "me" promises as commitments — unless the person said "no" to
// being remembered, in which case only the encounter is kept (§5.1).
// Idempotent on conversationId: a replay writes nothing new.
export async function POST(req: Request, { params }: Ctx): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const { id } = await params;
  if (!UUID_RE.test(id)) return Response.json({ error: "not found" }, { status: 404 });
  const body = await parseBody(req, conversationBodySchema);
  if (isResponse(body)) return body;
  try {
    const out = await ctx.client.transaction((tx) =>
      recordConversation(tx, ctx.owner, ctx.userId, id, { ...body, startedAt: new Date(body.startedAt) }),
    );
    return Response.json(out);
  } catch (err) {
    return errorResponse(err, "conversation");
  }
}
