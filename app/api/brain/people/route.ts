export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { errorResponse, isResponse, parseBody, peopleContext } from "@/lib/people/http";
import { upsertBodySchema } from "@/lib/people/schemas";
import { addEncounter, listPeople, unboundPeoplePages, upsertPerson } from "@/lib/people/store";

// docs/ARCA-PEOPLE.md §6 step 1.
//
// GET  → { people: PersonSummary[], heardOf: unbound people/ pages }
//        ?q= filters by name, company, role, email, slug.
// POST → create-or-match by identity (arca_owner > handle > email > phone),
//        optionally appending the encounter that produced the call, in one
//        transaction. Names never auto-match; same-name rows come back as
//        `suggestions` for the owner to review.

export async function GET(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  try {
    const q = new URL(req.url).searchParams.get("q") ?? undefined;
    const [list, heardOf] = await Promise.all([listPeople(ctx.client, ctx.owner, q), unboundPeoplePages(ctx.client, ctx.owner)]);
    return Response.json({ people: list, heardOf });
  } catch (err) {
    return errorResponse(err, "list");
  }
}

export async function POST(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const body = await parseBody(req, upsertBodySchema);
  if (isResponse(body)) return body;
  try {
    const out = await ctx.client.transaction(async (tx) => {
      const { encounter, ...person } = body;
      const result = await upsertPerson(tx, ctx.owner, person, "trusted");
      const enc = encounter
        ? await addEncounter(tx, ctx.owner, result.person.id, { ...encounter, at: new Date(encounter.at) })
        : null;
      return { ...result, encounter: enc?.encounter ?? null, encounterCreated: enc?.created ?? false };
    });
    return Response.json(out, { status: out.created ? 201 : 200 });
  } catch (err) {
    return errorResponse(err, "upsert");
  }
}
