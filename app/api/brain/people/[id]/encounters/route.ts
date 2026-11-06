export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { errorResponse, isResponse, parseBody, peopleContext, UUID_RE } from "@/lib/people/http";
import { encounterInputSchema } from "@/lib/people/schemas";
import { addEncounter, PeopleError, resolveLive } from "@/lib/people/store";

type Ctx = { params: Promise<{ id: string }> };

// POST → append one meeting. A replay with the same (source, sourceRef) is
// answered with the existing encounter (200) instead of a second row (201).
export async function POST(req: Request, { params }: Ctx): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const { id } = await params;
  if (!UUID_RE.test(id)) return Response.json({ error: "not found" }, { status: 404 });
  const body = await parseBody(req, encounterInputSchema);
  if (isResponse(body)) return body;
  try {
    const out = await ctx.client.transaction(async (tx) => {
      const person = await resolveLive(tx, ctx.owner, id);
      if (!person) throw new PeopleError(404, "not found");
      return addEncounter(tx, ctx.owner, person.id, { ...body, at: new Date(body.at) });
    });
    return Response.json(out, { status: out.created ? 201 : 200 });
  } catch (err) {
    return errorResponse(err, "encounter");
  }
}
