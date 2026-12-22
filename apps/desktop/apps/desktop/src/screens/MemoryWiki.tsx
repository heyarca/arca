import { pollWhileVisible } from "../data/visiblePolling";
import { createContext, lazy, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { SearchField } from "../components/SearchField";
import { PREDICATE_LABELS } from "../data/brain";
import type { DesktopData } from "../data/contract";
import type { LocalMeetings, MeetingPhase, MeetingRow } from "../data/localMeetings";
import { MeetingHandoffContext } from "../data/meetingHandoff";
import {
  buildSection, decisionHistory, entityName, hasMemory, isOverdue, isOwnersPromise, liveBrain, searchIndex, sortedDecisions, timezoneOffset,
} from "../data/memory";
import type { MemoryClaim, MemoryData, MemoryDay, MemoryDecision, MemoryIndex, MemoryPage, MemoryPromise, MemorySource, SectionRow } from "../data/memory";
import { prepareNoteMarkdown } from "../data/notes";
import type { NoteRow, NotesData, NotesSnapshot } from "../data/notes";
import { useMemoryIndex } from "../data/useMemoryIndex";
import { useNotes } from "../data/useNotes";
import { newNoteId } from "../data/myNotes";
import type { MyNoteRow } from "../data/myNotes";
import { useMyNotes } from "../data/useMyNotes";
import { MyNotePage, MyNotesList, NoteCapturePage } from "../components/notes/MyNotes";
import type { CaptureApi } from "../components/notes/QuickCapture";
import { ImportedGroup } from "../components/MemoryImport";
import type { ImportedDocument } from "../data/memoryImport";
import { locale } from "../strings/catalog";
import type { Language, StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Dossier } from "./Dossier";
import "../styles/memory-wiki.css";

const MarkdownPanel = lazy(() => import("../components/MarkdownPanel").then((m) => ({ default: m.MarkdownPanel })));
const EMPTY_INDEX: MemoryIndex = { ownerId: "", entries: [], promises: [], decisions: [] };
const NOTE_PAGE = 300;

// The Wiki side of the Notetaker: one searchable wiki over the local Brain, in Library's
// two columns. The segments are People, Projects, Writings (only the user's own words),
// Biography (one row per day) and the person's own notes. People and Projects open with
// "Needs you" pinned: promises surface there, and decisions live in Projects and Biography
// as declaration lines. Typing in search swaps the list for results grouped across
// everything, promises and decisions included. Orgs and topics open from links and search.
// An empty list says what will fill it.

export type MemorySegment = "people" | "projects" | "writings" | "biography" | "notes";
type Selection = { kind: "entity" | "promise" | "decision" | "writing" | "note" | "biography" | "mynote"; id: string } | null;

const SEGMENTS: { id: MemorySegment; label: StringKey }[] = [
  { id: "people", label: "memoryPeople" },
  { id: "projects", label: "memoryProjects" },
  { id: "writings", label: "memoryWritings" },
  { id: "biography", label: "memoryBiography" },
  { id: "notes", label: "memoryMine" },
];
const REFRESH_MS = 3000;
/** Opens one of the person's own notes from an episode row (Biography, a person or project page). */
const OpenMyNote = createContext<((id: string) => void) | null>(null);

function fill(template: string, values: Record<string, string>) {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => values[key] ?? whole);
}
function day(ms: number, lang: Language) {
  return new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", year: "numeric" }).format(new Date(ms));
}
function dueLabel(p: MemoryPromise, lang: Language, t: (key: StringKey) => string) {
  if (p.dueAt !== null) return fill(t("memoryDue"), { date: day(p.dueAt, lang) });
  if (p.dueLocalDate) return fill(t("memoryDue"), { date: day(Date.parse(`${p.dueLocalDate}T12:00:00`), lang) });
  return t("memoryNoDue");
}
function countLabel(count: number, t: (key: StringKey) => string) {
  return count === 1 ? t("memoryPromiseCountOne") : fill(t("memoryPromiseCount"), { count: String(count) });
}

