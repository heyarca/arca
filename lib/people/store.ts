/**
 * ARCA People persistence (docs/ARCA-PEOPLE.md §4–§5).
 *
 * Every function takes the `owner` string from lib/brain/owner.ts — never a
 * request field — and every write that touches more than one row runs in one
 * transaction, so a half-applied merge or create cannot be observed.
 *
 * The rules this file enforces, so no client can forget them:
 *  - auto-match only on arca_owner / handle / email / phone; names only ever
 *    produce `suggestions` (§5.2)
 *  - the public ring form is append-only on an existing person (§5.3)
 *  - merge moves everything and keeps the loser row (§5.4)
 *  - consent gates remembered speech, not contacts (§5.1)
 */

import { and, asc, desc, eq, inArray, isNull, ne, or, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import {
  commitments,
  connectHandles,
  encounters,
  memoryEntries,
  memoryEntryPeople,
  memoryPages,
  people,
  personIdentities,
} from "@/lib/db/schema";
import {
  commitmentBucket,
  fieldsFromInput,
  identitiesOf,
  mergeIntake,
  mergePageContent,
  nameKey,
  normalizeArcaOwner,
  normalizeHandle,
  rewriteEdges,
  rewriteSlugRefs,
  rollupEncounters,
  uniquePersonSlug,
  type Identity,
  type IdentitySource,
  type IntakeMode,
  type PersonFields,
  type PersonInput,
} from "./logic";
import { ensurePeopleSchema } from "./schema-bootstrap";

export type Database = NonNullable<ReturnType<typeof db>>;
/** A database or an open transaction — both expose the same query API. */
export type Tx = Parameters<Parameters<Database["transaction"]>[0]>[0];
type Exec = Database | Tx;

export type PersonRow = typeof people.$inferSelect;
export type EncounterRow = typeof encounters.$inferSelect;

export class PeopleError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/** The database with the people tables guaranteed to exist, or null when
 *  there is no DATABASE_URL (callers answer 503, as every brain route does). */
export async function peopleDb(): Promise<Database | null> {
  const client = db();
  if (!client) return null;
  await ensurePeopleSchema();
  return client;
}

/* ------------------------------------------------------------------ *
 * Lookups
 * ------------------------------------------------------------------ */

/** Follows `merged_into` to the live row. Bounded, so a corrupted cycle
 *  cannot spin forever. */
export async function resolveLive(x: Exec, owner: string, id: string): Promise<PersonRow | null> {
  let current = id;
  for (let hop = 0; hop < 8; hop++) {
    const [row] = await x
      .select()
      .from(people)
      .where(and(eq(people.owner, owner), eq(people.id, current)))
      .limit(1);
    if (!row) return null;
    if (!row.mergedInto) return row;
    current = row.mergedInto;
  }
  return null;
}

async function personIdsForIdentities(x: Exec, owner: string, ids: readonly Identity[]): Promise<string[]> {
  if (ids.length === 0) return [];
  const rows = await x
    .select({ personId: personIdentities.personId, kind: personIdentities.kind, value: personIdentities.value })
    .from(personIdentities)
    .where(
      and(
        eq(personIdentities.owner, owner),
        or(...ids.map((i) => and(eq(personIdentities.kind, i.kind), eq(personIdentities.value, i.value)))),
      ),
    );
  // Keep the caller's priority order (arca_owner > handle > email > phone).
  const order = new Map(ids.map((i, n) => [`${i.kind}:${i.value}`, n]));
  rows.sort((a, b) => (order.get(`${a.kind}:${a.value}`) ?? 99) - (order.get(`${b.kind}:${b.value}`) ?? 99));
  const out: string[] = [];
  for (const r of rows) if (!out.includes(r.personId)) out.push(r.personId);
  return out;
}

/** Live people that share any identity with `src`, highest-priority first. */
export async function findByIdentities(x: Exec, owner: string, src: IdentitySource): Promise<PersonRow[]> {
  const ids = await personIdsForIdentities(x, owner, identitiesOf(src));
  const out: PersonRow[] = [];
  for (const id of ids) {
    const live = await resolveLive(x, owner, id);
    if (live && !out.some((p) => p.id === live.id)) out.push(live);
  }
  return out;
}

async function takenSlugs(x: Exec, owner: string): Promise<Set<string>> {
  const rows = await x
    .select({ slug: people.slug })
    .from(people)
    .where(and(eq(people.owner, owner), isNull(people.mergedInto)));
  const pages = await x
    .select({ slug: memoryPages.slug })
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), sql`${memoryPages.slug} like 'people/%'`));
  return new Set([...rows.map((r) => r.slug), ...pages.map((p) => p.slug)]);
}

export interface Suggestion {
  personId: string;
  name: string;
  slug: string;
  company: string | null;
  reason: "name";
}

