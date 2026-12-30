// Consolidation: buffer entries -> wiki pages + aggregate views, one forced
// tool call per owner. docs/ARCA-BRAIN.md §5.

import { compatClient } from "@/lib/anthropic-compat";
import { and, asc, eq, inArray, isNull, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { memoryEntries, memoryEntryPeople, memoryPages, memoryRuns, memoryViews, people } from "@/lib/db/schema";
import { isDue, sanitizeWriteMemory, type WriteMemoryOutput } from "@/lib/brain/logic";
import { buildConsolidateUserMessage, CONSOLIDATE_SYSTEM_PROMPT } from "@/lib/brain/prompt";
import { guardBoundDeletes, renderPeopleIndex } from "@/lib/people/logic";
import { ensurePeopleSchema } from "@/lib/people/schema-bootstrap";

type DbClient = NonNullable<ReturnType<typeof db>>;

// 60 entries fit one reply comfortably; 200 overflowed the output budget and
// came back as an empty tool call that was then treated as success.
const MAX_PENDING_ENTRIES = 40;
const MAX_RECENT_PAGES = 25;
const MAX_RECENT_PAGES_CHARS = 40_000;
// One owner takes 2–5 minutes; the cron function has 300s. Run a few owners
// at once and let the rest wait for the next hour rather than time out.
export const MAX_OWNERS_PER_CRON_RUN = 5;
// Each index line is ~40 chars; 300 people is ~12k chars, well under the
// page-body budget, and an owner who has met more than that gets the most
// recent 300 — older people still keep their bound pages.
const MAX_PEOPLE_INDEX = 300;

const WRITE_MEMORY_TOOL = {
  name: "write_memory",
  description:
    "Rewrite ARCA's concept pages and aggregate views from the current buffer of memory entries.",
  input_schema: {
    type: "object",
    properties: {
      pages: {
        type: "array",
        description: "Pages to create or fully rewrite.",
        items: {
          type: "object",
          properties: {
            slug: { type: "string" },
            title: { type: "string" },
            summary: { type: "string" },
            body: { type: "string" },
            edges: { type: "array", items: { type: "string" } },
            origin_date: { type: "string", description: "YYYY-MM-DD, or omit if unknown" },
          },
          required: ["slug", "title", "summary", "body", "edges"],
        },
      },
      views: {
        type: "object",
        description: "Only include a key when it changed; omit to leave it as-is.",
        properties: {
          essentials: { type: "string" },
          threads: { type: "string" },
          recent: { type: "string" },
        },
      },
      delete_slugs: {
        type: "array",
        items: { type: "string" },
        description: "Existing slugs to remove.",
      },
    },
    required: ["pages", "views", "delete_slugs"],
  },
};

export interface ConsolidateResult {
  owner: string;
  entries: number;
  pagesWritten: number;
  ok: boolean;
  error?: string;
}

function model(): string {
  return process.env.ANTHROPIC_MODEL?.trim() || "claude-sonnet-5";
}

async function pendingStats(
  client: DbClient,
  owner: string,
): Promise<{ count: number; oldest: Date | null }> {
  const [row] = await client
    .select({
      count: sql<number>`count(*)`,
      oldest: sql<string | null>`min(${memoryEntries.createdAt})`,
    })
    .from(memoryEntries)
    .where(
      and(eq(memoryEntries.owner, owner), isNull(memoryEntries.consolidatedAt), isNull(memoryEntries.deletedAt)),
    );
  return { count: Number(row?.count ?? 0), oldest: row?.oldest ? new Date(row.oldest) : null };
}

/** Owners with at least one pending entry that meets the due rule, oldest
 *  pending first — so a cron run under the 20-owner cap favors whoever has
 *  waited longest. */
async function dueOwners(client: DbClient, now: Date): Promise<string[]> {
  const rows = await client
    .select({
      owner: memoryEntries.owner,
      count: sql<number>`count(*)`,
      oldest: sql<string>`min(${memoryEntries.createdAt})`,
      urgent: sql<boolean>`bool_or(${memoryEntries.source} = 'brain' and ${memoryEntries.sourceRef} like 'promote:%')`,
    })
    .from(memoryEntries)
    .where(and(isNull(memoryEntries.consolidatedAt), isNull(memoryEntries.deletedAt)))
    .groupBy(memoryEntries.owner);

  return rows
    .filter((row) => isDue(Number(row.count), new Date(row.oldest), now, Boolean(row.urgent)))
    .sort((a, b) => new Date(a.oldest).getTime() - new Date(b.oldest).getTime())
    .map((row) => row.owner);
}

interface PeopleIndexLoad {
  index: { slug: string; name: string; company: string | null; aliases: string[] }[];
  slugByPerson: Map<string, string>;
  /** Slugs of pages already bound to a person — never deletable. */
  boundSlugs: Set<string>;
}

/** Live people for `owner`, most recently met first, capped so a large CRM
 *  cannot crowd the buffer out of the prompt. Aliases are the other names
 *  merged into each person, so "CS Kim" still points at people/kim-cs. */
async function loadPeopleIndex(client: DbClient, owner: string): Promise<PeopleIndexLoad> {
  await ensurePeopleSchema();
  const live = await client
    .select({ id: people.id, slug: people.slug, name: people.name, company: people.company })
    .from(people)
    .where(and(eq(people.owner, owner), isNull(people.mergedInto)))
    .orderBy(sql`${people.lastMetAt} desc nulls last`)
    .limit(MAX_PEOPLE_INDEX);
  // Every merged row's name is an alias of its live root, however many
  // merges deep (a → b → c makes "a" an alias of c, not of retired b).
  const merged = await client
    .select({ id: people.id, name: people.name, into: people.mergedInto })
    .from(people)
    .where(and(eq(people.owner, owner), sql`${people.mergedInto} is not null`));
  const parent = new Map(merged.map((m) => [m.id, m.into!]));
  const root = (id: string) => {
    let cur = id;
    for (let hop = 0; hop < 16 && parent.has(cur); hop++) cur = parent.get(cur)!;
    return cur;
  };
  const aliases = new Map<string, string[]>();
  for (const m of merged) {
    const r = root(m.id);
    const list = aliases.get(r) ?? [];
    if (!list.includes(m.name)) list.push(m.name);
    aliases.set(r, list);
  }
  const bound = await client
    .select({ slug: memoryPages.slug })
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), sql`${memoryPages.personId} is not null`));
  // Slugs for routing come from every live person, not only the capped
  // index shown to the model: a linked entry about someone met long ago
  // must still carry its tag.
  const allLive = await client
    .select({ id: people.id, slug: people.slug })
    .from(people)
    .where(and(eq(people.owner, owner), isNull(people.mergedInto)));
  const slugByPerson = new Map(allLive.map((p) => [p.id, p.slug]));
  // A link to a retired row routes to the live root's slug.
  for (const m of merged) {
    const s = slugByPerson.get(root(m.id));
    if (s) slugByPerson.set(m.id, s);
  }
  return {
    index: live.map((p) => ({ slug: p.slug, name: p.name, company: p.company, aliases: aliases.get(p.id) ?? [] })),
    slugByPerson,
    boundSlugs: new Set(bound.map((b) => b.slug)),
  };
}

