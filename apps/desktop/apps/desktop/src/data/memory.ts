import type {
  BrainData, ClaimPredicate, EventChannel, Evidence, Fact, MutualPromise, PersonDossier, PersonSummary, PromiseState, RecentConversation,
} from "./brain";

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

export type SpecialEpisodeKind = "founding" | "launch" | "talk" | "travel" | "birthday" | "deal" | "graduation" | "moment";

/** Small, deterministic rule set for moments that deserve a visual marker. */
export function specialEpisodeKind(episode: MemoryEpisode, day: Pick<MemoryDay, "decisions" | "promises" | "people">): SpecialEpisodeKind | null {
  const text = `${episode.title ?? ""} ${episode.tldr ?? ""}`.toLocaleLowerCase();
  if (/(found|founded|founding|설립|창업|창립)/.test(text)) return "founding";
  if (/(launch|launched|출시|런칭|공개|demo day|데모데이)/.test(text)) return "launch";
  if (/(talk|speaker|keynote|발표|강연|인터뷰)/.test(text)) return "talk";
  if (/(travel|trip|moved|move|이사|여행|출장)/.test(text)) return "travel";
  if (/(birthday|생일)/.test(text)) return "birthday";
  if (/(deal|signed|signing|contract|계약|서명|투자)/.test(text)) return "deal";
  if (/(graduat|졸업)/.test(text)) return "graduation";
  if (day.decisions.length > 0 || day.promises.length >= 2 || day.people.length >= 3) return "moment";
  return null;
}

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

