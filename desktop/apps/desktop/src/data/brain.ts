import { locale } from "../strings/catalog";
import type { Language } from "../strings/catalog";
import "../styles/dossier.css";
import "../styles/gestures.css";

// Types and the read/write surface for the Relationship OS v3 brain, following
// docs/architecture/v3/RELATIONSHIP-OS.md (gesture + dossier API) and
// docs/architecture/v3/MEMORY-ENGINE.md (SQLite schema: entities, claims,
// claim_evidence, promises, promise_history, relationship_signals).
// The UI only reads projections and dispatches gestures; no writes are invented
// here. All data below is synthetic in the mock — never real accounts or
// transcripts.

export type EntityKind = "person" | "org" | "project" | "topic";

export type ClaimPredicate =
  | "role"
  | "affiliation"
  | "contact_preference"
  | "contract_term"
  | "works_at"
  | "works_on"
  | "knows"
  | "introduced_by"
  | "related_to"
  | "decision"
  | "note"
  | "preference";

export type EventChannel =
  | "recording"
  | "telegram"
  | "slack"
  | "imessage"
  | "email"
  | "browser"
  | "calendar"
  | "meeting"
  | "user"
  | "t3"
  | "legacy";

export type EvidencePolarity = "supports" | "contradicts";

// MEMORY-ENGINE.md SourceSpan: text spans are UTF-8 byte offsets (start
// inclusive, end exclusive) into the canonical message text of one fixed
// source revision.
export type SourceSpan =
  | { kind: "text"; startByte: number; endByte: number }
  | { kind: "audio"; startMs: number; endMs: number }
  | { kind: "record" };

export type Citation = { eventId: string; span: SourceSpan };

// One openable source row: date + channel + verbatim quote.
export type Evidence = {
  citation: Citation;
  polarity: EvidencePolarity;
  channel: EventChannel;
  occurredAt: string;
  quote: string;
};

// A claim card carrying both time axes: valid* is real-world effectivity
// (claims.valid_from / valid_to), learned* is when Arca knew it
// (claims.recorded_from / recorded_to via commits).
export type Fact = {
  id: string;
  slotKey: string;
  predicate: ClaimPredicate;
  value: string;
  objectEntityId: string | null;
  validFrom: string;
  validTo: string | null;
  learnedFrom: string;
  learnedTo: string | null;
  confidence: number;
  evidence: Evidence[];
  // Value of the claim this version replaced (claims.superseded_by, read
  // backwards); drives the edited badge with the previous value.
  supersedesValue: string | null;
  // Who recorded this version: the viewer, Arca deriving it from a
  // conversation, or a verified external source. AI-derived facts show the
  // AI badge next to their citation.
  source: FactSource;
};

export type FactSource = "user" | "ai" | "verified";

export type PersonSummary = {
  id: string;
  displayName: string;
  affiliation: string | null;
  lastContactAt: string | null;
  openPromises: number;
};

export type DossierTask = {
  id: string;
  title: string;
  dueAt: string | null;
  evidence: Evidence | null;
};

export type RecentConversation = {
  eventId: string;
  channel: EventChannel;
  occurredAt: string;
  title: string;
  quote: string | null;
  // The chat thread the event came from, when it is a chat turn.
  threadId?: string | null;
  // The local meeting it came from, when it is a recording.
  meetingId?: string | null;
};

export type PromiseState = "open" | "snoozed" | "done" | "broken";

// One ledger row of the mutual promise book, seen from the viewer.
export type MutualPromise = {
  id: string;
  direction: "owedByMe" | "owedToMe";
  action: string;
  counterpartyId: string;
  state: PromiseState;
  // Both deadline fields stay empty when the source never fixed a date.
  dueAt: string | null;
  dueLocalDate: string | null;
  dueTimezone: string | null;
  evidence: Evidence | null;
};

export type DossierLink = { id: string; kind: EntityKind; displayName: string };

// entity_aliases projection: other names and handles that resolve to this
// person inside the collection.
export type AliasKind = "name" | "email" | "phone" | "handle" | "speaker";
export type EntityAlias = { id: string; kind: AliasKind; value: string };