/** Review-only "same person?" candidates: same folded name, different row. */
export async function nameSuggestions(x: Exec, owner: string, name: string, excludeId?: string): Promise<Suggestion[]> {
  const key = nameKey(name);
  if (!key) return [];
  const rows = await x
    .select({ id: people.id, name: people.name, slug: people.slug, company: people.company })
    .from(people)
    .where(
      and(eq(people.owner, owner), isNull(people.mergedInto), excludeId ? ne(people.id, excludeId) : undefined),
    );
  return rows
    .filter((r) => nameKey(r.name) === key)
    .slice(0, 5)
    .map((r) => ({ personId: r.id, name: r.name, slug: r.slug, company: r.company, reason: "name" as const }));
}

/* ------------------------------------------------------------------ *
 * Create or match
 * ------------------------------------------------------------------ */

export interface UpsertInput extends PersonInput {
  name: string;
  arcaOwner?: string | null;
  handle?: string | null;
}

export interface UpsertResult {
  person: PersonRow;
  created: boolean;
  /** Other live rows that also matched an identity. Not merged here — a
   *  silent merge on intake would let one stranger's typo join two people. */
  conflicts: string[];
  suggestions: Suggestion[];
}

function toFields(row: PersonRow): PersonFields {
  return {
    name: row.name,
    company: row.company,
    role: row.role,
    bio: row.bio,
    photoUrl: row.photoUrl,
    avatar: row.avatar,
    emails: row.emails,
    phones: row.phones,
    links: row.links,
    socials: row.socials ?? null,
  };
}

async function attachIdentities(x: Exec, owner: string, personId: string, ids: readonly Identity[]): Promise<void> {
  if (ids.length === 0) return;
  await x
    .insert(personIdentities)
    .values(ids.map((i) => ({ owner, kind: i.kind, value: i.value, personId })))
    .onConflictDoNothing();
}

/** Arrays that grow from contact identities, so `emails` and `phones` always
 *  hold every identity of those kinds — including normalized forms. */
function withIdentityContacts(fields: PersonFields, ids: readonly Identity[]): PersonFields {
  const emails = [...fields.emails];
  const phones = [...fields.phones];
  for (const i of ids) {
    if (i.kind === "email" && !emails.includes(i.value)) emails.push(i.value);
    if (i.kind === "phone" && !phones.includes(i.value)) phones.push(i.value);
  }
  return { ...fields, emails, phones };
}

/**
 * Finds the person `input` identifies, or creates one. `mode` decides what an
 * existing row may be changed by: `trusted` callers refresh card fields,
 * `public` callers only append contacts (§5.3). A new row is allowed without
 * any identity because every caller of this function recorded a real meeting
 * (§5.2); prose-sourced names never reach it.
 */
/** True when `input` names the owner's own ARCA Connect card (§3,
 *  connect_handles) — the owner never gets a people row (§4 rules). */
export async function isOwnCard(x: Exec, owner: string, input: { arcaOwner?: string | null; handle?: string | null }): Promise<boolean> {
  const relay = normalizeArcaOwner(input.arcaOwner);
  const handle = normalizeHandle(input.handle);
  if (!relay && !handle) return false;
  const [row] = await x
    .select({ h: connectHandles.handle })
    .from(connectHandles)
    .where(
      and(
        eq(connectHandles.owner, owner),
        or(relay ? eq(connectHandles.relayOwnerId, relay) : undefined, handle ? eq(connectHandles.handle, handle) : undefined),
      ),
    )
    .limit(1);
  return Boolean(row);
}

export async function upsertPerson(
  x: Exec,
  owner: string,
  input: UpsertInput,
  mode: IntakeMode,
): Promise<UpsertResult> {
  const name = input.name?.trim();
  if (!name) throw new PeopleError(400, "name is required");
  if (name.length > 120) throw new PeopleError(400, "name is too long");
  if (await isOwnCard(x, owner, input)) throw new PeopleError(409, "that card is yours");

  const ids = identitiesOf({
    arcaOwner: input.arcaOwner,
    handle: input.handle,
    emails: input.emails ?? [],
    phones: input.phones ?? [],
  });

  const matches = await findByIdentities(x, owner, {
    arcaOwner: input.arcaOwner,
    handle: input.handle,
    emails: input.emails ?? [],
    phones: input.phones ?? [],
  });

  if (matches.length > 0) {
    const winner = matches[0];
    const merged = withIdentityContacts(mergeIntake(toFields(winner), input, mode), ids);
    const [updated] = await x
      .update(people)
      .set({ ...merged, updatedAt: new Date() })
      .where(eq(people.id, winner.id))
      .returning();
    // Identities already owned by another row stay there; the conflict is
    // reported, and a person-level merge is the owner's call.
    await attachIdentities(x, owner, winner.id, ids);
    return {
      person: updated,
      created: false,
      conflicts: matches.slice(1).map((m) => m.id),
      suggestions: [],
    };
  }

  const fields = withIdentityContacts(fieldsFromInput({ ...input, name }), ids);
  // Two creates for the same name at once would both see the same free slug
  // and one insert would fail on people_owner_slug_live_uniq. Allocation is
  // serialized per owner for the rest of this transaction; the lock is
  // released at commit, after the row is visible to the next allocator.
  await x.execute(sql`select pg_advisory_xact_lock(hashtext(${`people-slug:${owner}`}))`);
  const slug = uniquePersonSlug(name, await takenSlugs(x, owner));
  const [created] = await x
    .insert(people)
    .values({ owner, slug, ...fields })
    .returning();
  await attachIdentities(x, owner, created.id, ids);
  return {
    person: created,
    created: true,
    conflicts: [],
    suggestions: await nameSuggestions(x, owner, name, created.id),
  };
}

