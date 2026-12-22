import type {
  Evidence, Fact, PersonSummary, MutualPromise, PersonDossier, ReactionEmoji, GestureRequest, GestureReceipt,
  PersonChange, PersonSubscriber, UnsubscribePerson, RelationshipSignal, ThreadAnnotations, UpdatePersonCommand,
  AddClaimCommand, CloseClaimCommand, AddAliasCommand, RemoveAliasCommand, MergePeopleCommand, AddPromiseCommand,
  AddSignalCommand, BrainData,
} from "../data/brain";

const textEncoder = new TextEncoder();

// In-memory BrainData over synthetic fixtures. Receipt semantics follow the
// harness ledger: UNIQUE(user, origin, command_id) — the same command id with
// the same body is deduplicated, with a different body is rejected.
class MockBrainData implements BrainData {
  private readonly dossiers: Map<string, PersonDossier>;
  private readonly statuses: Map<string, ThreadAnnotations["statuses"]>;
  private readonly receipts = new Map<string, { request: GestureRequest; receipt: GestureReceipt }>();
  private readonly nowMs: number;
  private readonly subscribers = new Map<string, Set<PersonSubscriber>>();
  private readonly signals = new Map<string, RelationshipSignal[]>();
  private seq = 0;

  constructor(
    fixtures: { dossiers: PersonDossier[]; statuses?: Array<{ threadId: string; statuses: ThreadAnnotations["statuses"] }> } = { dossiers: [] },
    options: { now?: string } = {},
  ) {
    this.dossiers = new Map(fixtures.dossiers.map((dossier) => [dossier.person.id, dossier]));
    this.statuses = new Map((fixtures.statuses ?? []).map((row) => [row.threadId, row.statuses]));
    this.nowMs = new Date(options.now ?? "2026-11-30T09:00:00Z").getTime();
  }

  listPeople(query = ""): Promise<PersonSummary[]> {
    const needle = query.trim().toLowerCase();
    const people = [...this.dossiers.values()]
      .filter((dossier) => dossier.mergedInto === null)
      .map((dossier) => dossier.person)
      .filter((person) => person.displayName.toLowerCase().includes(needle));
    return Promise.resolve(people);
  }

  getPersonDossier(personId: string): Promise<PersonDossier | null> {
    return Promise.resolve(this.dossiers.get(personId) ?? null);
  }

  dispatchGesture(request: GestureRequest): Promise<GestureReceipt> {
    const known = this.receipts.get(request.commandId);
    if (known) {
      return Promise.resolve(sameRequest(known.request, request) ? known.receipt : { ...known.receipt, status: "rejected" });
    }
    this.seq += 1;
    const receipt: GestureReceipt = { gestureId: `gesture-${this.seq}`, acceptedSeq: this.seq, status: "accepted" };
    if (request.kind === "highlight" && request.action === "remember") receipt.memoryRef = `memory-${this.seq}`;
    if (request.kind === "highlight" && request.action === "execute") receipt.runId = `run-${this.seq}`;
    if (request.kind === "reaction" && reactionFamily(request.emoji) === "remember") receipt.memoryRef = `memory-${this.seq}`;
    if (request.kind === "reaction" && reactionFamily(request.emoji) === "execute") receipt.runId = `run-${this.seq}`;
    this.receipts.set(request.commandId, { request, receipt });
    return Promise.resolve(receipt);
  }

  updatePerson({ id, displayName }: UpdatePersonCommand): Promise<void> {
    const dossier = this.dossiers.get(id);
    const name = displayName.trim();
    if (!dossier || name.length === 0 || name === dossier.person.displayName) return Promise.resolve();
    // Old display name stays resolvable as a name alias (entity_redirects for
    // the real store is recorded by the worker, not by this projection).
    dossier.aliases = [...dossier.aliases, { id: `alias-${this.seq += 1}`, kind: "name", value: dossier.person.displayName }];
    dossier.person = { ...dossier.person, displayName: name };
    return Promise.resolve();
  }

