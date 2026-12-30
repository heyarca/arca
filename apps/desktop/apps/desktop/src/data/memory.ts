import type { ClaimPredicate, EventChannel } from "./brain";
import { isMeetingOwner, isSelfWord } from "./meetingOwner";

// The local Brain as the Memory screen reads it: GET /v3/memory (index),
// /v3/memory/entities/:id (one page), /v3/memory/search?q= (remembered notes).
// Times are epoch milliseconds, as the daemon stores them.

export type MemoryKind = "person" | "org" | "project" | "topic";

export type MemorySource = {
  eventId: string;
  channel: EventChannel;
  occurredAt: number;
  threadId: string | null;
  /** The local meeting it was said in (its notes page), when it came from one. */
  meetingId?: string | null;
  title: string | null;
  quote: string;
  before: string;
  after: string;
  polarity?: "supports" | "contradicts";
};

export type MemoryEntryRow = {
  id: string;
  kind: MemoryKind;
  name: string;
  lastAt: number | null;
  role: string | null;
  org: { id: string; name: string } | null;
};

export type MemoryPromise = {
  id: string;
  promisorId: string;
  beneficiaryId: string;
  projectIds: string[];
  action: string;
  status: "open" | "snoozed" | "done" | "broken" | "discarded";
  /** Epoch ms a snoozed promise wakes at (absent on older daemons). */
  snoozeUntil?: number | null;
  dueAt: number | null;
  dueLocalDate: string | null;
  dueTimezone: string | null;
  source: MemorySource | null;
  /** A to-do typed in Actions; only these offer discard and reopen. */
  todo?: boolean;
  unclearWhose?: boolean;
};

export type MemoryClaim = {
  id: string;
  subjectId: string;
  slotKey: string;
  predicate: ClaimPredicate;
  value: string;
  objectEntityId: string | null;
  validFrom: number;
  validTo: number | null;
  provenance: "ai" | "user" | "verified";
  superseded: boolean;
  /** The store sequence this claim generation was recorded at; a forget request names it. */
  revision?: number;
  why: string | null;
  decidedBy: string | null;
  evidence: MemorySource[];
};

export type MemoryDecision = MemoryClaim & { replacedBy: string | null };

export type MemoryIndex = {
  ownerId: string;
  entries: MemoryEntryRow[];
  promises: MemoryPromise[];
  decisions: MemoryDecision[];
  /** Visible Brain claims plus open promises: the Insights "Memories" count. */
  memoryCount?: number;
};

/** One event as a link to its source: a chat thread or a local meeting. */
export type MemoryEpisode = {
  eventId: string;
  channel: EventChannel;
  occurredAt: number;
  threadId: string | null;
  meetingId?: string | null;
  /** A note the person wrote in Memory (desktop_chat/notes.rs). */
  noteId?: string | null;
  title: string | null;
  durationMs?: number | null;
  tldr?: string | null;
};

export type MemoryPage = {
  entity: { id: string; kind: MemoryKind; name: string };
  facts: MemoryClaim[];
  history: MemoryClaim[];
  owedBy: MemoryPromise[];
  owedTo: MemoryPromise[];
  events: MemoryEpisode[];
  links: { id: string; kind: MemoryKind; name: string }[];
};

/** One Biography entry: a local calendar day and what happened in it. */
export type MemoryDay = {
  day: string;
  key: string;
  summary: string | null;
  episodes: MemoryEpisode[];
  people: { id: string; name: string }[];
  promises: MemoryPromise[];
  decisions: MemoryDecision[];
};

export type PersonIdentity = {
  suggestion: { id: string; name: string } | null;
  aliases: string[];
  undo: number | null;
};
export type PersonReview = { action: "join" | "dismiss"; other: string } | { action: "undo"; seq: number };

export interface MemoryData {
  memorySequence?(): Promise<number>;
  memoryIndex(): Promise<MemoryIndex>;
  memoryEntity(id: string): Promise<MemoryPage>;
  personIdentity?(id: string): Promise<PersonIdentity>;
  reviewPerson?(id: string, review: PersonReview): Promise<{ id: string }>;
  memorySearch(query: string): Promise<{ claims: MemoryClaim[] }>;
  /** Writings are the person's own words; highlights are quotes saved from an assistant reply. */
  memoryWritings?(): Promise<{ writings: MemoryClaim[]; highlights?: MemoryClaim[] }>;
  /** Forgets one saved writing by revoking its highlight evidence event; a stale revision fails. */
  forgetWriting?(claimId: string, expectedRevision: number): Promise<{ forgotten: true; revision: number }>;
  /** Days strictly before `before` (YYYY-MM-DD), newest first, a page at a time. */
  memoryDays?(before: string | null, offsetMinutes: number, lang?: string): Promise<{ days: MemoryDay[] }>;
}