async function consolidateOwner(client: DbClient, anthropic: ReturnType<typeof compatClient>, owner: string): Promise<ConsolidateResult> {
  const pending = await client
    .select({
      id: memoryEntries.id,
      text: memoryEntries.text,
      source: memoryEntries.source,
      createdAt: memoryEntries.createdAt,
    })
    .from(memoryEntries)
    .where(
      and(eq(memoryEntries.owner, owner), isNull(memoryEntries.consolidatedAt), isNull(memoryEntries.deletedAt)),
    )
    .orderBy(asc(memoryEntries.createdAt))
    .limit(MAX_PENDING_ENTRIES);

  if (pending.length === 0) {
    return { owner, entries: 0, pagesWritten: 0, ok: true };
  }

  const startedAt = new Date();
  const cutoff = pending.reduce((max, e) => (e.createdAt > max ? e.createdAt : max), pending[0].createdAt);

  try {
    const viewByName = new Map<string, string>();
    for (const v of await client.select().from(memoryViews).where(eq(memoryViews.owner, owner))) {
      viewByName.set(v.name, v.body);
    }

    const allPages = await client
      .select({ slug: memoryPages.slug, title: memoryPages.title, summary: memoryPages.summary })
      .from(memoryPages)
      .where(eq(memoryPages.owner, owner));
    const existingSlugs = allPages.map((p) => p.slug);

    const recentPageRows = await client
      .select({ slug: memoryPages.slug, title: memoryPages.title, body: memoryPages.body })
      .from(memoryPages)
      .where(eq(memoryPages.owner, owner))
      .orderBy(sql`${memoryPages.updatedAt} desc`)
      .limit(MAX_RECENT_PAGES);

    let charBudget = MAX_RECENT_PAGES_CHARS;
    const recentPages: { slug: string; title: string; body: string }[] = [];
    for (const page of recentPageRows) {
      if (charBudget <= 0) break;
      const body = page.body.length > charBudget ? page.body.slice(0, charBudget) : page.body;
      recentPages.push({ slug: page.slug, title: page.title, body });
      charBudget -= body.length;
    }

    // ARCA-PEOPLE §5.7: the model sees who the owner has actually met, and
    // which entries a human linked to which person, so it files them on that
    // person's one bound page instead of inventing a second people/ slug.
    const { index: peopleRows, slugByPerson, boundSlugs } = await loadPeopleIndex(client, owner);
    const linkRows =
      pending.length > 0
        ? await client
            .select({ entryId: memoryEntryPeople.entryId, personId: memoryEntryPeople.personId })
            .from(memoryEntryPeople)
            .where(inArray(memoryEntryPeople.entryId, pending.map((e) => e.id)))
        : [];
    const peopleByEntry = new Map<string, string[]>();
    for (const l of linkRows) {
      const slug = slugByPerson.get(l.personId);
      if (!slug) continue;
      const list = peopleByEntry.get(l.entryId) ?? [];
      if (!list.includes(slug)) list.push(slug);
      peopleByEntry.set(l.entryId, list);
    }

    const userMessage = buildConsolidateUserMessage({
      views: {
        essentials: viewByName.get("essentials") ?? "",
        threads: viewByName.get("threads") ?? "",
        recent: viewByName.get("recent") ?? "",
      },
      pageIndex: allPages,
      recentPages,
      bufferEntries: pending.map((e) => ({ ...e, people: peopleByEntry.get(e.id) })),
      cutoff,
      peopleIndex: renderPeopleIndex(peopleRows),
    });

    const response = await anthropic.messages.create({
      model: model(),
      max_tokens: 16000,
      system: CONSOLIDATE_SYSTEM_PROMPT,
      tools: [WRITE_MEMORY_TOOL],
      tool_choice: { type: "tool", name: "write_memory" },
      messages: [{ role: "user", content: userMessage }],
    });

    if (response.stop_reason === "max_tokens") {
      throw new Error("write_memory output truncated at max_tokens; batch left pending");
    }
    const toolUse = response.content.find((block: { type: string }) => block.type === "tool_use");
    if (!toolUse || toolUse.type !== "tool_use") {
      throw new Error("Anthropic response had no write_memory tool_use block");
    }

    const sanitized = sanitizeWriteMemory(toolUse.input as WriteMemoryOutput, existingSlugs);
    const guarded = guardBoundDeletes(sanitized.deleteSlugs, boundSlugs);
    sanitized.deleteSlugs = guarded.deleteSlugs;
    sanitized.errors.push(...guarded.errors);
    const wroteNothing = sanitized.pages.length === 0 && Object.keys(sanitized.views).length === 0;
    if (wroteNothing && pending.length >= 5) {
      // A real batch that files nothing is a failed call, not a quiet day;
      // leaving it pending is what lets the next run retry it.
      throw new Error(`model wrote no pages or views for ${pending.length} entries; batch left pending`);
    }

    await client.transaction(async (tx) => {
      // The model took minutes. If the owner erased or forgot any of these entries meanwhile, what it
      // wrote from them must not be saved. The lock makes an erase that starts now wait for this save.
      const kept = await tx.select({ id: memoryEntries.id }).from(memoryEntries)
        .where(and(eq(memoryEntries.owner, owner), inArray(memoryEntries.id, pending.map((e) => e.id)), isNull(memoryEntries.deletedAt)))
        .orderBy(asc(memoryEntries.id)).for("no key update");
      if (kept.length !== pending.length) throw new Error("entries were removed meanwhile; nothing saved");

      // Live people only: a retired row maps to its root's slug too, and must
      // never become the binding of a newly written page.
      const liveIds = new Set((await tx.select({ id: people.id }).from(people)
        .where(and(eq(people.owner, owner), isNull(people.mergedInto)))).map((r) => r.id));
      const personBySlug = new Map<string, string>();
      for (const [id, slug] of slugByPerson) if (liveIds.has(id)) personBySlug.set(slug, id);
      for (const page of sanitized.pages) {
        await tx
          .insert(memoryPages)
          .values({
            owner,
            slug: page.slug,
            title: page.title,
            summary: page.summary,
            body: page.body,
            edges: page.edges,
            originDate: page.origin_date ? new Date(page.origin_date) : null,
            updatedAt: new Date(),
            // First write of a met person's page binds it. On conflict the
            // `set` below leaves person_id alone, so a rewrite never unbinds.
            personId: personBySlug.get(page.slug) ?? null,
          })
          .onConflictDoUpdate({
            target: [memoryPages.owner, memoryPages.slug],
            set: {
              title: page.title,
              summary: page.summary,
              body: page.body,
              edges: page.edges,
              originDate: page.origin_date ? new Date(page.origin_date) : null,
              updatedAt: new Date(),
            },
          });
      }

      for (const [name, body] of Object.entries(sanitized.views)) {
        await tx
          .insert(memoryViews)
          .values({ owner, name, body, updatedAt: new Date() })
          .onConflictDoUpdate({
            target: [memoryViews.owner, memoryViews.name],
            set: { body, updatedAt: new Date() },
          });
      }

      if (sanitized.deleteSlugs.length > 0) {
        for (const slug of sanitized.deleteSlugs) {
          await tx.delete(memoryPages).where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, slug)));
        }
      }

      await tx
        .update(memoryEntries)
        .set({ consolidatedAt: new Date() })
        // By id: a Date drops the microseconds, so comparing times left the newest entry pending.
        .where(inArray(memoryEntries.id, kept.map((e) => e.id)));
    });

    const error = sanitized.errors.length > 0 ? sanitized.errors.join("; ") : undefined;
    await client.insert(memoryRuns).values({
      owner,
      startedAt,
      finishedAt: new Date(),
      entriesCount: pending.length,
      pagesWritten: sanitized.pages.length,
      ok: true,
      error,
    });

    return { owner, entries: pending.length, pagesWritten: sanitized.pages.length, ok: true, error };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    await client
      .insert(memoryRuns)
      .values({
        owner,
        startedAt,
        finishedAt: new Date(),
        entriesCount: pending.length,
        pagesWritten: 0,
        ok: false,
        error: message,
      })
      .catch(() => undefined); // best-effort audit row; don't mask the real error below.
    return { owner, entries: pending.length, pagesWritten: 0, ok: false, error: message };
  }
}

/** Cron entry point: every due owner, capped at MAX_OWNERS_PER_CRON_RUN. */
export async function consolidateDueOwners(client: DbClient, anthropic: ReturnType<typeof compatClient>): Promise<ConsolidateResult[]> {
  const owners = (await dueOwners(client, new Date())).slice(0, MAX_OWNERS_PER_CRON_RUN);
  return Promise.all(owners.map((owner) => consolidateOwner(client, anthropic, owner)));
}

/** Run-now entry point: this owner only, due-ness ignored. */
export async function consolidateOwnerNow(client: DbClient, anthropic: ReturnType<typeof compatClient>, owner: string): Promise<ConsolidateResult> {
  return consolidateOwner(client, anthropic, owner);
}

export { pendingStats };
