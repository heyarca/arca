/**
 * Writers that turn what other surfaces captured into people records
 * (docs/ARCA-PEOPLE.md §6 step 2).
 *
 *  - ringWebIntake: the public web ring form (§5.3, append-only)
 *  - recordConversation: an arca-connect conversation summary — encounter,
 *    `about` facts, "them" promises as person-linked memory, "me" promises as
 *    commitments (§5.5) — consent-gated on the server (§5.1)
 */

import { and, eq, isNull } from "drizzle-orm";

import { commitmentNodes, commitments, memoryEntries, users } from "@/lib/db/schema";
import { blockedByConsent } from "./logic";
import {
  addEncounter,
  consentsOf,
  linkEntry,
  peopleDb,
  PeopleError,
  resolveLive,
  upsertPerson,
  type Database,
  type Tx,
} from "./store";

/* ------------------------------------------------------------------ *
 * Web ring form (§5.3)
 * ------------------------------------------------------------------ */

export interface RingWebInput {
  id: string;
  name: string;
  phone?: string;
  email?: string;
  affiliation?: string;
  note?: string;
  occurredAt: string;
  location?: { lat?: number; lng?: number; label?: string };
}

/**
 * The owner the public ring form writes to: the account whose email is the
 * ring owner's. No account → null, and the form keeps today's JSONL + email
 * only. Never taken from the request: this route is unauthenticated.
 */
export async function ringWebOwner(client: Database, ownerEmail: string): Promise<string | null> {
  const [row] = await client
    .select({ id: users.id })
    .from(users)
    .where(eq(users.email, ownerEmail.trim().toLowerCase()))
    .limit(1);
  return row ? `user:${row.id}` : null;
}

/** Mirrors one ring-form submission into people + encounters, append-only.
 *  Returns false (and records nothing) when there is no owner account. */
export async function ringWebIntake(input: RingWebInput, ownerEmail: string): Promise<boolean> {
  const client = await peopleDb();
  if (!client) return false;
  const owner = await ringWebOwner(client, ownerEmail);
  if (!owner) return false;
  await client.transaction(async (tx) => {
    const { person } = await upsertPerson(
      tx,
      owner,
      {
        name: input.name,
        // affiliation is free text ("Toss · 디자이너"); as a public field it
        // only ever fills a blank company on a brand-new row.
        company: input.affiliation ?? null,
        emails: input.email ? [input.email] : [],
        phones: input.phone ? [input.phone] : [],
      },
      "public",
    );
    await addEncounter(tx, owner, person.id, {
      at: new Date(input.occurredAt),
      place: input.location?.label ?? null,
      placeLabel: input.location?.label ?? null,
      lat: input.location?.lat ?? null,
      lng: input.location?.lng ?? null,
      via: "ring",
      source: "ring-web",
      sourceRef: input.id,
      // The web form never asks; null keeps "consent unknown".
      recordingConsent: null,
      note: input.note ?? null,
    });
  });
  return true;
}

/* ------------------------------------------------------------------ *
 * arca-connect conversation (§6 step 2b, 2c)
 * ------------------------------------------------------------------ */

export interface ConversationPromise {
  who: "me" | "them";
  what: string;
  when?: string | null;
}

export interface ConversationInput {
  /** Connect app's Conversation.id — idempotency key for every row below. */
  conversationId: string;
  startedAt: Date;
  place?: string | null;
  title?: string | null;
  topics?: string[];
  promises?: ConversationPromise[];
  about?: { role?: string | null; interests?: string[] | null; howMet?: string | null } | null;
  /** The answer the person gave for this conversation; null = not asked. */
  recordingConsent: boolean | null;
}

export interface ConversationResult {
  encounterId: string;
  remembered: number;
  commitmentIds: string[];
  /** True when nothing they said was kept because they answered "no". */
  blockedByConsent: boolean;
}

const MAX_FACT = 500;

/** Facts the summary carries about the person, as memory entry texts. */
export function conversationFacts(name: string, input: ConversationInput): string[] {
  const out: string[] = [];
  const clip = (s: string) => (s.length > MAX_FACT ? s.slice(0, MAX_FACT) : s);
  const title = input.title?.trim();
  const topics = (input.topics ?? []).map((t) => t.trim()).filter(Boolean);
  if (title || topics.length > 0) {
    out.push(clip(`${name}와 대화: ${[title, topics.join(", ")].filter(Boolean).join(" — ")}`));
  }
  const role = input.about?.role?.trim();
  if (role) out.push(clip(`${name}의 일: ${role}`));
  const interests = (input.about?.interests ?? []).map((i) => i.trim()).filter(Boolean);
  if (interests.length > 0) out.push(clip(`${name}의 관심사: ${interests.join(", ")}`));
  const howMet = input.about?.howMet?.trim();
  if (howMet) out.push(clip(`${name}를 만난 계기: ${howMet}`));
  for (const p of input.promises ?? []) {
    if (p.who !== "them" || !p.what.trim()) continue;
    out.push(clip(`${name}가 약속함: ${p.what.trim()}${p.when?.trim() ? ` (${p.when.trim()})` : ""}`));
  }
  return out;
}