export function MemoryWiki({ data, initialSegment = "people", initialPromiseId, initialPersonId, initialNoteId, onOpenChat, onOpenLibrary, chrome, newNote = 0, onNewNoteTaken }: {
  data: DesktopData; initialSegment?: MemorySegment; initialPromiseId?: string; initialPersonId?: string; onOpenChat?: (threadId: string) => void;
  /** Opens the Notes segment on one own note (a chat reply saved with Save). */
  initialNoteId?: string;
  /** A ⌘I request (a count; 0 is none): open a new blank note. */
  newNote?: number; onNewNoteTaken?: () => void;
  /** Opens Library on one recording, or on the recording search for `null`. */
  onOpenLibrary?: (meetingId: string | null) => void;
  /** The list header the two sides share (title, search, Recordings | Wiki). */
  chrome?: ReactNode;
}) {
  const { t } = useLanguage();
  const memory = hasMemory(data) ? data : null;
  const { index, failed } = useMemoryIndex(memory);
  const [segment, setSegment] = useState<MemorySegment>(initialNoteId ? "notes" : initialSegment);
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState<Selection>(initialPersonId ? { kind: "entity", id: initialPersonId }
    : initialPromiseId ? { kind: "promise", id: initialPromiseId } : initialNoteId ? { kind: "mynote", id: initialNoteId } : null);
  const [notes, setNotes] = useState<MemoryClaim[]>([]);
  const [noteHits, setNoteHits] = useState<NoteRow[]>([]);
  const [imported, setImported] = useState<ImportedDocument[]>([]);
  const notesApi = data.notes;
  const importApi = data.memoryImport;
  const { snap, connect, disconnect, rescan } = useNotes(notesApi);
  const mineApi = data.myNotes;
  const mine = useMyNotes(mineApi);
  const [mineHits, setMineHits] = useState<MyNoteRow[]>([]);
  const [freshId, setFreshId] = useState<string | null>(null);
  const captureRef = useRef<CaptureApi | null>(null);
  const searching = query.trim() !== "";
  const startNote = () => { setSegment("notes"); setQuery(""); setSelection({ kind: "mynote", id: newNoteId() }); };
  const startRef = useRef(startNote);
  startRef.current = startNote;
  useEffect(() => {
    if (!newNote || !mineApi) return;
    startRef.current();
    onNewNoteTaken?.();
  }, [newNote, mineApi, onNewNoteTaken]);
  useEffect(() => {
    if (!freshId) return;
    const timer = setTimeout(() => setFreshId(null), 1800);
    return () => clearTimeout(timer);
  }, [freshId]);
  useEffect(() => {
    if (!mineApi || !searching) { setMineHits([]); return; }
    let current = true;
    const timer = setTimeout(() => {
      mineApi.search(query.trim()).then((rows) => { if (current) setMineHits(rows); }, () => { if (current) setMineHits([]); });
    }, 150);
    return () => { current = false; clearTimeout(timer); };
  }, [mineApi, query, searching]);
  useEffect(() => {
    if (!memory || !searching) { setNotes([]); return; }
    let current = true;
    const timer = setTimeout(() => {
      memory.memorySearch(query.trim()).then((r) => { if (current) setNotes(r.claims); }, () => { if (current) setNotes([]); });
    }, 150);
    return () => { current = false; clearTimeout(timer); };
  }, [memory, query, searching]);
  useEffect(() => {
    if (!notesApi || !searching) { setNoteHits([]); return; }
    let current = true;
    const timer = setTimeout(() => {
      notesApi.search(query.trim()).then((rows) => { if (current) setNoteHits(rows); }, () => { if (current) setNoteHits([]); });
    }, 150);
    return () => { current = false; clearTimeout(timer); };
  }, [notesApi, query, searching]);
  useEffect(() => {
    if (!importApi || !searching) { setImported([]); return; }
    let current = true;
    const timer = setTimeout(() => {
      importApi.search(query.trim()).then((rows) => { if (current) setImported(rows); }, () => { if (current) setImported([]); });
    }, 150);
    return () => { current = false; clearTimeout(timer); };
  }, [importApi, query, searching]);
  const open = (next: Selection) => setSelection(next);
  const unavailable = !memory || (failed && !index);
  const brainEmpty = unavailable || !index || index.entries.length === 0;
  const onNew = mineApi ? startNote : undefined;
  const banner = snap ? <NotesBanner snap={snap} brainEmpty={brainEmpty} onConnect={connect} onDisconnect={disconnect} onNew={onNew} />
    : onNew ? <div className="memory-notes-bar"><NewNoteButton onNew={onNew} /></div> : null;
  const people = (index?.entries ?? []).filter((e) => e.kind === "person").map((e) => ({ id: e.id, name: e.name }));
  const minePage = (selected: Selection) => mineApi && selected?.kind === "mynote"
    ? <MyNotePage key={selected.id} data={data} api={mineApi} id={selected.id} known={initialNoteId === selected.id || Boolean(mine.rows?.some((r) => r.id === selected.id))} people={people}
      onRow={mine.upsert} onDeleted={mine.drop} onSorting={mine.setSorting} onOpenEntity={(id) => setSelection({ kind: "entity", id })} />
    : mineApi && segment === "notes" && !searching && !selected ? <NoteCapturePage api={mineApi} rows={mine.rows ?? []} captureRef={captureRef}
      onFiled={(row) => { mine.upsert(row); setFreshId(row.id); }} onDeleted={mine.drop} />
      : null;
  const mineList = segment === "notes" && !searching ? <MyNotesList rows={mineApi ? mine.rows : []} selectedId={selection?.kind === "mynote" ? selection.id : null}
    freshId={freshId} captureRef={captureRef} onOpen={(id) => setSelection({ kind: "mynote", id })} /> : null;
  const noteRows = snap?.notes ?? [];
  const biography = useBiography(memory, snap?.notes, segment === "biography");
  const onSegment = (id: MemorySegment) => { setSegment(id); setQuery(""); setSelection(null); };
  const list = mineList ?? (unavailable && !notesApi ? <Empty text={t("memoryUnavailable")} /> : !(index ?? (unavailable ? EMPTY_INDEX : null)) ? null : searching
    ? <SearchList index={index ?? EMPTY_INDEX} query={query} notes={notes} noteHits={noteHits} imported={imported} mine={mineHits} snap={snap} selection={selection} onOpen={open} />
    : segment === "biography" ? <BiographyList {...biography} selection={selection} onOpen={open} /> : <SegmentList memory={memory} index={index ?? EMPTY_INDEX} segment={segment}
      noteRows={noteRows.filter((n) => n.section === segment)} snap={snap} selection={selection} onOpen={open} />);
  const page = minePage(selection) ?? (selection?.kind === "note" && notesApi ? <NotePage key={selection.id} data={data} api={notesApi} id={selection.id}
    title={noteRows.find((n) => n.id === selection.id)?.title} onOpen={open} />
    : selection?.kind === "biography" ? <BiographyPage day={biography.days?.find((d) => d.key === selection.id)} index={index} snap={snap}
      onOpen={open} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
    : index && memory && selection ? <Detail key={`${selection.kind}:${selection.id}`} memory={memory} index={index} selection={selection} onOpen={open} onForgot={rescan}
      onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
    : <p className="memory-pick">{t("memoryPick")}</p>);
  const openMyNote = mineApi ? (id: string) => { setSegment("notes"); setQuery(""); setSelection({ kind: "mynote", id }); } : null;
  return <OpenMyNote.Provider value={openMyNote}><div className="swiftLib memory-lib" data-detail={selection ? "open" : undefined}>
    <aside className="swiftLib-list">
      {chrome}
      <MemoryControls query={query} setQuery={setQuery} segment={segment} searching={searching} onSegment={onSegment} mine={Boolean(mineApi)} />
      <nav className="memory-list" aria-label={searching ? t("memorySearch") : t(SEGMENTS.find((s) => s.id === segment)!.label)}>{list}</nav>
    </aside>
    <article className="swiftLib-detail memory-detail" aria-live="polite">
      {banner}
      {selection && <button type="button" className="memory-back" onClick={() => setSelection(null)}><Icon name="back" />{t("memoryBack")}</button>}
      {page}
    </article>
  </div></OpenMyNote.Provider>;
}

