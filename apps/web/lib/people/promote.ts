/**
 * Owner promotion on device claim (docs/ARCA-PEOPLE.md §5.6).
 *
 * Moves everything a device wrote under `device:<id>` to the account owner
 * `user:<uuid>`, in one transaction, without tripping any owner-scoped key:
 * the second device a user links, or one that consolidated before its
 * account did, already shares keys with the target owner. Steps run in the
 * spec's order so each later step sees fewer collisions:
 *
 *   1. person_identities  same identity on both sides → cross-owner person merge
 *   2. people (slug)      remaining clash → re-slug the device-side row
 *   3. memory_pages       slug clash → page merge, account page wins
 *   4. memory_views       keep the account's row, drop the device's
 *   5. connect_handles    drop duplicate pairings
 *   6. plain UPDATE owner on everything left
 *
 * Idempotent: a second run finds no `from` rows and changes nothing.
 */

import { and, eq, isNull, sql } from "drizzle-orm";

import {
  connectHandles,
  encounters,
  memoryEntries,
  memoryPages,
  memoryRuns,
  memoryViews,
  people,
  personIdentities,
} from "@/lib/db/schema";
import { uniquePersonSlug } from "./logic";
import { freeStagingSlug, linkEntry, mergePages, mergePersonRows, rewritePageRefs, type Database, type Tx } from "./store";

export interface PromotionResult {
  from: string;
  to: string;
  peopleMerged: number;
  peopleResluged: number;
  pagesMerged: number;
  moved: boolean;
}

export async function promoteOwner(client: Database | Tx, from: string, to: string, userId: string): Promise<PromotionResult> {
  const result: PromotionResult = { from, to, peopleMerged: 0, peopleResluged: 0, pagesMerged: 0, moved: false };
  if (from === to) return result;

  await client.transaction(async (tx) => {
    // Serialize promotions into one account so two devices linking at once
    // cannot interleave their collision checks.
    await tx.execute(sql`select pg_advisory_xact_lock(hashtext(${`people-promote:${to}`}))`);

    // Entries before pages, as a consolidation of this device takes them. The other way round the two
    // can wait for each other, and the device's memory stays behind.
    await tx.select({ id: memoryEntries.id }).from(memoryEntries).where(eq(memoryEntries.owner, from))
      .orderBy(memoryEntries.id).for("no key update");

    result.peopleMerged = await mergeSharedIdentities(tx, from, to, userId);
    result.peopleResluged = await reslugClashingPeople(tx, from, to);
    result.pagesMerged = await mergeClashingPages(tx, from, to);

    // memory_views (owner, name): derived from pages and entries, which all
    // move, so the device's copy carries nothing the account's rebuild lacks.
    await tx
      .delete(memoryViews)
      .where(
        and(
          eq(memoryViews.owner, from),
          sql`${memoryViews.name} in (select name from memory_views where owner = ${to})`,
        ),
      );

    // connect_handles (owner, relay_owner_id): the pairing is already recorded.
    await tx
      .delete(connectHandles)
      .where(
        and(
          eq(connectHandles.owner, from),
          sql`${connectHandles.relayOwnerId} in (select relay_owner_id from connect_handles where owner = ${to})`,
        ),
      );

    // Plain moves. Surrogate-keyed tables, plus the keyed ones whose
    // collisions the steps above already removed.
    const moves = await Promise.all([
      tx.update(personIdentities).set({ owner: to }).where(eq(personIdentities.owner, from)).returning({ k: personIdentities.kind }),
      tx.update(people).set({ owner: to }).where(eq(people.owner, from)).returning({ id: people.id }),
      tx.update(encounters).set({ owner: to }).where(eq(encounters.owner, from)).returning({ id: encounters.id }),
      tx.update(memoryPages).set({ owner: to }).where(eq(memoryPages.owner, from)).returning({ slug: memoryPages.slug }),
      tx.update(memoryViews).set({ owner: to }).where(eq(memoryViews.owner, from)).returning({ name: memoryViews.name }),
      tx.update(memoryEntries).set({ owner: to }).where(eq(memoryEntries.owner, from)).returning({ id: memoryEntries.id }),
      tx.update(memoryRuns).set({ owner: to }).where(eq(memoryRuns.owner, from)).returning({ id: memoryRuns.id }),
      tx.update(connectHandles).set({ owner: to }).where(eq(connectHandles.owner, from)).returning({ h: connectHandles.handle }),
    ]);
    result.moved = moves.some((rows) => rows.length > 0) || result.peopleMerged > 0 || result.pagesMerged > 0;

    if (result.moved) {
      // Views were rebuilt from the account side only; this entry makes the
      // next consolidation (queued by the caller) fold the device's memory in.
      await tx.insert(memoryEntries).values({
        owner: to,
        text: "다른 기기의 기억이 이 계정으로 합쳐졌다. 집계 뷰를 합쳐진 페이지 기준으로 다시 쓴다.",
        kind: "fact",
        source: "brain",
        sourceRef: `promote:${from}`,
      });
    }
  });

  return result;
}