  addClaim({ subjectId, predicate, value, validFrom, source }: AddClaimCommand): Promise<void> {
    const dossier = this.dossiers.get(subjectId);
    const trimmed = value.trim();
    if (!dossier || trimmed.length === 0) return Promise.resolve();
    const now = new Date(this.nowMs).toISOString();
    let closedValue: string | null = null;
    for (const fact of [...dossier.facts, ...dossier.changes]) {
      const sameSlot = fact.predicate === predicate && fact.validTo === null && fact.learnedTo === null;
      if (!sameSlot || fact.validFrom >= validFrom) continue;
      // Close the replaced version without losing it (history stays readable).
      // A backwards effectivity keeps the validity axis and closes knowledge.
      fact.validTo = validFrom > fact.validFrom ? validFrom : fact.validTo;
      fact.learnedTo = now;
      closedValue = fact.value;
      if (dossier.facts.includes(fact)) {
        dossier.facts = dossier.facts.filter((open) => open !== fact);
        dossier.changes = [fact, ...dossier.changes];
      }
    }
    const fresh: Fact = {
      id: `claim-${this.seq += 1}`,
      slotKey: `${subjectId}+${predicate}`,
      predicate,
      value: trimmed,
      objectEntityId: null,
      validFrom,
      validTo: null,
      learnedFrom: now,
      learnedTo: null,
      confidence: 1,
      evidence: [],
      supersedesValue: closedValue,
      source,
    };
    // The new version is both the open identity claim and a history row.
    dossier.changes = [fresh, ...dossier.changes];
    dossier.facts = [...dossier.facts, fresh];
    this.emit(subjectId, { kind: "fact", fact: fresh });
    return Promise.resolve();
  }

  closeClaim({ claimId, validTo }: CloseClaimCommand): Promise<void> {
    for (const dossier of this.dossiers.values()) {
      const inFacts = dossier.facts.find((row) => row.id === claimId);
      const fact = inFacts ?? dossier.changes.find((row) => row.id === claimId);
      if (fact) {
        if (fact.validTo === null || fact.validTo > validTo) fact.validTo = validTo;
        if (inFacts) {
          dossier.facts = dossier.facts.filter((row) => row.id !== claimId);
          dossier.changes = [fact, ...dossier.changes];
        }
        this.emit(dossier.person.id, { kind: "fact", fact });
        return Promise.resolve();
      }
    }
    return Promise.resolve();
  }

  addAlias({ entityId, kind, value }: AddAliasCommand): Promise<void> {
    const dossier = this.dossiers.get(entityId);
    const trimmed = value.trim();
    if (!dossier || trimmed.length === 0) return Promise.resolve();
    dossier.aliases = [...dossier.aliases, { id: `alias-${this.seq += 1}`, kind, value: trimmed }];
    return Promise.resolve();
  }

  removeAlias({ aliasId }: RemoveAliasCommand): Promise<void> {
    for (const dossier of this.dossiers.values()) {
      dossier.aliases = dossier.aliases.filter((alias) => alias.id !== aliasId);
    }
    return Promise.resolve();
  }

  mergePeople({ fromId, toId }: MergePeopleCommand): Promise<void> {
    const from = this.dossiers.get(fromId);
    const to = this.dossiers.get(toId);
    if (!from || !to || fromId === toId) return Promise.resolve();
    // The redirect lives on the from-dossier; aliases move to the survivor.
    from.mergedInto = toId;
    to.aliases = [...to.aliases, ...from.aliases.map((alias) => ({ ...alias }))];
    from.aliases = [];
    return Promise.resolve();
  }