function MemoryControls({ query, setQuery, segment, searching, onSegment, mine }: {
  query: string; setQuery: (q: string) => void; segment: MemorySegment; searching: boolean; onSegment: (id: MemorySegment) => void;
  /** This build keeps notes the person writes: the Notes tab shows. */
  mine?: boolean;
}) {
  const { t } = useLanguage();
  return <>
    <SearchField wrapperClassName="memory-search" value={query} onChange={(event) => setQuery(event.target.value)}
      placeholder={t("memorySearch")} aria-label={t("memorySearch")} />
    <div className="memory-segments" role="tablist" aria-label={t("memorySegments")} data-hidden={searching || undefined}>
      {SEGMENTS.filter((s) => mine || s.id !== "notes").map(({ id, label }) => <button key={id} type="button" role="tab" aria-selected={!searching && segment === id}
        onClick={() => onSegment(id)}>{t(label)}</button>)}
    </div>
  </>;
}

/** Where a recording stops; one without notes stays at its transcript. Every other phase is still being worked on. */
const RESTING_PHASES: Partial<Record<MeetingPhase, StringKey>> = { transcriptReady: "meetingTranscriptReady", complete: "memoryReady", failed: "meetingFailed" };

/** The latest three recordings, newest first; "See all" opens the recording search. */
export function RecentRecordings({ api, onOpen }: { api: LocalMeetings; onOpen: (meetingId: string | null) => void }) {
  const { t, lang } = useLanguage();
  const [rows, setRows] = useState<MeetingRow[] | "error" | null>(null);
  useEffect(() => {
    let current = true;
    const read = () => (api.recent ? api.recent() : api.list().then(({ meetings }) => meetings.slice(0, 3))).then((recent) => { if (current) setRows(recent); }, () => { if (current) setRows((prev) => prev ?? "error"); });
    const stop = pollWhileVisible(read, 5000);
    return () => { current = false; stop(); };
  }, [api]);
  return <section className="memory-recent" aria-label={t("memoryRecentRecordings")}>
    <div className="memory-recent-head">
      <h2>{t("memoryRecentRecordings")}</h2>
      {Array.isArray(rows) && rows.length > 0 && <button type="button" className="memory-inline-link" onClick={() => onOpen(null)}>{t("memorySeeAll")}</button>}
    </div>
    {rows === null ? null
      : rows === "error" ? <p role="alert">{t("meetingLoadError")}</p>
      : rows.length === 0 ? <p className="memory-recent-note">{t("memoryNoRecordings")}</p>
      : <ul>{rows.map((row) => <li key={row.id}>
        <button type="button" className="memory-recording" onClick={() => onOpen(row.id)}>
          <span className="memory-row-title">{row.title || t("meetingUntitled")}</span>
          <span className="memory-row-detail">{[day(row.createdAt, lang), row.durationMs ? length(row.durationMs, lang) : null].filter(Boolean).join(" · ")}</span>
          <span className="memory-recording-state" data-ready={row.phase === "complete" || undefined}>{t(RESTING_PHASES[row.phase] ?? "memoryProcessing")}</span>
        </button>
      </li>)}</ul>}
  </section>;
}

function length(ms: number, lang: Language) {
  const minutes = Math.max(1, Math.round(ms / 60000));
  return new Intl.NumberFormat(locale[lang], { style: "unit", unit: "minute", unitDisplay: "short" }).format(minutes);
}

function Empty({ text }: { text: string }) {
  return <div className="memory-empty"><ArcaPet size="empty" /><p>{text}</p></div>;
}

function Group({ title, accent, children }: { title?: string; accent?: boolean; children: ReactNode }) {
  return <section className="memory-group" data-accent={accent || undefined}>
    {title && <h2>{title}</h2>}
    <ul>{children}</ul>
  </section>;
}

function Row({ selected, onClick, title, detail, trailing, struck, overdue }: {
  selected: boolean; onClick: () => void; title: string; detail?: string | null; trailing?: ReactNode; struck?: boolean; overdue?: boolean;
}) {
  return <li><button type="button" className="memory-row" aria-current={selected || undefined} onClick={onClick} data-struck={struck || undefined}>
    <span className="memory-row-text">
      <span className="memory-row-title">{title}</span>
      {detail && <span className="memory-row-detail" data-overdue={overdue || undefined}>{detail}</span>}
    </span>
    {trailing}
  </button></li>;
}

function EntityRows({ rows, selection, onOpen }: { rows: SectionRow[]; selection: Selection; onOpen: (s: Selection) => void }) {
  const { t } = useLanguage();
  return <>{rows.map((row) => <Row key={row.id} selected={selection?.kind === "entity" && selection.id === row.id}
    onClick={() => onOpen({ kind: "entity", id: row.id })} title={row.name}
    detail={[row.org?.name, row.role].filter(Boolean).join(" · ") || null}
    trailing={row.promiseCount > 0 ? <span className="memory-count" data-overdue={row.overdue || undefined}>{countLabel(row.promiseCount, t)}</span> : undefined} />)}</>;
}

function SegmentList({ memory, index, segment, noteRows, snap, selection, onOpen }: {
  memory: MemoryData | null; index: MemoryIndex; segment: MemorySegment; noteRows: NoteRow[]; snap: NotesSnapshot | null;
  selection: Selection; onOpen: (s: Selection) => void;
}) {
  const { t } = useLanguage();
  if (segment === "people" || segment === "projects") {
    const { needsYou, rest } = buildSection(index, segment === "people" ? "person" : "project");
    if (needsYou.length + rest.length + noteRows.length === 0) return <Empty text={t(segment === "people" ? "memoryEmptyPeople" : "memoryEmptyProjects")} />;
    return <>
      {needsYou.length > 0 && <Group title={t("memoryNeedsYou")} accent><EntityRows rows={needsYou} selection={selection} onOpen={onOpen} /></Group>}
      {rest.length > 0 && <Group title={needsYou.length > 0 ? t(segment === "people" ? "memoryEveryoneElse" : "memoryOtherProjects") : undefined}>
        <EntityRows rows={rest} selection={selection} onOpen={onOpen} /></Group>}
      <NoteGroup rows={noteRows} snap={snap} selection={selection} onOpen={onOpen} />
    </>;
  }
  return <WritingsList memory={memory} noteRows={noteRows} snap={snap} selection={selection} onOpen={onOpen} />;
}

