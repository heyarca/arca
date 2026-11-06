export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { errorResponse, isResponse, parseBody, peopleContext, UUID_RE } from "@/lib/people/http";
import { patchBodySchema } from "@/lib/people/schemas";
import { patchPerson, personDetail } from "@/lib/people/store";

type Ctx = { params: Promise<{ id: string }> };

// GET → "what do I know about X" in one call (ARCA-PEOPLE.md definition of
// done #5): profile, encounters, bound page, linked entries, commitments
// split open / proposed / closed, and same-name suggestions. A merged id
// resolves to the person it was merged into.
export async function GET(req: Request, { params }: Ctx): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const { id } = await params;
  if (!UUID_RE.test(id)) return Response.json({ error: "not found" }, { status: 404 });
  try {
    const detail = await personDetail(ctx.client, ctx.owner, id, ctx.userId);
    if (!detail) return Response.json({ error: "not found" }, { status: 404 });
    return Response.json(detail);
  } catch (err) {
    return errorResponse(err, "detail");
  }
}

// PATCH → the owner correcting their own record. The slug never changes.
export async function PATCH(req: Request, { params }: Ctx): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const { id } = await params;
  if (!UUID_RE.test(id)) return Response.json({ error: "not found" }, { status: 404 });
  const body = await parseBody(req, patchBodySchema);
  if (isResponse(body)) return body;
  try {
    const person = await ctx.client.transaction((tx) => patchPerson(tx, ctx.owner, id, body));
    return Response.json({ person });
  } catch (err) {
    return errorResponse(err, "patch");
  }
}