/** Step 1. Pairs (device person, account person) that share any identity
 *  are one person: merge with the account row as winner. */
async function mergeSharedIdentities(tx: Tx, from: string, to: string, userId: string): Promise<number> {
  const pairs = await tx.execute<{ from_person: string; to_person: string }>(sql`
    select distinct f.person_id as from_person, t.person_id as to_person
    from person_identities f
    join person_identities t on t.kind = f.kind and t.value = f.value and t.owner = ${to}
    where f.owner = ${from}
  `);
  let merged = 0;
  const done = new Set<string>();
  for (const pair of pairs) {
    if (done.has(pair.from_person)) continue;
    const loser = await liveRow(tx, from, pair.from_person);
    const winner = await liveRow(tx, to, pair.to_person);
    if (!loser || !winner) continue;
    await mergePersonRows(tx, to, winner, from, loser, userId);
    done.add(pair.from_person);
    merged++;
  }
  return merged;
}

async function liveRow(tx: Tx, owner: string, id: string) {
  let current = id;
  for (let hop = 0; hop < 8; hop++) {
    const [row] = await tx.select().from(people).where(eq(people.id, current)).limit(1);
    if (!row) return null;
    if (!row.mergedInto) return row.owner === owner ? row : null;
    current = row.mergedInto;
  }
  return null;
}

/** Step 2. A device-side person whose slug the account already uses — for a
 *  different person (step 1 merged the same ones) — gets a suffixed slug,
 *  and its page and every reference in the device's pages follow. */
async function reslugClashingPeople(tx: Tx, from: string, to: string): Promise<number> {
  const clashing = await tx
    .select()
    .from(people)
    .where(
      and(
        eq(people.owner, from),
        isNull(people.mergedInto),
        sql`${people.slug} in (
          select slug from people where owner = ${to} and merged_into is null
          union select slug from memory_pages where owner = ${to}
        )`,
      ),
    );
  if (clashing.length === 0) return 0;

  const takenRows = await tx.execute<{ slug: string }>(sql`
    select slug from people where owner in (${from}, ${to}) and merged_into is null
    union select slug from memory_pages where owner in (${from}, ${to})
  `);
  const taken = new Set(takenRows.map((r) => r.slug));

  for (const person of clashing) {
    const next = uniquePersonSlug(person.name, taken);
    taken.add(next);
    await tx.update(people).set({ slug: next, updatedAt: new Date() }).where(eq(people.id, person.id));
    await tx
      .update(memoryPages)
      .set({ slug: next })
      .where(and(eq(memoryPages.owner, from), eq(memoryPages.personId, person.id)));
    await rewritePageRefs(tx, from, person.slug, next, [next]);
    // Two people, one name: worth a look, never merged silently (§5.2).
    const [entry] = await tx
      .insert(memoryEntries)
      .values({
        owner: from,
        text: `${person.name}(${next})는 계정에 이미 있는 같은 이름의 사람과 다른 사람으로 보고 따로 뒀다. 같은 사람이면 합쳐야 한다.`,
        kind: "fact",
        source: "brain",
        sourceRef: `reslug:${person.id}`,
      })
      .returning({ id: memoryEntries.id });
    await linkEntry(tx, entry.id, [person.id]);
  }
  return clashing.length;
}

/** Step 3. Pages that still share a slug across the two owners merge, with
 *  the account's page as winner. Bound pages cannot reach here with two
 *  different people — step 2 moved those apart. */
async function mergeClashingPages(tx: Tx, from: string, to: string): Promise<number> {
  const clashes = await tx.execute<{ slug: string; from_person: string | null; to_person: string | null }>(sql`
    select f.slug, f.person_id as from_person, t.person_id as to_person
    from memory_pages f
    join memory_pages t on t.owner = ${to} and t.slug = f.slug
    where f.owner = ${from}
  `);
  for (const c of clashes) {
    const staging = await freeStagingSlug(tx, [from, to], c.slug);
    await tx
      .update(memoryPages)
      .set({ owner: to, slug: staging, personId: null })
      .where(and(eq(memoryPages.owner, from), eq(memoryPages.slug, c.slug)));
    if (!c.to_person && c.from_person) {
      // Only the device page was bound: the account page under the same slug
      // is that person's page now. Step 2 re-slugs bound people whose slug
      // clashes, so this only happens when a page was bound under a slug
      // that differs from its person's.
      await tx.update(memoryPages).set({ personId: c.from_person }).where(and(eq(memoryPages.owner, to), eq(memoryPages.slug, c.slug)));
    }
    await mergePages(tx, to, c.slug, staging);
  }
  return clashes.length;
}