/** Notes from the connected vault; long lists open a page at a time. */
function NoteGroup({ rows, snap, selection, onOpen, title }: {
  rows: NoteRow[]; snap: NotesSnapshot | null; selection: Selection; onOpen: (s: Selection) => void; title?: string;
}) {
  const { t, lang } = useLanguage();
  const [limit, setLimit] = useState(NOTE_PAGE);
  if (rows.length === 0) return null;
  const heading = title ?? (snap?.vault ? fill(t("memoryObsidianFrom"), { name: snap.vault.name }) : t("memoryNotes"));
  return <section className="memory-group">
    <h2>{heading}</h2>
    <ul>{rows.slice(0, limit).map((row) => <Row key={row.id} selected={selection?.kind === "note" && selection.id === row.id}
      onClick={() => onOpen({ kind: "note", id: row.id })} title={row.title}
      detail={row.detail ?? (row.date ? day(Date.parse(`${row.date}T12:00:00`), lang) : day(row.mtimeMs, lang))} />)}</ul>
    {rows.length > limit && <button type="button" className="memory-inline-link memory-more" onClick={() => setLimit(limit + NOTE_PAGE)}>{t("memoryShowMore")}</button>}
  </section>;
}

/** Offers the detected Obsidian vault, or shows the connected one. Read-only, nothing leaves this Mac. */
/** "New": a blank note in the right pane, cursor in it (⌘I does the same from anywhere). */
function NewNoteButton({ onNew }: { onNew: () => void }) {
  const { t } = useLanguage();
  return <button type="button" className="memory-new-note" onClick={onNew} title={`${t("scNewNote")} ⌘I`}>
    <Icon name="edit" /><span>{t("noteNew")}</span></button>;
}

function NotesBanner({ snap, brainEmpty, onConnect, onDisconnect, onNew }: {
  snap: NotesSnapshot; brainEmpty: boolean; onConnect: (vaultId?: string) => void; onDisconnect: () => void; onNew?: () => void;
}) {
  const { t } = useLanguage();
  const { vault } = snap;
  if (vault) {
    return <div className="memory-notes-bar">
      <span role="status">{fill(t("memoryObsidianConnected"), { name: vault.name, count: String(snap.notes.length) })}</span>
      {snap.truncated && <span className="memory-row-detail">{t("memoryObsidianTruncated")}</span>}
      <button type="button" className="memory-inline-link" onClick={onDisconnect}>{t("memoryObsidianDisconnect")}</button>
      {onNew && <NewNoteButton onNew={onNew} />}
    </div>;
  }
  const first = snap.detected[0];
  const bar = onNew ? <div className="memory-notes-bar"><NewNoteButton onNew={onNew} /></div> : null;
  if (!first && !brainEmpty) return bar;
  return <>{bar}<section className="memory-notes-connect" aria-label={t("memoryObsidianTitle")}>
    <div className="memory-notes-text">
      <h2>{t("memoryObsidianTitle")}</h2>
      <p>{t("memoryObsidianHint")}</p>
    </div>
    <div className="memory-notes-actions">
      {snap.detected.slice(0, 3).map((v, i) => <button key={v.id} type="button" className={i === 0 ? "button primary" : "button"}
        onClick={() => onConnect(v.id)}>{fill(t("memoryObsidianConnect"), { name: v.name })}</button>)}
      <button type="button" className={first ? "memory-inline-link" : "button primary"} onClick={() => onConnect()}>{t("memoryObsidianPick")}</button>
    </div>
  </section></>;
}

/** One note, read like a document with a raw toggle: the app's Markdown viewer fed by the local reader. */
function NotePage({ data, api, id, title, onOpen }: { data: DesktopData; api: NotesData; id: string; title?: string; onOpen: (s: Selection) => void }) {
  const { t } = useLanguage();
  return <Suspense fallback={null}>
    <MarkdownPanel embedded data={data} path={id} threadId="" read={api.read} title={title} prepare={prepareNoteMarkdown}
      errorText={t("memoryNoteLoadError")} onClose={() => onOpen(null)} onOpenFile={(next) => onOpen({ kind: "note", id: next })} />
  </Suspense>;
}

/** Explicit Remember saves: the person's own words, plus the quotes they saved
 * from an assistant reply (a separate group; the two never overlap). */
function useWritings(memory: MemoryData | null) {
  const [groups, setGroups] = useState<{ writings: MemoryClaim[]; highlights: MemoryClaim[] } | null>(null);
  useEffect(() => {
    const read = memory?.memoryWritings?.bind(memory);
    if (!read) { setGroups({ writings: [], highlights: [] }); return; }
    let current = true;
    let lastSequence: number | undefined;
    let pending = false;
    const load = async () => {
      if (pending) return;
      pending = true;
      try {
        const sequence = await memory?.memorySequence?.();
        if (!current || (sequence !== undefined && sequence === lastSequence)) return;
        const result = await read();
        if (current) { lastSequence = sequence; setGroups({ writings: result.writings, highlights: result.highlights ?? [] }); }
      } catch { if (current) setGroups((prev) => prev ?? { writings: [], highlights: [] }); }
      finally { pending = false; }
    };
    const stop = pollWhileVisible(load, REFRESH_MS);
    return () => { current = false; stop(); };
  }, [memory]);
  return groups;
}

function WritingsList({ memory, noteRows, snap, selection, onOpen }: {
  memory: MemoryData | null; noteRows: NoteRow[]; snap: NotesSnapshot | null; selection: Selection; onOpen: (s: Selection) => void;
}) {
  const { lang, t } = useLanguage();
  const groups = useWritings(memory);
  if (!groups) return null;
  const { writings, highlights } = groups;
  if (writings.length + highlights.length + noteRows.length === 0) return <Empty text={t("memoryEmptyWritings")} />;
  const row = (c: MemoryClaim) => <Row key={c.id} selected={selection?.kind === "writing" && selection.id === c.id}
    onClick={() => onOpen({ kind: "writing", id: c.id })} title={c.value} detail={day(c.validFrom, lang)} />;
  return <>
    {writings.length > 0 && <Group>{writings.map(row)}</Group>}
    {highlights.length > 0 && <Group title={t("memorySavedHighlights")}>{highlights.map(row)}</Group>}
    <NoteGroup rows={noteRows} snap={snap} selection={selection} onOpen={onOpen} />
  </>;
}

function counterparty(index: MemoryIndex, p: MemoryPromise, t: (key: StringKey) => string) {
  const other = p.promisorId === index.ownerId ? p.beneficiaryId : p.promisorId;
  return other === index.ownerId ? t("memoryMe") : entityName(index, other) ?? "";
}