// GET /v3/relationship/people/:id -> revision, facts, recent, promises,
// changes, links (with citations). mergedInto carries an open
// entity_redirects row after a merge; the target dossier stays readable.
export type PersonDossier = {
  revision: number;
  person: PersonSummary;
  aliases: EntityAlias[];
  facts: Fact[];
  tasks: DossierTask[];
  conversations: RecentConversation[];
  promises: MutualPromise[];
  changes: Fact[];
  links: DossierLink[];
  mergedInto: string | null;
};

// ---------------------------------------------------------------------------
// Gestures: POST /v3/gestures (highlight or reaction).
// ---------------------------------------------------------------------------

export type HighlightAction = "remember" | "taste" | "execute";

// The standard reaction row. Per RELATIONSHIP-OS.md Emoji-to-Action:
// 📌/🧠/⭐ remember, ⚡/🚀 execute, ❤️/👍/🔥 positive quality, 👎/🗑️ reject.
export type ReactionEmoji = "📌" | "🧠" | "⭐" | "⚡" | "🚀" | "❤️" | "👍" | "🔥" | "👎" | "🗑️";
export type ReactionOperation = "add" | "remove";

export type MessageRef = { threadId: string; messageId: string; sourceRevision: string };

export type GestureTarget = MessageRef & {
  startByte: number;
  endByte: number;
  quote: string;
  // Who wrote the message: only the user's own words become Writings.
  author?: "user" | "assistant";
};

export type GestureRequest =
  | { kind: "highlight"; commandId: string; collectionId: string; action: HighlightAction; target: GestureTarget }
  | { kind: "reaction"; commandId: string; collectionId: string; emoji: ReactionEmoji; operation: ReactionOperation; target: MessageRef };

export type HighlightGestureRequest = Extract<GestureRequest, { kind: "highlight" }>;
export type ReactionGestureRequest = Extract<GestureRequest, { kind: "reaction" }>;

export type GestureStatus = "accepted" | "deduplicated" | "rejected";

export type GestureReceipt = {
  gestureId: string;
  acceptedSeq: number;
  status: GestureStatus;
  memoryRef?: string;
  runId?: string;
};

// A selection inside one message, ready for contract conversion.
export type HighlightSelection = {
  threadId: string;
  messageId: string;
  sourceRevision: string;
  author?: "user" | "assistant";
  text: string;
  start: number;
  end: number;
  quote: string;
};

// One committed brain row for an entity, pushed to live subscribers.
export type PersonChange =
  | { kind: "fact"; fact: Fact }
  | { kind: "promise"; promise: MutualPromise }
  | { kind: "signal"; signal: RelationshipSignal };

export type PersonSubscriber = (change: PersonChange) => void;
export type UnsubscribePerson = () => void;

// relationship_signals row: observed contact, reply, or a counted help.
export type RelationshipSignal = {
  personId: string;
  kind: "direct_contact" | "reply" | "give" | "take";
  occurredAt: string;
  weight: number | null;
};

// GET /v3/threads/:id/annotations -> per-revision highlights, user reactions,
// and the latest ARCA status marks.
export type ThreadAnnotations = {
  threadId: string;
  highlights: Array<{ gestureId: string; messageId: string; sourceRevision: string; action: HighlightAction; startByte: number; endByte: number; quote: string }>;
  reactions: Array<{ messageId: string; emoji: ReactionEmoji; operation: ReactionOperation }>;
  statuses: Array<{ messageId: string; status: ArcaStatus; seq: number }>;
};

// ARCA status emoji on messages; only the largest seq change applies.
export type ArcaStatus = "received" | "remembered" | "started" | "done" | "awaitingApproval";

export const ARCA_STATUS_EMOJI: Record<ArcaStatus, string> = {
  received: "👀",
  remembered: "🧠",
  started: "⚡",
  done: "✅",
  awaitingApproval: "✋",
};

export const REACTION_EMOJI: readonly ReactionEmoji[] = ["📌", "🧠", "⭐", "⚡", "🚀", "❤️", "👍", "🔥", "👎", "🗑️"];

export const HIGHLIGHT_ACTIONS: readonly { action: HighlightAction; emoji: string }[] = [
  { action: "remember", emoji: "📌" },
  { action: "taste", emoji: "✨" },
  { action: "execute", emoji: "⚡" },
];

// ---------------------------------------------------------------------------
// Labels. The shared strings catalog is off limits for this feature, so the
// bilingual copy lives here (Swift L("ko", "en") convention). Kept out of the
// .tsx files because user-visible text must not be inline there either.
// ---------------------------------------------------------------------------