/* ------------------------------------------------------------------ *
 * Encounters
 * ------------------------------------------------------------------ */

export interface EncounterInput {
  at: Date;
  place?: string | null;
  placeLabel?: string | null;
  lat?: number | null;
  lng?: number | null;
  via: string;
  source: string;
  sourceRef?: string | null;
  recordingConsent?: boolean | null;
  note?: string | null;
}

export const ENCOUNTER_VIA = new Set(["ring", "card", "qr", "link", "meeting", "chat", "manual"]);
export const ENCOUNTER_SOURCES = new Set(["connect", "ring-web", "meeting", "chat", "manual"]);

/** Takes the person row's write lock for the rest of the transaction.
 *  Must come BEFORE inserting an encounter: the insert's foreign key takes a
 *  share lock on the person, and two transactions each holding that share
 *  lock then both asking for the write lock deadlock (seen in the
 *  concurrent-encounters test). Taking the write lock first queues them. */
export async function lockPerson(x: Exec, personId: string): Promise<void> {
  await x.execute(sql`select 1 from people where id = ${personId} for update`);
}

/** Recomputes the person's rollup columns from its encounters. Locks the
 *  person row, so two encounters committing at once cannot each read the
 *  other's absence and write a stale count or an older consent answer.
 *  Re-locking a row this transaction already holds is a no-op. */
export async function refreshRollup(x: Exec, personId: string): Promise<void> {
  await lockPerson(x, personId);
  const rows = await x
    .select({ at: encounters.at, recordingConsent: encounters.recordingConsent })
    .from(encounters)
    .where(eq(encounters.personId, personId));
  const r = rollupEncounters(rows);
  await x
    .update(people)
    .set({
      firstMetAt: r.firstMetAt,
      lastMetAt: r.lastMetAt,
      encounterCount: r.encounterCount,
      recordingConsent: r.recordingConsent,
      updatedAt: new Date(),
    })
    .where(eq(people.id, personId));
}

/**
 * Appends one encounter. A retry with the same (source, sourceRef) returns
 * the existing row instead of adding a second meeting — the connect app
 * replays its inbox, and the ring form can be double-submitted.
 */
export async function addEncounter(
  x: Exec,
  owner: string,
  personId: string,
  input: EncounterInput,
): Promise<{ encounter: EncounterRow; created: boolean }> {
  if (!ENCOUNTER_VIA.has(input.via)) throw new PeopleError(400, `unknown via: ${input.via}`);
  if (!ENCOUNTER_SOURCES.has(input.source)) throw new PeopleError(400, `unknown source: ${input.source}`);
  if (Number.isNaN(input.at.getTime())) throw new PeopleError(400, "invalid encounter time");

  const values = {
    owner,
    personId,
    at: input.at,
    place: input.place?.trim() || null,
    placeLabel: input.placeLabel?.trim() || null,
    lat: input.lat ?? null,
    lng: input.lng ?? null,
    via: input.via,
    source: input.source,
    sourceRef: input.sourceRef?.trim() || null,
    recordingConsent: input.recordingConsent ?? null,
    note: input.note?.trim() || null,
  };

  await lockPerson(x, personId);
  const inserted = await x.insert(encounters).values(values).onConflictDoNothing().returning();
  if (inserted.length > 0) {
    await refreshRollup(x, personId);
    return { encounter: inserted[0], created: true };
  }
  const [existing] = await x
    .select()
    .from(encounters)
    .where(
      and(
        eq(encounters.owner, owner),
        eq(encounters.personId, personId),
        eq(encounters.source, values.source),
        eq(encounters.sourceRef, values.sourceRef ?? ""),
      ),
    )
    .limit(1);
  return { encounter: existing, created: false };
}

/* ------------------------------------------------------------------ *
 * Person references from remember / commitments
 * ------------------------------------------------------------------ */

export interface PersonRef {
  id?: string;
  handle?: string;
  arcaOwner?: string;
  email?: string;
  phone?: string;
}

/** Resolves refs to live person ids. Unresolvable refs are returned
 *  separately so the API can report them instead of guessing. */
export async function resolvePersonRefs(
  x: Exec,
  owner: string,
  refs: readonly PersonRef[],
): Promise<{ ids: string[]; unresolved: PersonRef[] }> {
  const ids: string[] = [];
  const unresolved: PersonRef[] = [];
  for (const ref of refs) {
    let live: PersonRow | null = null;
    if (ref.id && /^[0-9a-f-]{36}$/i.test(ref.id)) {
      live = await resolveLive(x, owner, ref.id);
    } else {
      const [first] = await findByIdentities(x, owner, {
        arcaOwner: ref.arcaOwner,
        handle: ref.handle,
        emails: ref.email ? [ref.email] : [],
        phones: ref.phone ? [ref.phone] : [],
      });
      live = first ?? null;
    }
    if (live) {
      if (!ids.includes(live.id)) ids.push(live.id);
    } else {
      unresolved.push(ref);
    }
  }
  return { ids, unresolved };
}