function PromiseRows({ index, rows, selection, onOpen }: { index: MemoryIndex; rows: MemoryPromise[]; selection: Selection; onOpen: (s: Selection) => void }) {
  const { t, lang } = useLanguage();
  return <>{rows.map((p) => {
    const overdue = isOverdue(p);
    return <Row key={p.id} selected={selection?.kind === "promise" && selection.id === p.id} onClick={() => onOpen({ kind: "promise", id: p.id })}
      title={p.action} overdue={overdue} detail={[counterparty(index, p, t), overdue ? t("memoryOverdue") : dueLabel(p, lang, t)].filter(Boolean).join(" · ")} />;
  })}</>;
}

function SearchList({ index, query, notes, noteHits, imported = [], mine = [], snap, selection, onOpen }: {
  index: MemoryIndex; query: string; notes: MemoryClaim[]; noteHits: NoteRow[]; imported?: ImportedDocument[]; mine?: MyNoteRow[]; snap: NotesSnapshot | null; selection: Selection; onOpen: (s: Selection) => void;
}) {
  const { t, lang } = useLanguage();
  const groups = searchIndex(index, query, notes);
  const row = (e: SectionRow | MemoryIndex["entries"][number]) => ({ ...e, promiseCount: 0, overdue: false });
  const total = groups.people.length + groups.projects.length + groups.others.length + groups.promises.length + groups.decisions.length + groups.notes.length + noteHits.length + imported.length + mine.length;
  if (total === 0) return <Empty text={t("memoryNoMatches")} />;
  return <>
    {mine.length > 0 && <Group title={t("memoryMine")}>{mine.map((n) => <Row key={n.id} selected={selection?.kind === "mynote" && selection.id === n.id}
      onClick={() => onOpen({ kind: "mynote", id: n.id })} title={n.title || t("noteUntitled")} detail={n.preview || day(n.updatedAt, lang)} />)}</Group>}
    {groups.people.length > 0 && <Group title={t("memoryPeople")}><EntityRows rows={groups.people.map(row)} selection={selection} onOpen={onOpen} /></Group>}
    {groups.projects.length > 0 && <Group title={t("memoryProjects")}><EntityRows rows={groups.projects.map(row)} selection={selection} onOpen={onOpen} /></Group>}
    {groups.promises.length > 0 && <Group title={t("memoryPromises")}><PromiseRows index={index} rows={groups.promises} selection={selection} onOpen={onOpen} /></Group>}
    {groups.decisions.length > 0 && <Group title={t("memoryDecisions")}>{groups.decisions.map((d) => <Row key={d.id}
      selected={selection?.kind === "decision" && selection.id === d.id} onClick={() => onOpen({ kind: "decision", id: d.id })}
      title={d.value} detail={day(d.validFrom, lang)} struck={d.replacedBy !== null} />)}</Group>}
    {groups.notes.length > 0 && <Group title={t("memoryRemembered")}>{groups.notes.map((c) => <Row key={c.id}
      selected={selection?.kind === "entity" && selection.id === c.subjectId} onClick={() => onOpen({ kind: "entity", id: c.subjectId })}
      title={c.value} detail={entityName(index, c.subjectId) ?? t("memoryMe")} />)}</Group>}
    <NoteGroup rows={noteHits} snap={snap} title={t("memoryNotes")} selection={selection} onOpen={onOpen} />
    <ImportedGroup rows={imported} />
    {groups.others.length > 0 && <Group title={t("memoryOthers")}><EntityRows rows={groups.others.map(row)} selection={selection} onOpen={onOpen} /></Group>}
  </>;
}

function Detail({ memory, index, selection, onOpen, onOpenChat, onOpenLibrary, onForgot }: {
  memory: MemoryData; index: MemoryIndex; selection: NonNullable<Selection>; onOpen: (s: Selection) => void;
  onOpenChat?: (threadId: string) => void; onOpenLibrary?: (meetingId: string | null) => void;
  /** A forget ran (either way): the notes list rescans so a removed mirror leaves it. */
  onForgot: () => void;
}) {
  const brain = useMemo(() => liveBrain(memory, index.ownerId), [memory, index.ownerId]);
  if (selection.kind === "writing") return <WritingPage memory={memory} id={selection.id} onOpenChat={onOpenChat} onForgot={onForgot} />;
  if (selection.kind === "promise") {
    const promise = index.promises.find((p) => p.id === selection.id);
    return promise ? <PromisePage index={index} promise={promise} onOpen={onOpen} onOpenChat={onOpenChat} /> : null;
  }
  if (selection.kind === "decision") {
    const decision = index.decisions.find((d) => d.id === selection.id);
    return decision ? <DecisionPage index={index} decision={decision} onOpen={onOpen} onOpenChat={onOpenChat} /> : null;
  }
  const entry = index.entries.find((e) => e.id === selection.id);
  if (entry?.kind === "person") {
    return <div className="memory-dossier"><Dossier brain={brain} personId={entry.id} onBack={() => onOpen(null)}
      onOpenEntity={(id) => onOpen({ kind: "entity", id })} onOpenThread={onOpenChat} onOpenMeeting={onOpenLibrary ?? undefined} /></div>;
  }
  return <EntityPage memory={memory} index={index} id={selection.id} onOpen={onOpen} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />;
}

function WritingPage({ memory, id, onOpenChat, onForgot }: { memory: MemoryData; id: string; onOpenChat?: (threadId: string) => void; onForgot: () => void }) {
  const { t, lang } = useLanguage();
  const groups = useWritings(memory);
  // Once a forget starts the page stays, so a failed mirror cleanup can be retried here.
  const [kept, setKept] = useState<{ writing: MemoryClaim; inWritings: boolean } | null>(null);
  const listed = groups?.writings.find((c) => c.id === id) ?? groups?.highlights.find((c) => c.id === id);
  const writing = listed ?? kept?.writing;
  if (!writing) return null;
  const inWritings = listed ? groups!.writings.some((c) => c.id === id) : kept!.inWritings;
  return <div className="memory-page">
    <p className="memory-eyebrow">{t(inWritings ? "memoryWritings" : "memorySavedHighlights")}</p>
    <p className="memory-writing">{writing.value}</p>
    <p className="memory-meta">{day(writing.validFrom, lang)}{" "}<SourceLink source={writing.evidence[0] ?? null} onOpenChat={onOpenChat} /></p>
    <ForgetWriting memory={memory} writing={writing} onStart={() => setKept({ writing, inWritings })} onSettled={onForgot} />
  </div>;
}