  addPromise({ promisorId, beneficiaryId, action }: AddPromiseCommand): Promise<void> {
    const trimmed = action.trim();
    if (trimmed.length === 0 || promisorId === beneficiaryId) return Promise.resolve();
    // The same ledger row lands on both parties, direction seen per viewer.
    for (const [viewId, direction, counterpartyId] of [
      [promisorId, "owedByMe", beneficiaryId],
      [beneficiaryId, "owedToMe", promisorId],
    ] as const) {
      const dossier = this.dossiers.get(viewId);
      if (!dossier) continue;
      const promise: MutualPromise = {
        id: `promise-${this.seq += 1}`,
        direction,
        action: trimmed,
        counterpartyId,
        state: "open",
        dueAt: null,
        dueLocalDate: null,
        dueTimezone: null,
        evidence: null,
      };
      dossier.promises = [promise, ...dossier.promises];
      this.emit(viewId, { kind: "promise", promise });
    }
    return Promise.resolve();
  }

  addSignal({ personId, kind, occurredAt, weight }: AddSignalCommand): Promise<void> {
    if (!this.dossiers.has(personId)) return Promise.resolve();
    const signal: RelationshipSignal = { personId, kind, occurredAt, weight: weight ?? null };
    this.signals.set(personId, [...this.signals.get(personId) ?? [], signal]);
    this.emit(personId, { kind: "signal", signal });
    return Promise.resolve();
  }

  subscribePerson(entityId: string, subscriber: PersonSubscriber): UnsubscribePerson {
    const set = this.subscribers.get(entityId) ?? new Set<PersonSubscriber>();
    this.subscribers.set(entityId, set);
    set.add(subscriber);
    return () => { set.delete(subscriber); };
  }

  unsubscribePerson(entityId: string, subscriber: PersonSubscriber): void {
    this.subscribers.get(entityId)?.delete(subscriber);
  }

  private emit(entityId: string, change: PersonChange): void {
    for (const subscriber of this.subscribers.get(entityId) ?? []) subscriber(change);
  }

  threadAnnotations(threadId: string): Promise<ThreadAnnotations> {
    const highlights: ThreadAnnotations["highlights"] = [];
    const reactions: ThreadAnnotations["reactions"] = [];
    for (const { request } of this.receipts.values()) {
      if (request.kind === "highlight" && request.target.threadId === threadId) {
        highlights.push({
          gestureId: this.receipts.get(request.commandId)?.receipt.gestureId ?? "",
          messageId: request.target.messageId,
          sourceRevision: request.target.sourceRevision,
          action: request.action,
          startByte: request.target.startByte,
          endByte: request.target.endByte,
          quote: request.target.quote,
        });
      }
      if (request.kind === "reaction" && request.target.threadId === threadId) {
        reactions.push({ messageId: request.target.messageId, emoji: request.emoji, operation: request.operation });
      }
    }
    return Promise.resolve({ threadId, highlights, reactions, statuses: this.statuses.get(threadId) ?? [] });
  }
}

function sameRequest(a: GestureRequest, b: GestureRequest): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

// Emoji-to-action families from RELATIONSHIP-OS.md Emoji-to-Action.
type ReactionFamily = "remember" | "execute" | "positive" | "reject";

function reactionFamily(emoji: ReactionEmoji): ReactionFamily {
  if (emoji === "📌" || emoji === "🧠" || emoji === "⭐") return "remember";
  if (emoji === "⚡" || emoji === "🚀") return "execute";
  if (emoji === "👎" || emoji === "🗑️") return "reject";
  return "positive";
}

// ---------------------------------------------------------------------------
// Synthetic corpus. Fake people, orgs, and quotes —
// never real accounts, health data, or transcripts.
// ---------------------------------------------------------------------------

const meeting = (eventId: string, occurredAt: string, quote: string): Evidence => ({
  citation: { eventId, span: { kind: "text", startByte: 0, endByte: textEncoder.encode(quote).length } },
  polarity: "supports",
  channel: "meeting",
  occurredAt,
  quote,
});