/** Consent answers of the given people, for blockedByConsent. */
export async function consentsOf(x: Exec, personIds: readonly string[]): Promise<(boolean | null)[]> {
  if (personIds.length === 0) return [];
  const rows = await x
    .select({ recordingConsent: people.recordingConsent })
    .from(people)
    .where(inArray(people.id, [...personIds]));
  return rows.map((r) => r.recordingConsent);
}

export async function linkEntry(x: Exec, entryId: string, personIds: readonly string[]): Promise<void> {
  if (personIds.length === 0) return;
  await x
    .insert(memoryEntryPeople)
    .values(personIds.map((personId) => ({ entryId, personId })))
    .onConflictDoNothing();
}

/* ------------------------------------------------------------------ *
 * Page binding
 * ------------------------------------------------------------------ */

/**
 * Binds an existing `people/` page to a person (the "this is …" action on
 * an unbound page, §5.2). If the person already has a bound page, the two
 * pages merge into the person's page. The person's slug follows the page
 * only when the person has no page yet, so existing edges keep resolving.
 */
export async function bindPage(x: Exec, owner: string, personId: string, pageSlug: string): Promise<PersonRow> {
  const person = await resolveLive(x, owner, personId);
  if (!person) throw new PeopleError(404, "person not found");
  const [page] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, pageSlug)))
    .limit(1);
  if (!page) throw new PeopleError(404, "page not found");
  if (!page.slug.startsWith("people/")) throw new PeopleError(400, "only people/ pages can be bound");
  if (page.personId && page.personId !== person.id) throw new PeopleError(409, "page is bound to another person");
  if (page.personId === person.id) return person;

  const [current] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.personId, person.id)))
    .limit(1);

  if (current) {
    await mergePages(x, owner, current.slug, page.slug);
    return person;
  }

  // No page yet: the person adopts this page's slug. Slug is frozen only
  // once a page exists, so this is the one moment it may change.
  const clash = await x
    .select({ id: people.id })
    .from(people)
    .where(and(eq(people.owner, owner), eq(people.slug, page.slug), isNull(people.mergedInto), ne(people.id, person.id)))
    .limit(1);
  if (clash.length > 0) throw new PeopleError(409, "another person already uses that slug");

  await x.update(memoryPages).set({ personId: person.id }).where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, page.slug)));
  const [updated] = await x
    .update(people)
    .set({ slug: page.slug, updatedAt: new Date() })
    .where(eq(people.id, person.id))
    .returning();
  return updated;
}

/* ------------------------------------------------------------------ *
 * Merge (§5.4)
 * ------------------------------------------------------------------ */

/** Rewrites every page of `owner` that mentions `from` to say `to`. */
export async function rewritePageRefs(x: Exec, owner: string, from: string, to: string, skip: readonly string[]): Promise<void> {
  const rows = await x
    .select({ slug: memoryPages.slug, body: memoryPages.body, edges: memoryPages.edges })
    .from(memoryPages)
    .where(
      and(
        eq(memoryPages.owner, owner),
        or(sql`${from} = any(${memoryPages.edges})`, sql`position(${from} in ${memoryPages.body}) > 0`),
      ),
    );
  for (const r of rows) {
    if (skip.includes(r.slug)) continue;
    await x
      .update(memoryPages)
      .set({ body: rewriteSlugRefs(r.body, from, to), edges: rewriteEdges(r.edges, from, to, r.slug) })
      .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, r.slug)));
  }
}

/**
 * A slug for parking a page mid-move that no page uses in any of `owners`.
 * `base-merging-<n>` is only a convention, so the name is checked rather
 * than assumed free: an existing `foo-merging-1` page would otherwise trip
 * the (owner, slug) key and roll the whole merge or promotion back.
 * Stays within the 80-char slug limit by shortening `base` when needed.
 */
export async function freeStagingSlug(x: Exec, owners: readonly string[], base: string): Promise<string> {
  for (let n = 1; n < 1000; n++) {
    const suffix = `-merging-${n}`;
    const candidate = `${base.slice(0, 80 - suffix.length)}${suffix}`;
    const [hit] = await x
      .select({ slug: memoryPages.slug })
      .from(memoryPages)
      .where(and(inArray(memoryPages.owner, [...owners]), eq(memoryPages.slug, candidate)))
      .limit(1);
    if (!hit) return candidate;
  }
  throw new PeopleError(500, `no free staging slug for ${base}`);
}

/** Merges page `loserSlug` into `winnerSlug` within one owner, then deletes
 *  the loser page and repoints every reference. Both pages must exist. */
export async function mergePages(x: Exec, owner: string, winnerSlug: string, loserSlug: string): Promise<void> {
  if (winnerSlug === loserSlug) return;
  const [winner] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, winnerSlug)))
    .limit(1);
  const [loser] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, loserSlug)))
    .limit(1);
  if (!winner || !loser) throw new PeopleError(404, "page to merge not found");

  const merged = mergePageContent(winner, loser);
  // Delete the loser first: if both pages are bound (two people merging),
  // the partial unique index on (owner, person_id) would otherwise trip.
  await x.delete(memoryPages).where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, loserSlug)));
  await x
    .update(memoryPages)
    .set({
      summary: merged.summary,
      body: merged.body,
      edges: merged.edges,
      originDate: winner.originDate ?? loser.originDate,
      updatedAt: new Date(),
    })
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, winnerSlug)));
  await rewritePageRefs(x, owner, loserSlug, winnerSlug, [winnerSlug]);
}