/** Forget one saved quote: confirm first, then revoke it through the adapter's write path.
 * Cancel writes nothing; a failed write says so instead of hiding the row. A failure after the
 * quote already left Memory means only the mirror cleanup failed; the same request finishes it. */
function ForgetWriting({ memory, writing, onStart, onSettled }: {
  memory: MemoryData; writing: MemoryClaim; onStart: () => void; onSettled: () => void;
}) {
  const { t } = useLanguage();
  const [stage, setStage] = useState<"idle" | "confirm" | "busy" | "forgotten" | "failed" | "cleanupFailed">("idle");
  const forget = memory.forgetWriting;
  if (!forget) return null;
  if (stage === "forgotten") return <p className="memory-forget-note" role="status">{t("memoryForgotten")}</p>;
  if (stage === "confirm" || stage === "busy") return <div className="memory-forget" role="group" aria-label={t("memoryForget")}>
    <p className="memory-forget-question">{t("memoryForgetQuestion")}</p>
    <div className="memory-forget-actions">
      <button type="button" className="memory-forget-confirm" disabled={stage === "busy"} onClick={async () => {
        if (writing.revision === undefined) { setStage("failed"); return; }
        setStage("busy");
        onStart();
        try {
          await forget(writing.id, writing.revision);
          setStage("forgotten");
        } catch {
          const saved = await memory.memoryWritings?.().then((r) => [...r.writings, ...(r.highlights ?? [])].some((c) => c.id === writing.id), () => true) ?? true;
          setStage(saved ? "failed" : "cleanupFailed");
        }
        onSettled();
      }}>{t("memoryForget")}</button>
      <button type="button" disabled={stage === "busy"} onClick={() => setStage("idle")}>{t("cancel")}</button>
    </div>
  </div>;
  return <div className="memory-forget-actions">
    <button type="button" className="memory-forget-start" onClick={() => setStage("confirm")}>{t("memoryForget")}</button>
    {(stage === "failed" || stage === "cleanupFailed") && <p className="memory-forget-note" role="alert">{t(stage === "failed" ? "memoryForgetFailed" : "memoryForgetCleanupFailed")}</p>}
  </div>;
}

function EpisodeButton({ episode, onOpenChat, onOpenLibrary }: {
  episode: MemoryDay["episodes"][number]; onOpenChat?: (threadId: string) => void; onOpenLibrary?: (meetingId: string | null) => void;
}) {
  const { t, lang } = useLanguage();
  const openNote = useContext(OpenMyNote);
  const meeting = episode.meetingId;
  const thread = episode.threadId;
  const note = episode.noteId;
  const open = note && openNote ? () => openNote(note) : meeting && onOpenLibrary ? () => onOpenLibrary(meeting) : thread && onOpenChat ? () => onOpenChat(thread) : undefined;
  const time = new Intl.DateTimeFormat(locale[lang], { hour: "numeric", minute: "2-digit" }).format(new Date(episode.occurredAt));
  return <button type="button" className="memory-plain-row" disabled={!open} onClick={open}>
    <span>{episode.title || t(meeting ? "meetingUntitled" : "memoryOpenSource")}</span>
    <span className="memory-row-detail">{[t(note ? "memoryMyNote" : meeting ? "memoryMeeting" : "memoryChat"), time].join(" · ")}</span>
  </button>;
}

/** One Biography entry: a day the Brain knows, the daily notes on it, or both. */
type BiographyDay = { key: string; brain: MemoryDay | null; notes: NoteRow[] };

/** The Brain's days and the daily notes as one list, newest first, read a page at a time whenever Biography opens. */
function useBiography(memory: MemoryData | null, notes: NoteRow[] | undefined, open: boolean) {
  const { lang } = useLanguage();
  // `next` is the page after the ones shown, read ahead so "Show earlier days" only appears when there are some. Null: not read yet.
  const [pages, setPages] = useState<{ shown: MemoryDay[]; next: MemoryDay[] | null } | null>(null);
  const [limit, setLimit] = useState(NOTE_PAGE);
  const read = useCallback(async (before: string | null) => {
    try { return (await memory?.memoryDays?.(before, timezoneOffset(), lang))?.days ?? []; } catch { return []; }
  }, [memory, lang]);
  useEffect(() => {
    if (!open) return;
    let current = true;
    void read(null).then((shown) => { if (current) setPages({ shown, next: shown.length > 0 ? null : [] }); });
    return () => { current = false; };
  }, [open, read]);
  const oldest = pages?.shown.at(-1)?.day ?? "";
  const unread = pages?.next === null;
  useEffect(() => {
    if (!unread) return;
    let current = true;
    void read(oldest).then((next) => { if (current) setPages((now) => now && { ...now, next }); });
    return () => { current = false; };
  }, [unread, oldest, read]);
  const all = useMemo(() => {
    if (!pages) return null;
    const days = new Map<string, BiographyDay>(pages.shown.map((d) => [d.day, { key: d.day, brain: d, notes: [] }]));
    for (const note of notes ?? []) {
      if (note.section !== "biography" || !note.date) continue;
      const day = days.get(note.date);
      if (day) day.notes.push(note);
      // A day only the notes know waits until the Brain's own days reach back that far.
      else if (pages.next?.length === 0 || note.date > oldest) days.set(note.date, { key: note.date, brain: null, notes: [note] });
    }
    return [...days.values()].sort((a, b) => b.key.localeCompare(a.key));
  }, [pages, notes, oldest]);
  const earlier = all && all.length > limit ? () => setLimit(limit + NOTE_PAGE)
    : pages?.next?.length ? () => setPages({ shown: [...pages.shown, ...pages.next!], next: null }) : null;
  return { days: all && all.slice(0, limit), earlier };
}

function dayTitle(key: string, lang: Language) {
  return new Intl.DateTimeFormat(locale[lang], { dateStyle: "full", timeZone: "UTC" }).format(new Date(`${key}T12:00:00Z`));
}
const dailyNoteTitle = (note: NoteRow, t: (key: StringKey) => string) => note.title === note.date ? t("memoryDailyNote") : note.title;