export interface MemoryData {
  memorySequence?(): Promise<number>;
  memoryIndex(): Promise<MemoryIndex>;
  memoryEntity(id: string): Promise<MemoryPage>;
  memorySearch(query: string): Promise<{ claims: MemoryClaim[] }>;
  /** Writings are the person's own words; highlights are quotes saved from an assistant reply. */
  memoryWritings?(): Promise<{ writings: MemoryClaim[]; highlights?: MemoryClaim[] }>;
  /** Forgets one saved writing by revoking its highlight evidence event; a stale revision fails. */
  forgetWriting?(claimId: string, expectedRevision: number): Promise<{ forgotten: true; revision: number }>;
  /** Days strictly before `before` (YYYY-MM-DD), newest first, a page at a time. */
  memoryDays?(before: string | null, offsetMinutes: number, lang?: string): Promise<{ days: MemoryDay[] }>;
  /** Writes a missing day's entry on the subscription engine. */
  summarizeDay?(day: string, offsetMinutes: number, lang: string): Promise<{ summary?: string | null; generated: boolean; deferred?: boolean }>;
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

function openPromisesOf(entry: MemoryEntryRow, index: MemoryIndex): MemoryPromise[] {
  return index.promises.filter((p) => p.status === "open" && (p.promisorId === index.ownerId || p.beneficiaryId === index.ownerId) && (entry.kind === "project"
    ? p.projectIds.includes(entry.id)
    : p.promisorId === entry.id || p.beneficiaryId === entry.id));
}

export function buildSection(index: MemoryIndex, kind: "person" | "project", now: Date = new Date()): Section {
  const byRecent = (a: SectionRow, b: SectionRow) => (b.lastAt ?? -1) - (a.lastAt ?? -1) || a.name.localeCompare(b.name);
  const rows = index.entries.filter((entry) => entry.kind === kind && entry.id !== index.ownerId).map((entry) => {
    const open = openPromisesOf(entry, index).sort((a, b) => comparePromises(a, b, now));
    return { row: { ...entry, promiseCount: open.length, overdue: open.some((p) => isOverdue(p, now)) }, first: open[0] };
  });
  const needsYou = rows.filter(({ row }) => row.promiseCount > 0).sort((a, b) =>
    Number(b.row.overdue) - Number(a.row.overdue)
    || (a.first && b.first ? dueKey(a.first) - dueKey(b.first) : 0)
    || byRecent(a.row, b.row)).map(({ row }) => row);
  const rest = rows.filter(({ row }) => row.promiseCount === 0).map(({ row }) => row).sort(byRecent);
  return { needsYou, rest };
}

export function openOwnerPromises(index: MemoryIndex, now: Date = new Date()): MemoryPromise[] {
  return index.promises
    .filter(p => p.status === "open" && (p.promisorId === index.ownerId || p.beneficiaryId === index.ownerId))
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

export function searchIndex(index: MemoryIndex, query: string, notes: MemoryClaim[] = []): SearchGroups {
  const needle = query.trim().toLocaleLowerCase();
  const has = (...values: (string | null | undefined)[]) => values.some((value) => value?.toLocaleLowerCase().includes(needle));
  const entries = index.entries.filter((entry) => entry.id !== index.ownerId && has(entry.name, entry.role, entry.org?.name));
  return {
    people: entries.filter((entry) => entry.kind === "person"),
    projects: entries.filter((entry) => entry.kind === "project"),
    others: entries.filter((entry) => entry.kind === "org" || entry.kind === "topic"),
    promises: index.promises.filter((p) => p.status === "open" && has(p.action, entityName(index, p.promisorId), entityName(index, p.beneficiaryId))),
    decisions: sortedDecisions(index).filter((d) => has(d.value, d.why)),
    notes,
  };
}

// ---------------------------------------------------------------------------
// The Living Dossier reads BrainData; this adapter feeds it from the daemon
// page. It is read-only: the dossier hides its edit controls.
// ---------------------------------------------------------------------------

function iso(ms: number): string {
  return new Date(ms).toISOString();
}

function evidenceOf(source: MemorySource): Evidence {
  return {
    citation: { eventId: source.eventId, span: { kind: "record" } },
    polarity: source.polarity ?? "supports",
    channel: source.channel,
    occurredAt: iso(source.occurredAt),
    quote: source.quote,
  };
}

function factOf(claim: MemoryClaim): Fact {
  return {
    id: claim.id,
    slotKey: claim.slotKey,
    predicate: claim.predicate,
    value: claim.value,
    objectEntityId: claim.objectEntityId,
    validFrom: iso(claim.validFrom),
    validTo: claim.validTo === null ? null : iso(claim.validTo),
    learnedFrom: iso(claim.evidence[0]?.occurredAt ?? claim.validFrom),
    learnedTo: claim.superseded ? iso(claim.validTo ?? claim.validFrom) : null,
    confidence: 1,
    evidence: claim.evidence.map(evidenceOf),
    supersedesValue: null,
    source: claim.provenance,
  };
}

/** The mutual book maps live states; callers leave retired (discarded) rows out. */
function mutualOf(promise: MemoryPromise & { status: PromiseState }, personId: string): MutualPromise {
  const theyOwe = promise.promisorId === personId;
  return {
    id: promise.id,
    direction: theyOwe ? "owedToMe" : "owedByMe",
    action: promise.action,
    counterpartyId: personId,
    state: promise.status,
    dueAt: promise.dueAt === null ? null : iso(promise.dueAt),
    dueLocalDate: promise.dueLocalDate,
    dueTimezone: promise.dueTimezone,
    evidence: promise.source ? evidenceOf(promise.source) : null,
  };
}

export function dossierOf(page: MemoryPage, ownerId: string, org: { name: string } | null = null): PersonDossier {
  const lastAt = page.events[0]?.occurredAt ?? null;
  // A discarded to-do is retired, so it stays out of the mutual promise book.
  const promises = [...page.owedBy, ...page.owedTo]
    .filter((p): p is MemoryPromise & { status: PromiseState } => (p.promisorId === ownerId || p.beneficiaryId === ownerId) && p.status !== "discarded")
    .map((p) => mutualOf(p, page.entity.id));
  const conversations: RecentConversation[] = page.events.map((event) => ({
    eventId: event.eventId,
    channel: event.channel,
    occurredAt: iso(event.occurredAt),
    title: event.title ?? "",
    quote: event.tldr ?? null,
    threadId: event.threadId,
    meetingId: event.meetingId ?? null,
  }));
  return {
    revision: 0,
    person: { id: page.entity.id, displayName: page.entity.name, affiliation: org?.name ?? null, lastContactAt: lastAt === null ? null : iso(lastAt), openPromises: promises.length },
    aliases: [],
    facts: page.facts.filter((claim) => claim.predicate !== "works_at" && claim.predicate !== "works_on").map(factOf),
    tasks: [],
    conversations,
    promises,
    changes: page.history.map(factOf),
    links: page.links.map((link) => ({ id: link.id, kind: link.kind, displayName: link.name })),
    mergedInto: null,
  };
}

function readOnly(): Promise<never> {
  return Promise.reject(new Error("the desktop memory is read-only here"));
}

export function liveBrain(memory: MemoryData, ownerId: string): BrainData {
  return {
    readOnly: true,
    listPeople: async (): Promise<PersonSummary[]> => {
      const index = await memory.memoryIndex();
      return index.entries.filter((e) => e.kind === "person" && e.id !== index.ownerId)
        .map((e) => ({ id: e.id, displayName: e.name, affiliation: e.org?.name ?? null, lastContactAt: e.lastAt === null ? null : iso(e.lastAt), openPromises: 0 }));
    },
    getPersonDossier: async (personId) => {
      const page = await memory.memoryEntity(personId);
      const org = page.links.find((link) => link.kind === "org") ?? null;
      return dossierOf(page, ownerId, org);
    },
    dispatchGesture: readOnly,
    threadAnnotations: (threadId) => Promise.resolve({ threadId, highlights: [], reactions: [], statuses: [] }),
    updatePerson: readOnly,
    addClaim: readOnly,
    closeClaim: readOnly,
    addAlias: readOnly,
    removeAlias: readOnly,
    mergePeople: readOnly,
    addPromise: readOnly,
    addSignal: readOnly,
    subscribePerson: () => () => undefined,
    unsubscribePerson: () => undefined,
  };
}

export function hasMemory(data: object): data is MemoryData {
  return typeof (data as Partial<MemoryData>).memoryIndex === "function"
    && typeof (data as Partial<MemoryData>).memoryEntity === "function";
}

/** Minutes east of UTC on this device, as the Biography day buckets expect. */
export function timezoneOffset(now: Date = new Date()): number {
  return -now.getTimezoneOffset();
}