export interface MergeResult {
  winner: PersonRow;
  loserId: string;
}

/**
 * Merges person `loserId` into `winnerId`, both under `owner`. Loses nothing:
 * identities, encounters, entry links, and commitments move; the loser's page
 * content lands on the winner's page; the loser row stays with merged_into.
 * `userId` is the account whose commitments may be re-pointed (commitments
 * are user-scoped, not owner-scoped); null for an owner with no account yet.
 */
export async function mergePeople(
  x: Exec,
  owner: string,
  winnerId: string,
  loserId: string,
  userId: string | null,
): Promise<MergeResult> {
  const winner = await resolveLive(x, owner, winnerId);
  const loser = await resolveLive(x, owner, loserId);
  if (!winner || !loser) throw new PeopleError(404, "person not found");
  if (winner.id === loser.id) throw new PeopleError(400, "cannot merge a person into themself");
  await mergePersonRows(x, owner, winner, owner, loser, userId);
  const live = await resolveLive(x, owner, winner.id);
  return { winner: live!, loserId: loser.id };
}

/**
 * The merge body, shared by mergePeople (same owner) and owner promotion
 * (loser under the device owner, winner under the account owner). Assumes
 * both rows are live. Caller provides the transaction.
 */
export async function mergePersonRows(
  x: Exec,
  winnerOwner: string,
  winner: PersonRow,
  loserOwner: string,
  loser: PersonRow,
  userId: string | null,
): Promise<void> {
  // 1. Identities: move, dropping any the winner already carries.
  const loserIds = await x
    .select()
    .from(personIdentities)
    .where(and(eq(personIdentities.owner, loserOwner), eq(personIdentities.personId, loser.id)));
  await x
    .delete(personIdentities)
    .where(and(eq(personIdentities.owner, loserOwner), eq(personIdentities.personId, loser.id)));
  if (loserIds.length > 0) {
    await x
      .insert(personIdentities)
      .values(loserIds.map((i) => ({ owner: winnerOwner, kind: i.kind, value: i.value, personId: winner.id })))
      .onConflictDoNothing();
  }

  // 2. Encounters: move. A (source, sourceRef) the winner already has is the
  //    same meeting recorded twice; keep the winner's copy.
  const loserEncounters = await x.select().from(encounters).where(eq(encounters.personId, loser.id));
  for (const e of loserEncounters) {
    const dup =
      e.sourceRef &&
      (
        await x
          .select({ id: encounters.id })
          .from(encounters)
          .where(
            and(
              eq(encounters.owner, winnerOwner),
              eq(encounters.personId, winner.id),
              eq(encounters.source, e.source),
              eq(encounters.sourceRef, e.sourceRef),
            ),
          )
          .limit(1)
      ).length > 0;
    if (dup) {
      await x.delete(encounters).where(eq(encounters.id, e.id));
    } else {
      await x.update(encounters).set({ personId: winner.id, owner: winnerOwner }).where(eq(encounters.id, e.id));
    }
  }

  // 3. Entry links: move with conflict-ignore.
  const links = await x.select().from(memoryEntryPeople).where(eq(memoryEntryPeople.personId, loser.id));
  await x.delete(memoryEntryPeople).where(eq(memoryEntryPeople.personId, loser.id));
  if (links.length > 0) {
    await x
      .insert(memoryEntryPeople)
      .values(links.map((l) => ({ entryId: l.entryId, personId: winner.id })))
      .onConflictDoNothing();
  }

  // 4. Commitments: re-point. Scoped by user when known; otherwise every
  //    commitment that pointed at the loser (a device-only owner has none,
  //    since commitments require a user).
  await x
    .update(commitments)
    .set({ personId: winner.id })
    .where(userId ? and(eq(commitments.personId, loser.id), eq(commitments.userId, userId)) : eq(commitments.personId, loser.id));

  // 5. Contacts and card fields: union arrays; fill blanks from the loser.
  const fields = mergeIntake(toFields(winner), { ...toFields(loser), name: null }, "public");
  const fill = <T>(a: T | null, b: T | null) => (a === null || a === "" ? b : a);
  await x
    .update(people)
    .set({
      emails: fields.emails,
      phones: fields.phones,
      links: fields.links,
      company: fill(winner.company, loser.company),
      role: fill(winner.role, loser.role),
      bio: fill(winner.bio, loser.bio),
      photoUrl: fill(winner.photoUrl, loser.photoUrl),
      avatar: fill(winner.avatar, loser.avatar),
      socials: { ...(loser.socials ?? {}), ...(winner.socials ?? {}) },
      updatedAt: new Date(),
    })
    .where(eq(people.id, winner.id));

  // 6. Pages. The loser's bound page joins the winner's, or becomes it.
  const [loserPage] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, loserOwner), eq(memoryPages.personId, loser.id)))
    .limit(1);
  const [winnerPage] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, winnerOwner), eq(memoryPages.personId, winner.id)))
    .limit(1);

  if (loserPage) {
    if (loserOwner !== winnerOwner) {
      // Cross-owner (promotion): bring the page under the winner's owner
      // first, under a slug that cannot collide, then merge within one owner.
      const staging = await freeStagingSlug(x, [loserOwner, winnerOwner], loserPage.slug);
      await x
        .update(memoryPages)
        .set({ owner: winnerOwner, slug: staging, personId: null })
        .where(and(eq(memoryPages.owner, loserOwner), eq(memoryPages.slug, loserPage.slug)));
      await rewritePageRefs(x, loserOwner, loserPage.slug, winnerPage?.slug ?? winner.slug, []);
      if (winnerPage) {
        await mergePages(x, winnerOwner, winnerPage.slug, staging);
      } else {
        await adoptPage(x, winnerOwner, winner, staging);
      }
    } else if (winnerPage) {
      await mergePages(x, winnerOwner, winnerPage.slug, loserPage.slug);
    } else {
      await adoptPage(x, winnerOwner, winner, loserPage.slug);
    }
  }

  // 7. Remember the merge, so the next consolidation rewrites the merged
  //    page cleanly instead of leaving the concatenation.
  const [entry] = await x
    .insert(memoryEntries)
    .values({
      owner: winnerOwner,
      text: `${loser.name}(${loser.slug})와 ${winner.name}(${winner.slug})는 같은 사람이다. ${winner.slug}로 합쳤다.`,
      kind: "fact",
      source: "brain",
      sourceRef: `merge:${loser.id}`,
    })
    .returning({ id: memoryEntries.id });
  await linkEntry(x, entry.id, [winner.id]);

  // 8. Retire the loser row, then roll the winner up from its encounters.
  await x
    .update(people)
    .set({ mergedInto: winner.id, owner: winnerOwner, updatedAt: new Date() })
    .where(eq(people.id, loser.id));
  await refreshRollup(x, winner.id);
}