// ---------------------------------------------------------------------------
// Promise timing. A local-date deadline is overdue once that calendar date has
// passed in its own zone; an instant is overdue once it is in the past.
// ---------------------------------------------------------------------------

export function isOverdue(promise: MemoryPromise, now: Date = new Date()): boolean {
  if (promise.status !== "open") return false;
  if (promise.dueAt !== null) return promise.dueAt < now.getTime();
  if (promise.dueLocalDate && promise.dueTimezone) {
    const today = new Intl.DateTimeFormat("en-CA", { timeZone: promise.dueTimezone, year: "numeric", month: "2-digit", day: "2-digit" }).format(now);
    return today > promise.dueLocalDate;
  }
  return false;
}

/** A sortable due instant; no deadline sorts last. */
export function dueKey(promise: MemoryPromise): number {
  if (promise.dueAt !== null) return promise.dueAt;
  if (promise.dueLocalDate) return Date.parse(`${promise.dueLocalDate}T23:59:59Z`);
  return Number.POSITIVE_INFINITY;
}

/** Overdue first, then the nearest due date, then ledger order. */
export function comparePromises(a: MemoryPromise, b: MemoryPromise, now: Date = new Date()): number {
  const overdue = Number(isOverdue(b, now)) - Number(isOverdue(a, now));
  return overdue !== 0 ? overdue : dueKey(a) - dueKey(b);
}

// ---------------------------------------------------------------------------
// Sections. People and Projects open with a pinned "Needs you" group: entities
// with an open promise in either direction, overdue first, then the nearest
// due date, then the most recent interaction. Everyone else follows by most
// recent interaction.
// ---------------------------------------------------------------------------

export type SectionRow = MemoryEntryRow & { promiseCount: number; overdue: boolean };
export type Section = { needsYou: SectionRow[]; rest: SectionRow[] };

/** Whether an entry is about someone or something other than the person using Arca. A recording files what
 * they said under a person with their name, or "Me", apart from the owner's own entry. */
export function isListed(index: MemoryIndex, entry: { id: string }, ownerName: string | null): boolean {
  return !isOwner(index, entry.id, ownerName);
}

export function buildSection(index: MemoryIndex, kind: "person" | "project", ownerName: string | null, now: Date = new Date()): Section {
  const byRecent = (a: SectionRow, b: SectionRow) => (b.lastAt ?? -1) - (a.lastAt ?? -1) || a.name.localeCompare(b.name);
  const theirs = openOwnerPromises(index, now, ownerName);
  const rows = index.entries.filter((entry) => entry.kind === kind && isListed(index, entry, ownerName)).map((entry) => {
    const open = theirs.filter((p) => entry.kind === "project" ? p.projectIds.includes(entry.id) : p.promisorId === entry.id || p.beneficiaryId === entry.id);
    return { row: { ...entry, promiseCount: open.length, overdue: open.some((p) => isOverdue(p, now)) }, first: open[0] };
  });
  const needsYou = rows.filter(({ row }) => row.promiseCount > 0).sort((a, b) =>
    Number(b.row.overdue) - Number(a.row.overdue)
    || (a.first && b.first ? dueKey(a.first) - dueKey(b.first) : 0)
    || byRecent(a.row, b.row)).map(({ row }) => row);
  const rest = rows.filter(({ row }) => row.promiseCount === 0).map(({ row }) => row).sort(byRecent);
  return { needsYou, rest };
}

/** Whether an entry is the person using Arca. A recording files what they said under a person with their name, or "Me", never under the owner. */
export function isOwner(index: MemoryIndex, id: string, ownerName: string | null): boolean {
  if (id === index.ownerId) return true;
  // Someone the index has no name for could be anyone; isMeetingOwner reads a blank name as the owner's. A
  // project or a company can have a person's name.
  const entry = index.entries.find((entry) => entry.id === id);
  return entry?.kind === "person" && Boolean(entry.name.trim()) && isMeetingOwner(entry.name, ownerName ?? "");
}

/** A promise the owner made. */
export function isOwnersPromise(index: MemoryIndex, promise: MemoryPromise, ownerName: string | null): boolean {
  if (promise.unclearWhose) return false;
  if (promise.source?.meetingId || promise.source?.channel === "recording") return promise.promisorId === index.ownerId;
  return isOwner(index, promise.promisorId, ownerName);
}