type Bilingual = { readonly ko: string; readonly en: string };

export const BRAIN_LABELS = {
  peopleTitle: { ko: "사람", en: "People" },
  searchPeople: { ko: "사람 검색", en: "Search people" },
  noPeople: { ko: "아직 아는 사람이 없어요.", en: "No people yet." },
  noPeopleMatch: { ko: "맞는 사람이 없어요.", en: "No matching person." },
  loading: { ko: "불러오는 중", en: "Loading" },
  loadError: { ko: "관계 문서를 불러오지 못했어요.", en: "Could not load the dossier." },
  retry: { ko: "다시 시도", en: "Try again" },
  back: { ko: "뒤로", en: "Back" },
  unknownPerson: { ko: "알 수 없는 사람", en: "Unknown person" },
  sectionTasks: { ko: "지금 맡은 일", en: "Current tasks" },
  sectionConversations: { ko: "최근 대화", en: "Recent conversations" },
  sectionEpisodes: { ko: "함께한 일", en: "Episodes" },
  sectionPromises: { ko: "서로 지킬 약속", en: "Mutual promises" },
  sectionChanges: { ko: "바뀐 정보", en: "Changed info" },
  sectionLinks: { ko: "관련 사람·프로젝트", en: "Related people & projects" },
  owedByMe: { ko: "내가 할 일", en: "I owe" },
  owedToMe: { ko: "받을 일", en: "Owed to me" },
  promiseOpen: { ko: "열림", en: "Open" },
  promiseSnoozed: { ko: "미뤄짐", en: "Snoozed" },
  promiseDone: { ko: "완료", en: "Done" },
  promiseBroken: { ko: "미이행", en: "Broken" },
  due: { ko: "기한", en: "Due" },
  dueUnknown: { ko: "기한 미확인", en: "Due date unknown" },
  overdue: { ko: "연체", en: "Overdue" },
  needsConfirmation: { ko: "확인 필요", en: "Needs confirmation" },
  valid: { ko: "효력", en: "Valid" },
  learned: { ko: "확인", en: "Learned" },
  present: { ko: "현재", en: "present" },
  showSource: { ko: "출처 보기", en: "Show source" },
  sourceDetail: { ko: "출처", en: "Source" },
  evidenceSupports: { ko: "뒷받침", en: "Supports" },
  evidenceContradicts: { ko: "충돌", en: "Contradicts" },
  emptyTitle: { ko: "아직 사람 문서가 없어요", en: "No dossier yet" },
  emptyHint: { ko: "회의와 대화를 모으면 ARCA가 사람 문서를 한 장으로 만듭니다.", en: "Arca assembles a one-page dossier from meetings and chats." },
  addFromMeeting: { ko: "회의에서 만들기", en: "Add from a meeting" },
  highlightBar: { ko: "선택한 문장으로 할 일", en: "Selection actions" },
  highlightRemember: { ko: "기억", en: "Remember" },
  highlightTaste: { ko: "취향", en: "Taste" },
  highlightExecute: { ko: "실행", en: "Execute" },
  reactionBar: { ko: "이 답변에 반응하기", en: "React to this answer" },
  openPromises: { ko: "열린 약속", en: "open promises" },
  drawerLabel: { ko: "사람 문서", en: "Person dossier" },
  drawerClose: { ko: "닫기", en: "Close" },
  edit: { ko: "편집", en: "Edit" },
  editName: { ko: "이름 편집", en: "Edit name" },
  save: { ko: "저장", en: "Save" },
  cancel: { ko: "취소", en: "Cancel" },
  edited: { ko: "수정됨", en: "Edited" },
  previously: { ko: "이전 값", en: "Previous value" },
  effectiveFrom: { ko: "효력일", en: "Effective from" },
  aliasesSection: { ko: "별명·핸들", en: "Aliases & handles" },
  aliasAdd: { ko: "별명 추가", en: "Add alias" },
  aliasValue: { ko: "별명 값", en: "Alias value" },
  aliasDelete: { ko: "별명 삭제", en: "Delete alias" },
  mergeWith: { ko: "다른 사람과 병합", en: "Merge with…" },
  mergeAction: { ko: "병합", en: "Merge" },
  mergedInto: { ko: "다른 사람으로 병합됨", en: "Merged into another person" },
  aiBadge: { ko: "AI", en: "AI" },
  aiDerived: { ko: "Arca가 이 대화에서 정리했어요", en: "Arca derived this from the conversation" },
  updatedTo: { ko: "변경:", en: "updated to" },
  factSource: { ko: "출처:", en: "source:" },
  sourceThisConversation: { ko: "이 대화", en: "this conversation" },
  undo: { ko: "되돌리기", en: "Undo" },
  undone: { ko: "되돌림", en: "Undone" },
  lastContact: { ko: "최근", en: "Last contact" },
  conversationOpen: { ko: "원문 열기", en: "Open source" },
} as const satisfies Record<string, Bilingual>;