/**
 * The winner has no page: `pageSlug` (a page already under `owner`) becomes
 * the winner's bound page, renamed to the winner's slug so the winner's
 * existing references hold. Only references to `pageSlug` inside `owner` are
 * rewritten — a cross-owner caller rewrites the other owner's references
 * itself, because the same slug string can name an unrelated page here.
 */
async function adoptPage(x: Exec, owner: string, winner: PersonRow, pageSlug: string): Promise<void> {
  const target = winner.slug;
  if (target !== pageSlug) {
    const [existingAtTarget] = await x
      .select({ slug: memoryPages.slug })
      .from(memoryPages)
      .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, target)))
      .limit(1);
    if (existingAtTarget) {
      // An unbound page already sits at the winner's own slug — a name
      // consolidation heard for this same person. Fold the adopted page in.
      await mergePages(x, owner, target, pageSlug);
    } else {
      await x
        .update(memoryPages)
        .set({ slug: target })
        .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, pageSlug)));
      await rewritePageRefs(x, owner, pageSlug, target, [target]);
    }
  }
  await x
    .update(memoryPages)
    .set({ personId: winner.id, updatedAt: new Date() })
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.slug, target)));
}

/* ------------------------------------------------------------------ *
 * Reads
 * ------------------------------------------------------------------ */

export interface PersonSummary {
  id: string;
  slug: string;
  name: string;
  company: string | null;
  role: string | null;
  photoUrl: string | null;
  avatar: number | null;
  emails: string[];
  phones: string[];
  recordingConsent: boolean | null;
  firstMetAt: string | null;
  lastMetAt: string | null;
  encounterCount: number;
  lastPlace: string | null;
  /** No handle/email/phone — met, but unverified (§5.2). */
  verified: boolean;
}

export const PEOPLE_PAGE_SIZE = 100;

export interface PeoplePage {
  people: PersonSummary[];
  /** Pass back as `offset` for the next page; null when this is the last. */
  nextOffset: number | null;
}

/** Live people, most recently met first. `q` is matched in SQL against
 *  name, company, role, slug and every email, so a search sees everyone,
 *  not only the first page. */
