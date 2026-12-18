export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { errorResponse, isResponse, parseBody, peopleContext, UUID_RE } from "@/lib/people/http";
import { bindPageBodySchema } from "@/lib/people/schemas";
import { bindPage } from "@/lib/people/store";

type Ctx = { params: Promise<{ id: string }> };

// POST { slug } → "this is …": binds an unbound people/ page that
// consolidation wrote from a name to a real person (ARCA-PEOPLE.md §5.2).
// If the person already has a page, the two pages merge into theirs.
export async function POST(req: Request, { params }: Ctx): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const { id } = await params;
  if (!UUID_RE.test(id)) return Response.json({ error: "not found" }, { status: 404 });
  const body = await parseBody(req, bindPageBodySchema);
  if (isResponse(body)) return body;
  try {
    const person = await ctx.client.transaction((tx) => bindPage(tx, ctx.owner, id, body.slug));
    return Response.json({ person });
  } catch (err) {
    return errorResponse(err, "bind_page");
  }
}