export function createSyntheticBrain(): MockBrainData {
  const hanaDossier: PersonDossier = {
    revision: 12,
    person: { id: "person-hana", displayName: "Hana Kim", affiliation: "Example Studio", lastContactAt: "2026-11-28T09:41:00Z", openPromises: 3 },
    aliases: [
      { id: "alias-hana-short", kind: "name", value: "Hana K." },
      { id: "alias-hana-handle", kind: "handle", value: "@hana-example" },
    ],
    facts: [
      {
        id: "claim-hana-role", slotKey: "person-hana+role", predicate: "role", value: "Design lead", objectEntityId: null,
        validFrom: "2026-03-02T00:00:00Z", validTo: null, learnedFrom: "2026-03-04T02:10:00Z", learnedTo: null,
        confidence: 0.9,
        supersedesValue: null,
        source: "verified",
        evidence: [meeting("event-hana-role", "2026-03-04T02:10:00Z", "Synthetic onboarding quote: joins as the design lead.")],
      },
      {
        id: "claim-hana-contact", slotKey: "person-hana+contact_preference", predicate: "contact_preference",
        value: "Telegram in the evening", objectEntityId: null,
        validFrom: "2026-04-10T00:00:00Z", validTo: null, learnedFrom: "2026-04-10T13:20:00Z", learnedTo: null,
        confidence: 0.7,
        supersedesValue: null,
        source: "user",
        evidence: [{
          citation: { eventId: "event-hana-contact", span: { kind: "text", startByte: 0, endByte: 42 } },
          polarity: "supports", channel: "telegram", occurredAt: "2026-04-10T13:20:00Z",
          quote: "Synthetic preference quote: evening messages work best.",
        }],
      },
    ],
    tasks: [
      { id: "task-hana-estimate", title: "Send the pilot estimate", dueAt: "2026-12-02T09:00:00Z",
        evidence: meeting("event-hana-estimate", "2026-11-28T09:41:00Z", "Synthetic ask: the estimate should arrive by Friday.") },
      { id: "task-hana-review", title: "Review the onboarding draft", dueAt: null,
        evidence: meeting("event-hana-review", "2026-11-28T09:55:00Z", "Synthetic ask: look over the onboarding draft.") },
    ],
    conversations: [
      { eventId: "event-hana-meeting-1128", channel: "meeting", occurredAt: "2026-11-28T09:30:00Z",
        title: "Pilot planning", quote: "Synthetic closing line: send the estimate by Friday." },
      { eventId: "event-hana-telegram-1125", channel: "telegram", occurredAt: "2026-11-25T18:02:00Z",
        title: "Estimate follow-up", quote: null },
    ],
    promises: [
      { id: "promise-hana-estimate", direction: "owedByMe", action: "Send the pilot estimate", counterpartyId: "person-hana",
        state: "open", dueAt: "2026-12-02T09:00:00Z", dueLocalDate: null, dueTimezone: null,
        evidence: meeting("event-hana-estimate", "2026-11-28T09:41:00Z", "Synthetic ask: the estimate should arrive by Friday.") },
      { id: "promise-hana-template", direction: "owedToMe", action: "Share the illustration template", counterpartyId: "person-hana",
        state: "open", dueAt: "2026-12-05T09:00:00Z", dueLocalDate: null, dueTimezone: null,
        evidence: meeting("event-hana-template", "2026-11-28T09:48:00Z", "Synthetic offer: the template goes out next week.") },
      { id: "promise-hana-brief", direction: "owedToMe", action: "Feedback on the pilot brief", counterpartyId: "person-hana",
        state: "open", dueAt: null, dueLocalDate: "2026-11-14", dueTimezone: "Asia/Seoul",
        evidence: meeting("event-hana-brief", "2026-11-10T03:00:00Z", "Synthetic promise: notes on the brief by the 14th.") },
      { id: "promise-hana-intro", direction: "owedToMe", action: "Intro to the print vendor", counterpartyId: "person-hana",
        state: "done", dueAt: null, dueLocalDate: null, dueTimezone: null,
        evidence: meeting("event-hana-intro", "2026-11-18T02:00:00Z", "Synthetic confirmation: the intro was made.") },
    ],
    changes: [
      {
        id: "claim-hana-affiliation", slotKey: "person-hana+works_at", predicate: "affiliation",
        value: "Example Studio", objectEntityId: null,
        validFrom: "2026-09-01T00:00:00Z", validTo: null, learnedFrom: "2026-11-10T01:00:00Z", learnedTo: null,
        confidence: 0.6,
        supersedesValue: null,
        source: "user",
        evidence: [
          meeting("event-hana-affiliation-support", "2026-11-10T01:00:00Z", "Synthetic update: moved to Example Studio in September."),
          {
            citation: { eventId: "event-hana-affiliation-contradict", span: { kind: "text", startByte: 0, endByte: 40 } },
            polarity: "contradicts", channel: "email", occurredAt: "2026-11-15T04:00:00Z",
            quote: "Synthetic contradiction: still describing herself as independent.",
          },
        ],
      },
      {
        id: "claim-hana-role-promotion", slotKey: "person-hana+role", predicate: "role", value: "Head of design", objectEntityId: null,
        validFrom: "2026-11-01T00:00:00Z", validTo: null, learnedFrom: "2026-11-28T09:41:00Z", learnedTo: null,
        confidence: 0.8,
        supersedesValue: null,
        source: "ai",
        evidence: [meeting("event-hana-promotion", "2026-11-28T09:41:00Z", "Synthetic update: now heads the design team.")],
      },
    ],
    links: [
      { id: "person-minho", kind: "person", displayName: "Minho Choi" },
      { id: "project-pilot", kind: "project", displayName: "Pilot launch" },
      { id: "topic-billing", kind: "topic", displayName: "Billing" },
    ],
    mergedInto: null,
  };

  const minhoDossier: PersonDossier = {
    revision: 4,
    person: { id: "person-minho", displayName: "Minho Choi", affiliation: "Example Studio", lastContactAt: "2026-11-20T11:00:00Z", openPromises: 1 },
    aliases: [{ id: "alias-minho-handle", kind: "handle", value: "@minho-example" }],
    facts: [{
      id: "claim-minho-role", slotKey: "person-minho+role", predicate: "role", value: "Engineering manager", objectEntityId: null,
      validFrom: "2026-01-05T00:00:00Z", validTo: null, learnedFrom: "2026-01-06T02:00:00Z", learnedTo: null,
      confidence: 0.9,
      supersedesValue: null,
      source: "verified",
      evidence: [meeting("event-minho-role", "2026-01-06T02:00:00Z", "Synthetic intro: leads engineering at Example Studio.")],
    }],
    tasks: [],
    conversations: [{
      eventId: "event-minho-meeting-1120", channel: "meeting", occurredAt: "2026-11-20T11:00:00Z",
      title: "Weekly sync", quote: "Synthetic note: review queue is clear.",
    }],
    promises: [{
      id: "promise-minho-demo", direction: "owedByMe", action: "Prepare the demo environment", counterpartyId: "person-minho",
      state: "snoozed", dueAt: "2026-12-08T09:00:00Z", dueLocalDate: null, dueTimezone: null,
      evidence: meeting("event-minho-demo", "2026-11-20T11:10:00Z", "Synthetic agreement: demo env before the review."),
    }],
    changes: [],
    links: [{ id: "person-hana", kind: "person", displayName: "Hana Kim" }],
    mergedInto: null,
  };

  // A newly seen person with no derived content yet.
  const soraDossier: PersonDossier = {
    revision: 1,
    person: { id: "person-sora", displayName: "Sora Han", affiliation: null, lastContactAt: null, openPromises: 0 },
    aliases: [],
    facts: [], tasks: [], conversations: [], promises: [], changes: [], links: [],
    mergedInto: null,
  };

  return new MockBrainData({
    dossiers: [hanaDossier, minhoDossier, soraDossier],
    statuses: [
      { threadId: "thread-01", statuses: [
        { messageId: "msg-10", status: "received", seq: 1 },
        { messageId: "msg-10", status: "remembered", seq: 2 },
      ] },
    ],
  });
}