export type BrainLabelKey = keyof typeof BRAIN_LABELS;

export function brainLabel(key: BrainLabelKey, lang: Language): string {
  return BRAIN_LABELS[key][lang];
}

export const CHANNEL_LABELS: Record<EventChannel, Bilingual> = {
  recording: { ko: "녹음", en: "Recording" },
  telegram: { ko: "Telegram", en: "Telegram" },
  slack: { ko: "Slack", en: "Slack" },
  imessage: { ko: "iMessage", en: "iMessage" },
  email: { ko: "메일", en: "Email" },
  browser: { ko: "브라우저", en: "Browser" },
  calendar: { ko: "캘린더", en: "Calendar" },
  meeting: { ko: "회의", en: "Meeting" },
  user: { ko: "직접", en: "Direct entry" },
  t3: { ko: "채팅", en: "Chat" },
  legacy: { ko: "기존 기록", en: "Legacy" },
};

export const PREDICATE_LABELS: Record<ClaimPredicate, Bilingual> = {
  role: { ko: "역할", en: "Role" },
  affiliation: { ko: "소속", en: "Affiliation" },
  contact_preference: { ko: "연락 선호", en: "Contact preference" },
  contract_term: { ko: "계약 조건", en: "Contract term" },
  works_at: { ko: "소속", en: "Works at" },
  works_on: { ko: "함께 하는 일", en: "Works on" },
  knows: { ko: "아는 사이", en: "Knows" },
  introduced_by: { ko: "소개", en: "Introduced by" },
  related_to: { ko: "관련", en: "Related to" },
  decision: { ko: "결정", en: "Decision" },
  note: { ko: "기억", en: "Remembered" },
  preference: { ko: "취향", en: "Taste" },
};

export const ENTITY_KIND_LABELS: Record<EntityKind, Bilingual> = {
  person: { ko: "사람", en: "Person" },
  org: { ko: "조직", en: "Org" },
  project: { ko: "프로젝트", en: "Project" },
  topic: { ko: "주제", en: "Topic" },
};

export const ALIAS_KIND_LABELS: Record<AliasKind, Bilingual> = {
  name: { ko: "이름", en: "Name" },
  email: { ko: "이메일", en: "Email" },
  phone: { ko: "전화", en: "Phone" },
  handle: { ko: "핸들", en: "Handle" },
  speaker: { ko: "화자", en: "Speaker" },
};

export const STATUS_LABELS: Record<ArcaStatus, Bilingual> = {
  received: { ko: "접수", en: "Received" },
  remembered: { ko: "기억 완료", en: "Remembered" },
  started: { ko: "실행 착수", en: "Started" },
  done: { ko: "완료", en: "Done" },
  awaitingApproval: { ko: "승인 대기", en: "Awaiting approval" },
};

export const PROMISE_STATE_LABELS: Record<PromiseState, Bilingual> = {
  open: BRAIN_LABELS.promiseOpen,
  snoozed: BRAIN_LABELS.promiseSnoozed,
  done: BRAIN_LABELS.promiseDone,
  broken: BRAIN_LABELS.promiseBroken,
};

export const REACTION_LABELS: Record<ReactionEmoji, Bilingual> = {
  "📌": { ko: "기억으로 지정", en: "Mark as memory" },
  "🧠": { ko: "기억으로 지정", en: "Mark as memory" },
  "⭐": { ko: "기억으로 지정", en: "Mark as memory" },
  "⚡": { ko: "실행 브리프 만들기", en: "Make an execution brief" },
  "🚀": { ko: "실행 브리프 만들기", en: "Make an execution brief" },
  "❤️": { ko: "품질 좋음", en: "Good quality" },
  "👍": { ko: "품질 좋음", en: "Good quality" },
  "🔥": { ko: "품질 좋음", en: "Good quality" },
  "👎": { ko: "품질 반려", en: "Reject quality" },
  "🗑️": { ko: "품질 반려", en: "Reject quality" },
};

