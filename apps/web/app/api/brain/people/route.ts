export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { eq } from "drizzle-orm";

import { people } from "@/lib/db/schema";
import { errorResponse, isResponse, parseBody, peopleContext } from "@/lib/people/http";
import { upsertBodySchema } from "@/lib/people/schemas";
import { addEncounter, listPeople, PEOPLE_PAGE_SIZE, summarize, unboundPeoplePages, upsertPerson } from "@/lib/people/store";

// docs/ARCA-PEOPLE.md §6 step 1.
//
// GET  → { people: PersonSummary[], nextOffset, heardOf: unbound people/ pages }
//        ?q= filters by name, company, role, email, slug (in SQL, so every
//        person is searchable); ?offset= pages, PEOPLE_PAGE_SIZE at a time.
// POST → create-or-match by identity (arca_owner > handle > email > phone),
//        optionally appending the encounter that produced the call, in one
//        transaction. Names never auto-match; same-name rows come back as
//        `suggestions` for the owner to review.

export async function GET(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  try {
    const params = new URL(req.url).searchParams;
    const q = params.get("q") ?? undefined;
    const offset = Math.max(0, Math.min(100_000, Number.parseInt(params.get("offset") ?? "0", 10) || 0));
    const [page, heardOf] = await Promise.all([
      listPeople(ctx.client, ctx.owner, q, offset, PEOPLE_PAGE_SIZE),
      unboundPeoplePages(ctx.client, ctx.owner),
    ]);
    return Response.json({ ...page, heardOf });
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
      // Same shape as a list entry, read after the encounter's rollup, so a
      // client decodes one person type everywhere.
      const live = (await tx.select().from(people).where(eq(people.id, result.person.id)).limit(1))[0];
      return {
        ...result,
        person: await summarize(tx, ctx.owner, live),
        encounter: enc?.encounter ?? null,
        encounterCreated: enc?.created ?? false,
      };
    });
    return Response.json(out, { status: out.created ? 201 : 200 });
  } catch (err) {
    return errorResponse(err, "upsert");
  }
}