export async function listPeople(x: Exec, owner: string, q?: string, offset = 0, limit = PEOPLE_PAGE_SIZE): Promise<PeoplePage> {
  const needle = q?.trim();
  const pattern = needle ? `%${needle.replace(/[\\%_]/g, (c) => `\\${c}`)}%` : null;
  const rows = await x
    .select()
    .from(people)
    .where(
      and(
        eq(people.owner, owner),
        isNull(people.mergedInto),
        pattern
          ? sql`(${people.name} ilike ${pattern} or coalesce(${people.company}, '') ilike ${pattern}
                 or coalesce(${people.role}, '') ilike ${pattern} or ${people.slug} ilike ${pattern}
                 or exists (select 1 from unnest(${people.emails}) e where e ilike ${pattern}))`
          : undefined,
      ),
    )
    .orderBy(sql`${people.lastMetAt} desc nulls last`, desc(people.createdAt), asc(people.id))
    .limit(limit + 1)
    .offset(offset);
  const hasMore = rows.length > limit;
  const filtered = hasMore ? rows.slice(0, limit) : rows;
  if (filtered.length === 0) return { people: [], nextOffset: null };

  const ids = filtered.map((r) => r.id);
  const identityRows = await x
    .select({ personId: personIdentities.personId })
    .from(personIdentities)
    .where(and(eq(personIdentities.owner, owner), inArray(personIdentities.personId, ids)));
  const verified = new Set(identityRows.map((r) => r.personId));

  const lastPlaces = await x
    .select({ personId: encounters.personId, place: encounters.place, at: encounters.at })
    .from(encounters)
    .where(and(eq(encounters.owner, owner), inArray(encounters.personId, ids), sql`${encounters.place} is not null`))
    .orderBy(desc(encounters.at));
  const placeBy = new Map<string, string>();
  for (const p of lastPlaces) if (p.place && !placeBy.has(p.personId)) placeBy.set(p.personId, p.place);

  const summaries = filtered.map((r) => ({
    id: r.id,
    slug: r.slug,
    name: r.name,
    company: r.company,
    role: r.role,
    photoUrl: r.photoUrl,
    avatar: r.avatar,
    emails: r.emails,
    phones: r.phones,
    recordingConsent: r.recordingConsent,
    firstMetAt: r.firstMetAt?.toISOString() ?? null,
    lastMetAt: r.lastMetAt?.toISOString() ?? null,
    encounterCount: r.encounterCount,
    lastPlace: placeBy.get(r.id) ?? null,
    verified: verified.has(r.id),
  }));
  return { people: summaries, nextOffset: hasMore ? offset + limit : null };
}

/** One live row as a PersonSummary — the shape every client decodes, so a
 *  create-or-match response and a list entry are interchangeable. */
export async function summarize(x: Exec, owner: string, row: PersonRow): Promise<PersonSummary> {
  const [identity] = await x
    .select({ k: personIdentities.kind })
    .from(personIdentities)
    .where(and(eq(personIdentities.owner, owner), eq(personIdentities.personId, row.id)))
    .limit(1);
  const [last] = await x
    .select({ place: encounters.place })
    .from(encounters)
    .where(and(eq(encounters.owner, owner), eq(encounters.personId, row.id), sql`${encounters.place} is not null`))
    .orderBy(desc(encounters.at))
    .limit(1);
  return {
    id: row.id,
    slug: row.slug,
    name: row.name,
    company: row.company,
    role: row.role,
    photoUrl: row.photoUrl,
    avatar: row.avatar,
    emails: row.emails,
    phones: row.phones,
    recordingConsent: row.recordingConsent,
    firstMetAt: row.firstMetAt?.toISOString() ?? null,
    lastMetAt: row.lastMetAt?.toISOString() ?? null,
    encounterCount: row.encounterCount,
    lastPlace: last?.place ?? null,
    verified: Boolean(identity),
  };
}

/** Unbound `people/` pages: names consolidation heard but nobody has met. */
export async function unboundPeoplePages(x: Exec, owner: string) {
  const rows = await x
    .select({ slug: memoryPages.slug, title: memoryPages.title, summary: memoryPages.summary, updatedAt: memoryPages.updatedAt })
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), isNull(memoryPages.personId), sql`${memoryPages.slug} like 'people/%'`))
    .orderBy(desc(memoryPages.updatedAt))
    .limit(100);
  return rows.map((r) => ({ ...r, updatedAt: r.updatedAt.toISOString() }));
}

export interface PersonDetail {
  person: PersonRow & { verified: boolean };
  identities: { kind: string; value: string }[];
  encounters: EncounterRow[];
  page: { slug: string; title: string; summary: string; body: string; edges: string[]; updatedAt: string } | null;
  entries: { id: string; text: string; kind: string; source: string; createdAt: string }[];
  commitments: {
    open: CommitmentLite[];
    proposed: CommitmentLite[];
    closed: CommitmentLite[];
  };
  suggestions: Suggestion[];
}

export interface CommitmentLite {
  id: string;
  title: string;
  status: string;
  due: string | null;
  counterpart: string | null;
  createdAt: string;
}

/** "What do I know about X" in one call (definition of done #5). `userId`
 *  scopes commitments, which are user-scoped; null skips them. */