// ---------------------------------------------------------------------------
// Formatting helpers. Display dates use UTC so the same snapshot renders
// identically on every device; device-local rendering happens at integration.
// ---------------------------------------------------------------------------

// Local-date input default for new claim versions (UTC calendar date).
export function todayIso(now: Date = new Date()): string {
  return now.toISOString().slice(0, 10);
}

export function formatDay(iso: string, lang: Language): string {
  return new Intl.DateTimeFormat(locale[lang], { dateStyle: "medium", timeZone: "UTC" }).format(new Date(iso));
}

export function formatDayOnly(date: string, lang: Language): string {
  return new Intl.DateTimeFormat(locale[lang], { dateStyle: "medium", timeZone: "UTC" }).format(new Date(`${date}T00:00:00Z`));
}

export function factValidityLabel(fact: Fact, lang: Language): string {
  const from = formatDay(fact.validFrom, lang);
  const to = fact.validTo ? formatDay(fact.validTo, lang) : BRAIN_LABELS.present[lang];
  return lang === "ko" ? `${from} ~ ${to}` : `${from} – ${to}`;
}

export function evidenceCiteLabel(evidence: Evidence, lang: Language): string {
  return `${CHANNEL_LABELS[evidence.channel][lang]} · ${formatDay(evidence.occurredAt, lang)}`;
}

export function openPromisesLabel(count: number, lang: Language): string {
  const label = BRAIN_LABELS.openPromises[lang];
  return lang === "ko" ? `${label} ${count}` : `${count} ${label}`;
}

export function promiseDueLabel(promise: MutualPromise, lang: Language): string {
  if (promise.dueAt) return formatDay(promise.dueAt, lang);
  if (promise.dueLocalDate) return formatDayOnly(promise.dueLocalDate, lang);
  return BRAIN_LABELS.dueUnknown[lang];
}

// Date-only deadlines become overdue once that local calendar date has passed.
export function promiseIsOverdue(promise: MutualPromise, now: Date = new Date()): boolean {
  if (promise.state !== "open") return false;
  if (promise.dueAt) return new Date(promise.dueAt).getTime() < now.getTime();
  if (promise.dueLocalDate && promise.dueTimezone) {
    const today = new Intl.DateTimeFormat("en-CA", {
      timeZone: promise.dueTimezone, year: "numeric", month: "2-digit", day: "2-digit",
    }).format(now);
    return today > promise.dueLocalDate;
  }
  return false;
}

// A fact card needs confirmation while evidence both supports and contradicts
// it (RELATIONSHIP-OS.md: conflicting claims keep both sources open).
export function factNeedsConfirmation(fact: Fact): boolean {
  return fact.evidence.some((row) => row.polarity === "contradicts");
}

export function primaryEvidence(rows: Evidence[]): Evidence | null {
  const supporting = rows.filter((row) => row.polarity === "supports");
  return supporting.length > 0 ? supporting[supporting.length - 1] ?? null : rows[0] ?? null;
}

// ---------------------------------------------------------------------------
// Gesture contract builders. UTF-16 DOM offsets become UTF-8 byte offsets
// against the canonical message text (start inclusive, end exclusive).
// ---------------------------------------------------------------------------

const textEncoder = new TextEncoder();

export function utf8ByteOffset(text: string, codeUnitIndex: number): number {
  return textEncoder.encode(text.slice(0, codeUnitIndex)).length;
}

export function highlightByteRange(text: string, start: number, end: number): { startByte: number; endByte: number } {
  return { startByte: utf8ByteOffset(text, start), endByte: utf8ByteOffset(text, end) };
}

export function buildHighlightRequest(selection: HighlightSelection, options: { collectionId: string; commandId: string }): HighlightGestureRequest {
  const { startByte, endByte } = highlightByteRange(selection.text, selection.start, selection.end);
  return {
    kind: "highlight",
    commandId: options.commandId,
    collectionId: options.collectionId,
    action: "remember",
    target: {
      threadId: selection.threadId,
      messageId: selection.messageId,
      sourceRevision: selection.sourceRevision,
      startByte,
      endByte,
      quote: selection.quote,
      ...(selection.author ? { author: selection.author } : {}),
    },
  };
}

