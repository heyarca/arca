import { and, asc, eq, inArray, isNotNull, isNull, not, or, sql } from "drizzle-orm";
import { union } from "drizzle-orm/pg-core";
import {
  commitmentNodes, commitments, devices, encounters, feedbackEvents, memoryEntries, memoryEntryPeople,
  memoryPages, memoryRuns, memoryViews, people, personIdentities, users,
} from "@/lib/db/schema";
import type { DbTransaction as Tx } from "@/lib/db/lock";

async function scope(tx: Tx, owner: string) {
  const userId = owner.slice(5);
  const linked = await tx.select({ id: devices.id }).from(devices).where(eq(devices.userId, userId)).for("share");
  // Use the same promotion lock as people/promote.ts. Only current claims count.
  await tx.execute(sql`select pg_advisory_xact_lock(hashtext(${"people-promote:" + owner}))`);
  // An invite wrote under its address before the account existed. Sign-in has verified the same one.
  const [{ email }] = await tx.select({ email: users.email }).from(users).where(eq(users.id, userId));
  const invite = (table: typeof people | typeof memoryEntries | typeof memoryPages | typeof memoryViews) =>
    tx.select({ owner: table.owner }).from(table).where(sql`lower(${table.owner}) = ${"email:" + email.toLowerCase()}`);
  // Encounters and identities always hang on a person of the same owner.
  const invited = await union(invite(memoryEntries), invite(people), invite(memoryPages), invite(memoryViews));
  const owners = [owner, ...linked.map(({ id }) => "device:" + id), ...invited.map((row) => row.owner)];
  const entries = inArray(memoryEntries.owner, owners);
  const persons = inArray(people.owner, owners);
  const entryIds = tx.select({ id: memoryEntries.id }).from(memoryEntries).where(entries);
  const personIds = tx.select({ id: people.id }).from(people).where(persons);
  // Everybody starts in an organization of their own, and board tasks always name one. Shared means
  // somebody else can see it.
  const colleague = sql`exists (select 1 from ${users} u where u.organization_id = ${commitments.organizationId} and u.id <> ${userId})`;
  const personal = and(eq(commitments.userId, userId), or(isNull(commitments.organizationId), not(colleague)));
  const ids = tx.select({ id: commitments.id }).from(commitments).where(personal);
  const nodes = inArray(commitmentNodes.commitmentId, ids);
  const nodeIds = tx.select({ id: commitmentNodes.id }).from(commitmentNodes).where(nodes);
  const byCommitment = inArray(feedbackEvents.commitmentId, ids);
  const byNode = inArray(feedbackEvents.nodeId, nodeIds);
  const feedback = and(eq(feedbackEvents.userId, userId), or(byCommitment, byNode));
  return { userId, owners, entries, persons, entryIds, personIds, personal, nodes, feedback, byCommitment, byNode };
}

export async function exportLegacy(tx: Tx, owner: string) {
  const s = await scope(tx, owner);
  return {
    memory_entries: await tx.select().from(memoryEntries).where(s.entries),
    memory_pages: await tx.select().from(memoryPages).where(inArray(memoryPages.owner, s.owners)),
    memory_views: await tx.select().from(memoryViews).where(inArray(memoryViews.owner, s.owners)),
    people: await tx.select().from(people).where(s.persons),
    person_identities: await tx.select().from(personIdentities).where(inArray(personIdentities.owner, s.owners)),
    encounters: await tx.select().from(encounters).where(inArray(encounters.owner, s.owners)),
    memory_entry_people: await tx.select().from(memoryEntryPeople).where(and(
      inArray(memoryEntryPeople.entryId, s.entryIds), inArray(memoryEntryPeople.personId, s.personIds),
    )),
    commitments: await tx.select().from(commitments).where(s.personal),
    commitment_nodes: await tx.select().from(commitmentNodes).where(s.nodes),
    feedback_events: await tx.select().from(feedbackEvents).where(s.feedback),
  };
}

export async function eraseLegacy(tx: Tx, owner: string) {
  const s = await scope(tx, owner);
  // Waits for a consolidation that is saving, so its pages are there to be removed below.
  await tx.select({ id: memoryEntries.id }).from(memoryEntries).where(s.entries)
    .orderBy(asc(memoryEntries.id)).for("update");
  await tx.delete(feedbackEvents).where(s.feedback);
  // Feedback can reference a foreign commitment or node. Preserve the other author's text.
  await tx.update(feedbackEvents).set({ commitmentId: null }).where(s.byCommitment);
  await tx.update(feedbackEvents).set({ nodeId: null }).where(s.byNode);
  await tx.delete(commitmentNodes).where(s.nodes);
  await tx.delete(commitments).where(s.personal);
  await tx.update(commitments).set({ personId: null }).where(and(
    eq(commitments.userId, s.userId), isNotNull(commitments.organizationId), inArray(commitments.personId, s.personIds),
  ));
  await tx.delete(memoryEntryPeople).where(or(
    inArray(memoryEntryPeople.entryId, s.entryIds), inArray(memoryEntryPeople.personId, s.personIds),
  ));
  await tx.delete(personIdentities).where(inArray(personIdentities.owner, s.owners));
  await tx.delete(encounters).where(inArray(encounters.owner, s.owners));
  await tx.delete(memoryPages).where(inArray(memoryPages.owner, s.owners));
  await tx.delete(memoryViews).where(inArray(memoryViews.owner, s.owners));
  await tx.delete(memoryRuns).where(inArray(memoryRuns.owner, s.owners));
  await tx.delete(memoryEntries).where(s.entries);
  await tx.delete(people).where(s.persons);
}
