export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { errorResponse, isResponse, parseBody, peopleContext } from "@/lib/people/http";
import { mergeBodySchema } from "@/lib/people/schemas";
import { mergePeople } from "@/lib/people/store";

// POST { winner, loser } → one person (ARCA-PEOPLE.md §5.4). Identities,
// encounters, entry links, commitments and the loser's page content all move
// to the winner; the loser row stays with merged_into so old links resolve.
export async function POST(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const body = await parseBody(req, mergeBodySchema);
  if (isResponse(body)) return body;
  try {
    const out = await ctx.client.transaction((tx) => mergePeople(tx, ctx.owner, body.winner, body.loser, ctx.userId));
    return Response.json(out);
  } catch (err) {
    return errorResponse(err, "merge");
  }
}