function BiographyList({ days, earlier, selection, onOpen }: ReturnType<typeof useBiography> & { selection: Selection; onOpen: (s: Selection) => void }) {
  const { t, lang } = useLanguage();
  if (!days) return null;
  if (days.length === 0) return <Empty text={t("memoryEmptyBiography")} />;
  // Many turns of one chat are one thing that happened.
  const happened = ({ brain, notes }: BiographyDay) => [...new Set([...(brain?.episodes ?? []).map((e) => e.title), ...notes.map((n) => dailyNoteTitle(n, t))])].filter(Boolean).join(" · ");
  return <>
    <Group>{days.map((d) => <Row key={d.key} selected={selection?.kind === "biography" && selection.id === d.key}
      onClick={() => onOpen({ kind: "biography", id: d.key })} title={dayTitle(d.key, lang)} detail={d.brain?.summary || happened(d)} />)}</Group>
    {earlier && <button type="button" className="memory-inline-link memory-more" onClick={earlier}>{t("memoryEarlier")}</button>}
  </>;
}

function BiographyPage({ day, index, snap, onOpen, onOpenChat, onOpenLibrary }: {
  day: BiographyDay | undefined; index: MemoryIndex | null; snap: NotesSnapshot | null; onOpen: (s: Selection) => void;
  onOpenChat?: (threadId: string) => void; onOpenLibrary?: (meetingId: string | null) => void;
}) {
  const { lang, t } = useLanguage();
  if (!day) return null;
  const { brain, notes } = day;
  return <div className="memory-page memory-recap">
    <p className="memory-eyebrow">{t("memoryRecap")}</p>
    <h2 className="memory-title">{dayTitle(day.key, lang)}</h2>
    {brain && <>
      {brain.summary && <p className="memory-day-summary">{brain.summary}</p>}
      {brain.people.length > 0 && <section className="memory-section"><h3>{t("memoryMet")}</h3>
        <ul className="memory-chips">{brain.people.map((p) => <li key={p.id}><button type="button" className="memory-chip" onClick={() => onOpen({ kind: "entity", id: p.id })}>{p.name}</button></li>)}</ul></section>}
      {brain.decisions.length > 0 && <section className="memory-section"><h3>{t("memoryDecisions")}</h3>
        <ul className="memory-plain">{brain.decisions.map((d) => <li key={d.id}><Declaration decision={d} /><SourceLink source={d.evidence[0] ?? null} onOpenChat={onOpenChat} /></li>)}</ul></section>}
      {brain.episodes.length > 0 && <section className="memory-section"><h3>{t("memoryHappened")}</h3>
        <ul className="memory-plain">{brain.episodes.map((e) => <li key={e.eventId}><EpisodeButton episode={e} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />{e.tldr && <p className="memory-meta">{e.tldr}</p>}</li>)}</ul></section>}
    </>}
    {notes.length > 0 && <section className="memory-section"><h3>{t("memoryNotes")}</h3>
      <ul className="memory-plain">{notes.map((n) => <li key={n.id}><button type="button" className="memory-plain-row" onClick={() => onOpen({ kind: "note", id: n.id })}>
        <span>{dailyNoteTitle(n, t)}</span><span className="memory-row-detail">{n.source === "arca" ? t("memoryArcaMemories") : snap?.vault?.name ?? t("memoryVaultFallback")}</span></button></li>)}</ul></section>}
    {index && brain && brain.promises.length > 0 && <section className="memory-section"><h3>{t("memoryPromises")}</h3>
      {brain.promises.map((p) => <p key={p.id} className="memory-meta">{`${p.action} · ${counterparty(index, p, t)}`}</p>)}</section>}
  </div>;
}

function SourceLink({ source, onOpenChat }: { source: MemorySource | null; onOpenChat?: (threadId: string) => void }) {
  const { t } = useLanguage();
  const thread = source?.threadId;
  if (!thread || !onOpenChat) return null;
  return <button type="button" className="memory-source-link" onClick={() => onOpenChat(thread)}>{t("memoryOpenSource")}</button>;
}

function Quote({ source, onOpenChat }: { source: MemorySource; onOpenChat?: (threadId: string) => void }) {
  const { t, lang } = useLanguage();
  return <figure className="memory-quote">
    <blockquote>{source.before && <span className="memory-quote-context">{source.before}</span>}
      <mark>{source.quote}</mark>{source.after && <span className="memory-quote-context">{source.after}</span>}</blockquote>
    <figcaption>{[source.title, day(source.occurredAt, lang)].filter(Boolean).join(" · ")}
      {" "}<SourceLink source={source} onOpenChat={onOpenChat} /></figcaption>
    <span className="visually-hidden">{t("memorySource")}</span>
  </figure>;
}

function PromisePage({ index, promise, onOpen, onOpenChat }: { index: MemoryIndex; promise: MemoryPromise; onOpen: (s: Selection) => void; onOpenChat?: (threadId: string) => void }) {
  const { t, lang } = useLanguage();
  const mine = isOwnersPromise(index, promise, useContext(MeetingHandoffContext)?.ownerName ?? null);
  const other = mine ? promise.beneficiaryId : promise.promisorId;
  const overdue = isOverdue(promise);
  return <div className="memory-page">
    <p className="memory-eyebrow">{t(mine ? "memoryIOwe" : "memoryOwedToMe")}</p>
    <h2 className="memory-title">{promise.action}</h2>
    <p className="memory-meta">
      <button type="button" className="memory-inline-link" onClick={() => onOpen({ kind: "entity", id: other })}>{entityName(index, other) ?? t("memoryMe")}</button>
      <span className="memory-dot" aria-hidden="true" />
      <span data-overdue={overdue || undefined}>{overdue ? `${t("memoryOverdue")} · ${dueLabel(promise, lang, t)}` : dueLabel(promise, lang, t)}</span>
    </p>
    {promise.source && promise.source.quote && <Quote source={promise.source} onOpenChat={onOpenChat} />}
  </div>;
}

function decidedBy(d: MemoryClaim, t: (key: StringKey) => string) {
  if (!d.decidedBy) return null;
  return ["me", "나", "i"].includes(d.decidedBy.toLowerCase()) ? t("memoryDecidedByMe") : fill(t("memoryDecidedBy"), { name: d.decidedBy });
}