export async function personDetail(x: Exec, owner: string, id: string, userId: string | null): Promise<PersonDetail | null> {
  const person = await resolveLive(x, owner, id);
  if (!person) return null;

  const identities = await x
    .select({ kind: personIdentities.kind, value: personIdentities.value })
    .from(personIdentities)
    .where(and(eq(personIdentities.owner, owner), eq(personIdentities.personId, person.id)));

  const encounterRows = await x
    .select()
    .from(encounters)
    .where(and(eq(encounters.owner, owner), eq(encounters.personId, person.id)))
    .orderBy(desc(encounters.at))
    .limit(200);

  const [page] = await x
    .select()
    .from(memoryPages)
    .where(and(eq(memoryPages.owner, owner), eq(memoryPages.personId, person.id)))
    .limit(1);

  const entryRows = await x
    .select({
      id: memoryEntries.id,
      text: memoryEntries.text,
      kind: memoryEntries.kind,
      source: memoryEntries.source,
      createdAt: memoryEntries.createdAt,
    })
    .from(memoryEntryPeople)
    .innerJoin(memoryEntries, eq(memoryEntries.id, memoryEntryPeople.entryId))
    .where(
      and(eq(memoryEntryPeople.personId, person.id), eq(memoryEntries.owner, owner), isNull(memoryEntries.deletedAt)),
    )
    .orderBy(desc(memoryEntries.createdAt))
    .limit(50);

  const buckets: PersonDetail["commitments"] = { open: [], proposed: [], closed: [] };
  if (userId) {
    const rows = await x
      .select({
        id: commitments.id,
        title: commitments.title,
        status: commitments.status,
        due: commitments.due,
        counterpart: commitments.counterpart,
        createdAt: commitments.createdAt,
      })
      .from(commitments)
      .where(and(eq(commitments.userId, userId), eq(commitments.personId, person.id)))
      .orderBy(asc(commitments.createdAt));
    for (const c of rows) {
      buckets[commitmentBucket(c.status)].push({ ...c, createdAt: c.createdAt.toISOString() });
    }
  }

  return {
    person: { ...person, verified: identities.length > 0 },
    identities,
    encounters: encounterRows,
    page: page
      ? {
          slug: page.slug,
          title: page.title,
          summary: page.summary,
          body: page.body,
          edges: page.edges,
          updatedAt: page.updatedAt.toISOString(),
        }
      : null,
    entries: entryRows.map((e) => ({ ...e, createdAt: e.createdAt.toISOString() })),
    commitments: buckets,
    suggestions: await nameSuggestions(x, owner, person.name, person.id),
  };
}

/** Fields the owner may edit directly (PATCH). Contacts are replaced as a
 *  whole here — this is the owner correcting their own record. */
export interface PersonPatch {
  name?: string;
  company?: string | null;
  role?: string | null;
  bio?: string | null;
  emails?: string[];
  phones?: string[];
  links?: string[];
  socials?: Record<string, string> | null;
  photoUrl?: string | null;
  avatar?: number | null;
}

export async function patchPerson(x: Exec, owner: string, id: string, patch: PersonPatch): Promise<PersonRow> {
  const person = await resolveLive(x, owner, id);
  if (!person) throw new PeopleError(404, "person not found");
  const set: Partial<typeof people.$inferInsert> = { updatedAt: new Date() };
  if (patch.name !== undefined) {
    const name = patch.name.trim();
    if (!name) throw new PeopleError(400, "name cannot be empty");
    set.name = name; // slug stays frozen (§4 rules)
  }
  for (const k of ["company", "role", "bio", "photoUrl"] as const) {
    if (patch[k] !== undefined) set[k] = patch[k]?.trim() || null;
  }
  if (patch.avatar !== undefined) set.avatar = patch.avatar;
  if (patch.socials !== undefined) set.socials = patch.socials;
  if (patch.links !== undefined) set.links = patch.links.map((l) => l.trim()).filter(Boolean);

  // Contact edits keep the identity index in step: removing an email from
  // the card removes it as a way to match this person. A contact that
  // already identifies someone else is refused rather than written to the
  // card while the index silently keeps pointing at the other person.
  const wanted = identitiesOf({ emails: patch.emails ?? [], phones: patch.phones ?? [] });
  if (wanted.length > 0) {
    const taken = await x
      .select({ kind: personIdentities.kind, value: personIdentities.value, personId: personIdentities.personId })
      .from(personIdentities)
      .where(
        and(
          eq(personIdentities.owner, owner),
          ne(personIdentities.personId, person.id),
          or(...wanted.map((i) => and(eq(personIdentities.kind, i.kind), eq(personIdentities.value, i.value)))),
        ),
      );
    if (taken.length > 0) {
      const t = taken[0];
      throw new PeopleError(409, `${t.kind} ${t.value} already belongs to another person (${t.personId}); merge them instead`);
    }
  }
  const nextIds: Identity[] = [];
  if (patch.emails !== undefined) {
    const emails = identitiesOf({ emails: patch.emails }).map((i) => i.value);
    set.emails = emails;
    await x
      .delete(personIdentities)
      .where(and(eq(personIdentities.owner, owner), eq(personIdentities.personId, person.id), eq(personIdentities.kind, "email")));
    nextIds.push(...emails.map((value) => ({ kind: "email" as const, value })));
  }
  if (patch.phones !== undefined) {
    const phones = identitiesOf({ phones: patch.phones }).map((i) => i.value);
    set.phones = phones;
    await x
      .delete(personIdentities)
      .where(and(eq(personIdentities.owner, owner), eq(personIdentities.personId, person.id), eq(personIdentities.kind, "phone")));
    nextIds.push(...phones.map((value) => ({ kind: "phone" as const, value })));
  }
  const [updated] = await x.update(people).set(set).where(eq(people.id, person.id)).returning();
  await attachIdentities(x, owner, person.id, nextIds);
  return updated;
}
