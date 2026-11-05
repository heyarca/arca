export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { and, desc, eq, isNull } from "drizzle-orm";

import { resolveOwner } from "@/lib/brain/owner";
import { db } from "@/lib/db/client";
import { memoryEntries, memoryPages, memoryViews } from "@/lib/db/schema";
import { UUID_RE } from "@/lib/people/http";
import { peopleDb, personDetail } from "@/lib/people/store";

const MAX_BUFFER = 40;
const MAX_PAGES = 60;

// docs/ARCA-BRAIN.md §4 — everything a chat system prompt needs, in one call.
export async function GET(req: Request): Promise<Response> {
  const client = db();
  if (!client) return Response.json({ error: "ARCA Brain has no database configured" }, { status: 503 });

  const owner = await resolveOwner(req);
  if (!owner) return Response.json({ error: "unauthorized" }, { status: 401 });

  let latest: Date | null = null;
  const track = (d: Date) => {
    if (!latest || d > latest) latest = d;
  };

  const viewRows = await client.select().from(memoryViews).where(eq(memoryViews.owner, owner));
  const views = { essentials: "", threads: "", recent: "" } as Record<string, string>;
  for (const v of viewRows) {
    views[v.name] = v.body;
    track(v.updatedAt);
  }

  const bufferRows = await client
    .select({ text: memoryEntries.text, source: memoryEntries.source, createdAt: memoryEntries.createdAt })
    .from(memoryEntries)
    .where(
      and(eq(memoryEntries.owner, owner), isNull(memoryEntries.consolidatedAt), isNull(memoryEntries.deletedAt)),
    )
    .orderBy(desc(memoryEntries.createdAt))
    .limit(MAX_BUFFER);
  bufferRows.forEach((e) => track(e.createdAt));

  const pageRows = await client
    .select({
      slug: memoryPages.slug,
      title: memoryPages.title,
      summary: memoryPages.summary,
      updatedAt: memoryPages.updatedAt,
    })
    .from(memoryPages)
    .where(eq(memoryPages.owner, owner))
    .orderBy(desc(memoryPages.updatedAt))
    .limit(MAX_PAGES);
  pageRows.forEach((p) => track(p.updatedAt));

  // ARCA-PEOPLE §6 step 3: `?person=<id>` adds that person's record — the
  // context a chat needs when the user asks about, or is about to meet, them.
  const personParam = new URL(req.url).searchParams.get("person")?.trim() ?? "";
  let person: Record<string, unknown> | undefined;
  if (personParam && UUID_RE.test(personParam)) {
    const peopleClient = await peopleDb();
    const userId = owner.startsWith("user:") ? owner.slice(5) : null;
    const detail = peopleClient ? await personDetail(peopleClient, owner, personParam, userId) : null;
    if (detail) {
      const p = detail.person;
      // The person is part of this context, so a profile edit, a new
      // meeting, or a rewritten page must move updatedAt too.
      track(p.updatedAt);
      if (p.lastMetAt) track(p.lastMetAt);
      if (detail.page) track(new Date(detail.page.updatedAt));
      for (const e of detail.entries) track(new Date(e.createdAt));
      person = {
        id: p.id,
        slug: p.slug,
        name: p.name,
        company: p.company,
        role: p.role,
        bio: p.bio,
        emails: p.emails,
        phones: p.phones,
        recordingConsent: p.recordingConsent,
        encounters: detail.encounters.slice(0, 10).map((e) => ({ at: e.at.toISOString(), place: e.place, via: e.via })),
        page: detail.page,
        entries: detail.entries.slice(0, 20),
        // Capped like encounters and entries: this goes into a chat prompt.
        commitments: { open: detail.commitments.open.slice(0, 10), proposed: detail.commitments.proposed.slice(0, 10) },
      };
    }
  }

  return Response.json({
    ...(person ? { person } : {}),
    views,
    buffer: bufferRows.map((e) => ({ text: e.text, source: e.source, createdAt: e.createdAt.toISOString() })),
    pages: pageRows.map((p) => ({
      slug: p.slug,
      title: p.title,
      summary: p.summary,
      updatedAt: p.updatedAt.toISOString(),
    })),
    updatedAt: (latest ?? new Date(0)).toISOString(),
  });
}