function DecisionPage({ index, decision, onOpen, onOpenChat }: { index: MemoryIndex; decision: MemoryDecision; onOpen: (s: Selection) => void; onOpenChat?: (threadId: string) => void }) {
  const { t, lang } = useLanguage();
  const history = decisionHistory(index, decision);
  const source = decision.evidence[0] ?? null;
  const project = decision.subjectId === index.ownerId ? null : index.entries.find((e) => e.id === decision.subjectId);
  return <div className="memory-page">
    {project && <button type="button" className="memory-eyebrow memory-inline-link" onClick={() => onOpen({ kind: "entity", id: project.id })}>{project.name}</button>}
    <Declaration decision={decision} />
    <p className="memory-meta">{[day(decision.validFrom, lang), decidedBy(decision, t)].filter(Boolean).join(" · ")}
      {" "}<SourceLink source={source} onOpenChat={onOpenChat} /></p>
    {decision.why && <p className="memory-why">{fill(t("memoryWhy"), { why: decision.why })}</p>}
    {decision.replacedBy && <button type="button" className="memory-inline-link" onClick={() => onOpen({ kind: "decision", id: decision.replacedBy! })}>{t("memoryReplacedBy")}</button>}
    {history.length > 1 && <section className="memory-section"><h3>{t("memoryHistory")}</h3>
      <ol className="memory-history">{history.map((d) => <li key={d.id}><button type="button" className="memory-history-row" aria-current={d.id === decision.id || undefined}
        data-struck={d.replacedBy !== null || undefined} onClick={() => onOpen({ kind: "decision", id: d.id })}>
        <span>{d.value}</span><span className="memory-row-detail">{day(d.validFrom, lang)}</span></button></li>)}</ol></section>}
  </div>;
}

function Declaration({ decision }: { decision: MemoryDecision | MemoryClaim }) {
  const struck = "replacedBy" in decision ? decision.replacedBy !== null : decision.validTo !== null;
  return <p className="memory-declaration" data-struck={struck || undefined}>{decision.value}</p>;
}

function EntityPage({ memory, index, id, onOpen, onOpenChat, onOpenLibrary }: {
  memory: MemoryData; index: MemoryIndex; id: string; onOpen: (s: Selection) => void;
  onOpenChat?: (threadId: string) => void; onOpenLibrary?: (meetingId: string | null) => void;
}) {
  const { t, lang } = useLanguage();
  const [page, setPage] = useState<MemoryPage | null>(null);
  const seq = useRef(0);
  const decisionsKey = index.decisions.length + index.promises.length;
  useEffect(() => {
    let current = true;
    const read = ++seq.current;
    memory.memoryEntity(id).then((value) => { if (current && read === seq.current) setPage(value); }, () => undefined);
    return () => { current = false; };
  }, [memory, id, decisionsKey]);
  if (!page) return null;
  const kind = page.entity.kind;
  const decisions = index.decisions.filter((d) => d.subjectId === id);
  const notes = page.facts.filter((c) => c.predicate === "note" || c.predicate === "preference");
  const facts = page.facts.filter((c) => !["decision", "note", "preference", "works_at", "works_on"].includes(c.predicate));
  const people = page.links.filter((l) => l.kind === "person");
  const others = page.links.filter((l) => l.kind !== "person");
  const promises = kind === "project" ? index.promises.filter((p) => p.status === "open" && p.projectIds.includes(id)) : [...page.owedBy, ...page.owedTo];
  const eyebrow: StringKey = kind === "project" ? "memoryProjects" : kind === "org" ? "memoryCompany" : "memoryOthers";
  return <div className="memory-page">
    <p className="memory-eyebrow">{t(eyebrow)}</p>
    <h2 className="memory-title">{page.entity.name}</h2>
    {facts.length > 0 && <dl className="memory-facts">{facts.map((c) => <div key={c.id}><dt>{PREDICATE_LABELS[c.predicate][lang]}</dt><dd>{c.value}</dd></div>)}</dl>}
    {decisions.length > 0 && <section className="memory-section"><h3>{t("memoryDecisions")}</h3>
      <ul className="memory-plain">{sortedDecisions({ ...index, decisions }).map((d) => <li key={d.id}>
        <button type="button" className="memory-plain-row" onClick={() => onOpen({ kind: "decision", id: d.id })}>
          <Declaration decision={d} /><span className="memory-row-detail">{day(d.validFrom, lang)}</span></button></li>)}</ul></section>}
    {people.length > 0 && <section className="memory-section"><h3>{t(kind === "org" ? "memoryPeopleAtOrg" : "memoryPeopleOnProject")}</h3>
      <ul className="memory-chips">{people.map((l) => <li key={l.id}><button type="button" className="memory-chip" onClick={() => onOpen({ kind: "entity", id: l.id })}>{l.name}</button></li>)}</ul></section>}
    {promises.length > 0 && <section className="memory-section"><h3>{t("memoryOpenPromises")}</h3>
      <ul className="memory-plain">{promises.map((p) => <li key={p.id}><button type="button" className="memory-plain-row" onClick={() => onOpen({ kind: "promise", id: p.id })}>
        <span>{p.action}</span><span className="memory-row-detail" data-overdue={isOverdue(p) || undefined}>{`${counterparty(index, p, t)} · ${isOverdue(p) ? t("memoryOverdue") : dueLabel(p, lang, t)}`}</span></button></li>)}</ul></section>}
    {notes.length > 0 && <section className="memory-section"><h3>{t("memoryRemembered")}</h3>
      <ul className="memory-plain">{notes.map((c) => <li key={c.id} className="memory-note">{c.value}</li>)}</ul></section>}
    {page.events.length > 0 && <section className="memory-section"><h3>{t("memoryEpisodes")}</h3>
      <ul className="memory-plain">{page.events.map((e) => <li key={e.eventId}>
        <EpisodeButton episode={e} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} /></li>)}</ul></section>}
    {others.length > 0 && <section className="memory-section"><h3>{t("memoryLinked")}</h3>
      <ul className="memory-chips">{others.map((l) => <li key={l.id}><button type="button" className="memory-chip" onClick={() => onOpen({ kind: "entity", id: l.id })}>{l.name}</button></li>)}</ul></section>}
  </div>;
}
