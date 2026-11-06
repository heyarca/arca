export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { and, eq, ilike, inArray, isNull, or, sql } from "drizzle-orm";

import { resolveOwner } from "@/lib/brain/owner";
import { db } from "@/lib/db/client";
import { memoryEntries, memoryEntryPeople, memoryPages } from "@/lib/db/schema";
import { UUID_RE } from "@/lib/people/http";
import { peopleDb, resolveLive } from "@/lib/people/store";

const MAX_RESULTS = 20;

// docs/ARCA-BRAIN.md §4 — ILIKE, not pgvector (that's v2). Korean text
// doesn't tokenize well for full-text search anyway, so substring is fine.
// `?person=<id>` (ARCA-PEOPLE §6 step 3) scopes both lists to one person.
export async function GET(req: Request): Promise<Response> {
  const client = db();
  if (!client) return Response.json({ error: "ARCA Brain has no database configured" }, { status: 503 });

  const owner = await resolveOwner(req);
  if (!owner) return Response.json({ error: "unauthorized" }, { status: 401 });

  const params = new URL(req.url).searchParams;
  const q = params.get("q")?.trim() ?? "";
  const personParam = params.get("person")?.trim() ?? "";
  if (!q && !personParam) return Response.json({ pages: [], entries: [] });
  const pattern = `%${q}%`;

  // ARCA-PEOPLE §6 step 3: `person=<id>` narrows to that person's bound page
  // and the entries linked to them. With no `q`, it lists those.
  let personId: string | null = null;
  let personSlug: string | null = null;
  if (personParam) {
    const peopleClient = UUID_RE.test(personParam) ? await peopleDb() : null;
    const live = peopleClient ? await resolveLive(peopleClient, owner, personParam) : null;
    if (!live) return Response.json({ pages: [], entries: [] });
    personId = live.id;
    personSlug = live.slug;
  }
  const textMatch = (col: Parameters<typeof ilike>[0]) => (q ? ilike(col, pattern) : sql`true`);

  const pages = await client
    .select({
      slug: memoryPages.slug,
      title: memoryPages.title,
      summary: memoryPages.summary,
      updatedAt: memoryPages.updatedAt,
    })
    .from(memoryPages)
    .where(
      and(
        eq(memoryPages.owner, owner),
        personId ? or(eq(memoryPages.personId, personId), eq(memoryPages.slug, personSlug!)) : undefined,
        or(textMatch(memoryPages.title), textMatch(memoryPages.summary), textMatch(memoryPages.body)),
      ),
    )
    .limit(MAX_RESULTS);

  const entries = await client
    .select({
      id: memoryEntries.id,
      text: memoryEntries.text,
      source: memoryEntries.source,
      createdAt: memoryEntries.createdAt,
    })
    .from(memoryEntries)
    .where(
      and(
        eq(memoryEntries.owner, owner),
        isNull(memoryEntries.deletedAt),
        textMatch(memoryEntries.text),
        personId
          ? inArray(
              memoryEntries.id,
              client.select({ id: memoryEntryPeople.entryId }).from(memoryEntryPeople).where(eq(memoryEntryPeople.personId, personId)),
            )
          : undefined,
      ),
    )
    .limit(MAX_RESULTS);

  return Response.json({
    pages: pages.map((p) => ({ ...p, updatedAt: p.updatedAt.toISOString() })),
    entries: entries.map((e) => ({ ...e, createdAt: e.createdAt.toISOString() })),
  });
}