/** What someone else promised the owner. "Me" in a recording is whoever was speaking, so only their own name counts there. */
export function isPromisedToOwner(index: MemoryIndex, promise: MemoryPromise, ownerName: string | null): boolean {
  if (promise.unclearWhose || !isOwner(index, promise.beneficiaryId, ownerName)) return false;
  if (promise.beneficiaryId === index.ownerId || !(promise.source?.meetingId || promise.source?.channel === "recording")) return true;
  return !isSelfWord(index.entries.find((entry) => entry.id === promise.beneficiaryId)?.name ?? "");
}

/** What the owner promised and what is promised to them. */
export function openOwnerPromises(index: MemoryIndex, now: Date = new Date(), ownerName: string | null = null): MemoryPromise[] {
  return index.promises
    .filter(p => p.status === "open" && (isOwnersPromise(index, p, ownerName) || isPromisedToOwner(index, p, ownerName)))
    .sort((a, b) => comparePromises(a, b, now));
}

/** Open promises split by direction from the owner's view, each sorted overdue-first. */
export function promiseGroups(index: MemoryIndex, now: Date = new Date()): { iOwe: MemoryPromise[]; owedToMe: MemoryPromise[] } {
  const open = openOwnerPromises(index, now);
  return {
    iOwe: open.filter((p) => p.promisorId === index.ownerId),
    owedToMe: open.filter((p) => p.beneficiaryId === index.ownerId && p.promisorId !== index.ownerId),
  };
}

/** Decisions newest first; a replaced one keeps its place, struck through by the view. */
export function sortedDecisions(index: MemoryIndex): MemoryDecision[] {
  return [...index.decisions].sort((a, b) => b.validFrom - a.validFrom || a.id.localeCompare(b.id));
}

/** The decisions sharing one decision's subject and topic slot, oldest first. */
export function decisionHistory(index: MemoryIndex, decision: MemoryDecision): MemoryDecision[] {
  return index.decisions.filter((d) => d.subjectId === decision.subjectId && d.slotKey === decision.slotKey)
    .sort((a, b) => a.validFrom - b.validFrom);
}

export function entityName(index: MemoryIndex, id: string): string | null {
  return index.entries.find((entry) => entry.id === id)?.name ?? null;
}

// ---------------------------------------------------------------------------
// Search: grouped results across every section, plus topics and orgs that the
// nav never lists. Substring matching, so one-syllable Korean names match.
// ---------------------------------------------------------------------------

export type SearchGroups = {
  people: MemoryEntryRow[];
  projects: MemoryEntryRow[];
  others: MemoryEntryRow[];
  promises: MemoryPromise[];
  decisions: MemoryDecision[];
  notes: MemoryClaim[];
};

export function searchIndex(index: MemoryIndex, query: string, ownerName: string | null, notes: MemoryClaim[] = []): SearchGroups {
  const needle = query.trim().toLocaleLowerCase();
  const has = (...values: (string | null | undefined)[]) => values.some((value) => value?.toLocaleLowerCase().includes(needle));
  const entries = index.entries.filter((entry) => isListed(index, entry, ownerName) && has(entry.name, entry.role, entry.org?.name));
  return {
    people: entries.filter((entry) => entry.kind === "person"),
    projects: entries.filter((entry) => entry.kind === "project"),
    others: entries.filter((entry) => entry.kind === "org" || entry.kind === "topic"),
    promises: index.promises.filter((p) => p.status === "open" && has(p.action, entityName(index, p.promisorId), entityName(index, p.beneficiaryId))),
    decisions: sortedDecisions(index).filter((d) => has(d.value, d.why)),
    notes,
  };
}

/** What a fact said before, newest first. Correcting a fact closes its old row twice: once as what Arca
 * used to believe (superseded), once as what was true until then. Only the second is history. */
export function earlierValues(page: MemoryPage, fact: MemoryClaim): MemoryClaim[] {
  return page.history.filter((c) => c.slotKey === fact.slotKey && !c.superseded && c.validTo !== null)
    .sort((a, b) => (b.validTo ?? 0) - (a.validTo ?? 0));
}

export function hasMemory(data: object): data is MemoryData {
  return typeof (data as Partial<MemoryData>).memoryIndex === "function"
    && typeof (data as Partial<MemoryData>).memoryEntity === "function";
}

/** Minutes east of UTC on this device, as the Biography day buckets expect. */
export function timezoneOffset(now: Date = new Date()): number {
  return -now.getTimezoneOffset();
}