/** Same exact-text dedupe as POST /api/brain/remember: an existing live
 *  entry is linked instead of duplicated. Returns true when it inserted. */
async function rememberLinked(
  tx: Tx,
  owner: string,
  personId: string,
  text: string,
  kind: string,
  sourceRef: string,
  createdAt: Date,
): Promise<boolean> {
  const [dup] = await tx
    .select({ id: memoryEntries.id })
    .from(memoryEntries)
    .where(and(eq(memoryEntries.owner, owner), eq(memoryEntries.text, text), isNull(memoryEntries.deletedAt)))
    .limit(1);
  if (dup) {
    await linkEntry(tx, dup.id, [personId]);
    return false;
  }
  const [row] = await tx
    .insert(memoryEntries)
    .values({ owner, text, kind, source: "conversation", sourceRef, createdAt })
    .returning({ id: memoryEntries.id });
  await linkEntry(tx, row.id, [personId]);
  return true;
}

/**
 * Records one conversation with a known person. The encounter (with the
 * consent answer) is always written — it is a fact that they met. What they
 * said is only remembered when their consent is not "no", checked AFTER the
 * encounter updates the person's rollup, so a "no" given at this very
 * conversation already applies to it.
 */
export async function recordConversation(
  tx: Tx,
  owner: string,
  userId: string | null,
  personId: string,
  input: ConversationInput,
): Promise<ConversationResult> {
  const person = await resolveLive(tx, owner, personId);
  if (!person) throw new PeopleError(404, "person not found");

  const { encounter } = await addEncounter(tx, owner, person.id, {
    at: input.startedAt,
    place: input.place ?? null,
    via: "ring",
    source: "connect",
    sourceRef: `conversation:${input.conversationId}`,
    recordingConsent: input.recordingConsent,
  });

  const consents = await consentsOf(tx, [person.id]);
  // This conversation's own answer wins over the rollup when given.
  const effective = input.recordingConsent === null ? consents : [input.recordingConsent];
  if (blockedByConsent("conversation", effective)) {
    return { encounterId: encounter.id, remembered: 0, commitmentIds: [], blockedByConsent: true };
  }

  let remembered = 0;
  const sourceRef = `conversation:${input.conversationId}`;
  for (const text of conversationFacts(person.name, input)) {
    if (await rememberLinked(tx, owner, person.id, text, "fact", sourceRef, input.startedAt)) remembered++;
  }

  // "me" promises are the user's commitments (Promise Packet lifecycle).
  // Commitments need an account; a device-only owner keeps them as memory.
  const commitmentIds: string[] = [];
  for (const p of input.promises ?? []) {
    if (p.who !== "me" || !p.what.trim()) continue;
    const what = p.what.trim().slice(0, 200);
    if (!userId) {
      const text = `내가 ${person.name}에게 약속함: ${what}${p.when?.trim() ? ` (${p.when.trim()})` : ""}`.slice(0, MAX_FACT);
      if (await rememberLinked(tx, owner, person.id, text, "commitment", sourceRef, input.startedAt)) remembered++;
      continue;
    }
    const sourceQuote = `${sourceRef}:${what}`;
    const [existing] = await tx
      .select({ id: commitments.id })
      .from(commitments)
      .where(and(eq(commitments.userId, userId), eq(commitments.sourceQuote, sourceQuote)))
      .limit(1);
    if (existing) {
      commitmentIds.push(existing.id);
      continue;
    }
    const [row] = await tx
      .insert(commitments)
      .values({
        userId,
        personId: person.id,
        title: what,
        counterpart: person.name,
        due: p.when?.trim() || null,
        outcome: `${person.name}에게 한 약속을 지킴`,
        // Doubles as the idempotency key: one conversation, one promise text.
        sourceQuote,
        sourceKind: "conversation",
        sourceSummary: input.title?.trim() || null,
        status: "detected",
      })
      .returning({ id: commitments.id });
    // Same start → outcome bookends createFromExtraction guarantees, so the
    // commitment graph UI can render it without a model call.
    await tx.insert(commitmentNodes).values([
      { commitmentId: row.id, position: 0, title: "약속 발생", kind: "start", risky: false, status: "pending" },
      { commitmentId: row.id, position: 1, title: what.slice(0, 18), kind: "outcome", risky: false, status: "pending" },
    ]);
    commitmentIds.push(row.id);
  }

  return { encounterId: encounter.id, remembered, commitmentIds, blockedByConsent: false };
}
