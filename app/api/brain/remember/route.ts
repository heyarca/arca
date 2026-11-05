export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { and, eq, isNull, sql } from "drizzle-orm";

import { resolveOwner } from "@/lib/brain/owner";
import { db } from "@/lib/db/client";
import { memoryEntries } from "@/lib/db/schema";
import { blockedByConsent } from "@/lib/people/logic";
import { personRefSchema } from "@/lib/people/schemas";
import { consentsOf, linkEntry, peopleDb, resolvePersonRefs, type PersonRef } from "@/lib/people/store";

interface RememberEntryInput {
  text?: unknown;
  kind?: unknown;
  source?: unknown;
  sourceRef?: unknown;
  deviceId?: unknown;
  createdAt?: unknown;
  /** ARCA-PEOPLE §6 step 3: who this entry is about. */
  people?: unknown;
}

function parseRefs(raw: unknown): PersonRef[] {
  if (!Array.isArray(raw)) return [];
  const out: PersonRef[] = [];
  for (const r of raw.slice(0, 10)) {
    const parsed = personRefSchema.safeParse(r);
    if (parsed.success) out.push(parsed.data);
  }
  return out;
}

// docs/ARCA-BRAIN.md §4 — append-only buffer writes. Duplicate exact-text
// entries (same owner, not deleted) are skipped rather than re-inserted.
//
// docs/ARCA-PEOPLE.md §5.1 / §6 step 3 — an entry may carry `people` refs.
// They are resolved to live people and linked. An entry that repeats what
// someone said (source conversation/meeting) about a person who answered
// "no" to being remembered is skipped with reason "consent". Unresolvable
// refs are reported back, never guessed; the entry is still remembered.
export async function POST(req: Request): Promise<Response> {
  const client = db();
  if (!client) return Response.json({ error: "ARCA Brain has no database configured" }, { status: 503 });

  const owner = await resolveOwner(req);
  if (!owner) return Response.json({ error: "unauthorized" }, { status: 401 });

  let body: { entries?: unknown };
  try {
    body = (await req.json()) as { entries?: unknown };
  } catch {
    return Response.json({ error: "invalid json" }, { status: 400 });
  }

  const rawEntries = Array.isArray(body.entries) ? (body.entries as RememberEntryInput[]) : [];
  if (rawEntries.length < 1 || rawEntries.length > 50) {
    return Response.json({ error: "entries must be an array of 1 to 50 items" }, { status: 400 });
  }

  const wantsPeople = rawEntries.some((r) => Array.isArray(r.people) && r.people.length > 0);
  const peopleClient = wantsPeople ? await peopleDb() : null;

  let inserted = 0;
  let skipped = 0;
  const skippedForConsent: number[] = [];
  const unresolved: { index: number; refs: PersonRef[] }[] = [];
  for (const [index, raw] of rawEntries.entries()) {
    const text = typeof raw.text === "string" ? raw.text.trim() : "";
    if (text.length < 1 || text.length > 500) {
      skipped++;
      continue;
    }
    const source = typeof raw.source === "string" && raw.source ? raw.source : "chat";

    let personIds: string[] = [];
    const refs = parseRefs(raw.people);
    if (refs.length > 0 && peopleClient) {
      const resolved = await resolvePersonRefs(peopleClient, owner, refs);
      personIds = resolved.ids;
      if (resolved.unresolved.length > 0) unresolved.push({ index, refs: resolved.unresolved });
      if (blockedByConsent(source, await consentsOf(peopleClient, personIds))) {
        skipped++;
        skippedForConsent.push(index);
        continue;
      }
    }

    const [dup] = await client
      .select({ id: memoryEntries.id })
      .from(memoryEntries)
      .where(and(eq(memoryEntries.owner, owner), eq(memoryEntries.text, text), isNull(memoryEntries.deletedAt)))
      .limit(1);
    if (dup) {
      // Same fact again, now with people attached (a client that learned who
      // it was about after the first send): link the existing entry.
      if (personIds.length > 0) await linkEntry(client, dup.id, personIds);
      skipped++;
      continue;
    }

    const createdAt =
      typeof raw.createdAt === "string" && !Number.isNaN(new Date(raw.createdAt).getTime())
        ? new Date(raw.createdAt)
        : new Date();

    const [row] = await client
      .insert(memoryEntries)
      .values({
        owner,
        text,
        kind: typeof raw.kind === "string" && raw.kind ? raw.kind : "fact",
        source,
        sourceRef: typeof raw.sourceRef === "string" ? raw.sourceRef : null,
        deviceId: typeof raw.deviceId === "string" ? raw.deviceId : null,
        createdAt,
      })
      .returning({ id: memoryEntries.id });
    if (personIds.length > 0) await linkEntry(client, row.id, personIds);
    inserted++;
  }

  const [pendingRow] = await client
    .select({ count: sql<number>`count(*)` })
    .from(memoryEntries)
    .where(
      and(eq(memoryEntries.owner, owner), isNull(memoryEntries.consolidatedAt), isNull(memoryEntries.deletedAt)),
    );

  return Response.json({
    inserted,
    skipped,
    pending: Number(pendingRow?.count ?? 0),
    ...(skippedForConsent.length > 0 ? { skippedForConsent } : {}),
    ...(unresolved.length > 0 ? { unresolvedPeople: unresolved } : {}),
  });
}