export function buildHighlightRequestFor(action: HighlightAction, selection: HighlightSelection, options: { collectionId: string; commandId: string }): HighlightGestureRequest {
  const request = buildHighlightRequest(selection, options);
  return request.action === action ? request : { ...request, action };
}

export function buildReactionRequest(message: MessageRef, emoji: ReactionEmoji, operation: ReactionOperation, options: { collectionId: string; commandId: string }): ReactionGestureRequest {
  return {
    kind: "reaction",
    commandId: options.commandId,
    collectionId: options.collectionId,
    emoji,
    operation,
    target: { threadId: message.threadId, messageId: message.messageId, sourceRevision: message.sourceRevision },
  };
}

// ---------------------------------------------------------------------------
// Read/write surface the screens depend on. The desktop build has no brain
// store yet, so production wiring passes nothing; screens render an explicit
// empty state instead of fabricated data.
// ---------------------------------------------------------------------------

// Editing commands mirror the brain-store-worker functions (update_entity_name,
// add_alias, bi-temporal add_claim / close_claim, merge_entities). A rename
// keeps the old name as an alias so past references still resolve; a claim
// edit opens a new version and closes the old one on the knowledge axis,
// splitting the validity axis only when the effectivity moves forward.
export type UpdatePersonCommand = { id: string; displayName: string };
export type AddClaimCommand = { subjectId: string; predicate: ClaimPredicate; value: string; validFrom: string; source: FactSource };
export type CloseClaimCommand = { claimId: string; validTo: string };
export type AddAliasCommand = { entityId: string; kind: AliasKind; value: string };
export type RemoveAliasCommand = { aliasId: string };
export type MergePeopleCommand = { fromId: string; toId: string };
// add_promise: the ledger derives each side's direction from the parties.
export type AddPromiseCommand = { promisorId: string; beneficiaryId: string; action: string };
// add_signal: one observed help/contact for the reciprocity ledger.
export type AddSignalCommand = { personId: string; kind: RelationshipSignal["kind"]; occurredAt: string; weight?: number };

export interface BrainData {
  // A read-only brain (the desktop daemon) hides the dossier's edit controls.
  readOnly?: boolean;
  listPeople(query?: string): Promise<PersonSummary[]>;
  getPersonDossier(personId: string, options?: { validAsOf?: string; knownSeq?: number }): Promise<PersonDossier | null>;
  dispatchGesture(request: GestureRequest): Promise<GestureReceipt>;
  threadAnnotations(threadId: string): Promise<ThreadAnnotations>;
  updatePerson(command: UpdatePersonCommand): Promise<void>;
  addClaim(command: AddClaimCommand): Promise<void>;
  closeClaim(command: CloseClaimCommand): Promise<void>;
  addAlias(command: AddAliasCommand): Promise<void>;
  removeAlias(command: RemoveAliasCommand): Promise<void>;
  mergePeople(command: MergePeopleCommand): Promise<void>;
  addPromise(command: AddPromiseCommand): Promise<void>;
  addSignal(command: AddSignalCommand): Promise<void>;
  // Live subscription: fires on every committed claim/promise/signal for the
  // entity so an open dossier (or chat card host) updates without a reload.
  subscribePerson(entityId: string, subscriber: PersonSubscriber): UnsubscribePerson;
  unsubscribePerson(entityId: string, subscriber: PersonSubscriber): void;
}

// In-memory BrainData over synthetic fixtures. Receipt semantics follow the
// harness ledger: UNIQUE(user, origin, command_id) — the same command id with
// the same body is deduplicated, with a different body is rejected.
export class MockBrainData implements BrainData {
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
export type ReactionFamily = "remember" | "execute" | "positive" | "reject";

export function reactionFamily(emoji: ReactionEmoji): ReactionFamily {
  if (emoji === "📌" || emoji === "🧠" || emoji === "⭐") return "remember";
  if (emoji === "⚡" || emoji === "🚀") return "execute";
  if (emoji === "👎" || emoji === "🗑️") return "reject";
  return "positive";
}

// ---------------------------------------------------------------------------
// Synthetic corpus. Fake people, orgs, and quotes for tests and previews —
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
