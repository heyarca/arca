import { pollWhileVisible } from "../data/visiblePolling";
import { createContext, lazy, Suspense, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { Sample } from "../components/Sample";
import { PREDICATE_LABELS } from "../data/brain";
import type { DesktopData } from "../data/contract";
import type { MeetingRow } from "../data/localMeetings";
import {
  buildSection, decisionHistory, entityName, hasMemory, isOverdue, liveBrain, searchIndex, sortedDecisions, timezoneOffset,
} from "../data/memory";
import { specialEpisodeKind } from "../data/memory";
import type { MemoryClaim, MemoryData, MemoryDay, MemoryDecision, MemoryIndex, MemoryPage, MemoryPromise, MemorySource, SectionRow, SpecialEpisodeKind } from "../data/memory";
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
import { samples } from "../data/samples";
import { locale } from "../strings/catalog";
import type { Language, StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Dossier } from "./Dossier";
import "../styles/memory-wiki.css";

const MarkdownPanel = lazy(() => import("../components/MarkdownPanel").then((m) => ({ default: m.MarkdownPanel })));
const EMPTY_INDEX: MemoryIndex = { ownerId: "", entries: [], promises: [], decisions: [] };
const NOTE_PAGE = 300;

// Memory: one searchable wiki over the local Brain, two panes like Notes and
// Mail. Recent recordings sit on top; the segments are People, Projects,
// Writings (only the user's own words) and Biography (one card per day).
// People and Projects open with "Needs you" pinned: promises surface there,
// and decisions live in Projects and Biography as declaration lines. Typing in
// search swaps the list for results grouped across everything, promises and
// decisions included. Orgs and topics open from links and search. An empty
// list shows a tagged, inert sample of what it will hold (data/samples.ts);
// the first real row replaces it.

export type MemorySegment = "people" | "projects" | "writings" | "biography" | "notes";
type Selection = { kind: "entity" | "promise" | "decision" | "writing" | "note" | "biography" | "mynote"; id: string } | null;

const SEGMENTS: { id: MemorySegment; label: StringKey }[] = [
  { id: "people", label: "memoryPeople" },
  { id: "projects", label: "memoryProjects" },
  { id: "writings", label: "memoryWritings" },
  { id: "biography", label: "memoryBiography" },
  { id: "notes", label: "memoryMine" },
];
const EMPTY: Record<MemorySegment, StringKey> = {
  people: "memoryEmptyPeople", projects: "memoryEmptyProjects", writings: "memoryEmptyWritings", biography: "memoryEmptyBiography", notes: "noteEmptyList",
};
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
  /** Library's list header (title, search, Recordings | Wiki): the wiki then sits in Library's own two columns. */
  chrome?: ReactNode;
}) {
  const { t, lang } = useLanguage();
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
  const onSegment = (id: MemorySegment) => { setSegment(id); setQuery(""); setSelection(null); };
  const list = mineList ?? (unavailable && !notesApi ? <Empty text={t("memoryUnavailable")} /> : !(index ?? (unavailable ? EMPTY_INDEX : null)) ? null : searching
    ? <SearchList index={index ?? EMPTY_INDEX} query={query} notes={notes} noteHits={noteHits} imported={imported} mine={mineHits} snap={snap} selection={selection} onOpen={open} />
    : segment === "biography" && (memory || notesApi) ? <BiographyList memory={memory} notes={noteRows.filter((n) => n.section === "biography")}
      selection={selection} onOpen={open} /> : <SegmentList memory={memory} index={index ?? EMPTY_INDEX} segment={segment}
      noteRows={noteRows.filter((n) => n.section === segment)} snap={snap} selection={selection} onOpen={open} />);
  const page = minePage(selection) ?? (selection?.kind === "note" && notesApi ? <NotePage key={selection.id} data={data} api={notesApi} id={selection.id}
    title={noteRows.find((n) => n.id === selection.id)?.title} onOpen={open} />
    : selection?.kind === "biography" ? <BiographyRecap memory={memory} index={index} notes={noteRows.filter((n) => n.section === "biography")}
      snap={snap} dayKey={selection.id} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
    : index && memory && selection ? <Detail key={`${selection.kind}:${selection.id}`} memory={memory} index={index} selection={selection} onOpen={open} onForgot={rescan}
      onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
    : segment === "biography" && !searching && (memory || notesApi) ? <BiographyRecap memory={memory} index={index}
        notes={noteRows.filter((n) => n.section === "biography")} snap={snap} dayKey={null}
        onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
        : <p className="memory-pick">{t("memoryPick")}</p>);
  const openMyNote = mineApi ? (id: string) => { setSegment("notes"); setQuery(""); setSelection({ kind: "mynote", id }); } : null;
  if (chrome) {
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
  if (segment === "biography" && !searching && !selection && (memory || notesApi)) {
    return <OpenMyNote.Provider value={openMyNote}><div className="memory">
      <MemoryTop data={data} query={query} setQuery={setQuery} segment={segment} searching={searching} mine={Boolean(mineApi)}
        onSegment={(id) => { setSegment(id); setQuery(""); setSelection(null); }} onOpenLibrary={onOpenLibrary} real={noteRows.length > 0} />
      {banner}
      <Biography key={lang} memory={memory} index={index} notes={noteRows.filter((n) => n.section === "biography")} snap={snap}
        onOpen={(next) => { setSelection(next); }} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
    </div></OpenMyNote.Provider>;
  }
  return (
    <OpenMyNote.Provider value={openMyNote}><div className="memory" data-detail={selection ? "open" : undefined}>
      <MemoryTop data={data} query={query} setQuery={setQuery} segment={segment} searching={searching} mine={Boolean(mineApi)}
        onSegment={(id) => { setSegment(id); setQuery(""); setSelection(null); }} onOpenLibrary={onOpenLibrary} real={noteRows.length > 0} />
      {banner}
      <div className="memory-panes">
        <nav className="memory-list" aria-label={searching ? t("memorySearch") : t(SEGMENTS.find((s) => s.id === segment)!.label)}>
          {mineList ?? (unavailable && !notesApi ? <Empty text={t("memoryUnavailable")} /> : !(index ?? (unavailable ? EMPTY_INDEX : null)) ? null : searching
            ? <SearchList index={index ?? EMPTY_INDEX} query={query} notes={notes} noteHits={noteHits} imported={imported} mine={mineHits} snap={snap} selection={selection} onOpen={open} />
            : segment === "biography" ? null : <SegmentList memory={memory} index={index ?? EMPTY_INDEX} segment={segment}
              noteRows={noteRows.filter((n) => n.section === segment)} snap={snap} selection={selection} onOpen={open} />)}
        </nav>
        <article className="memory-detail" aria-live="polite">
          {selection && <button type="button" className="memory-back" onClick={() => setSelection(null)}><Icon name="back" />{t("memoryBack")}</button>}
          {minePage(selection) ?? (selection?.kind === "note" && notesApi ? <NotePage key={selection.id} data={data} api={notesApi} id={selection.id}
            title={noteRows.find((n) => n.id === selection.id)?.title} onOpen={open} />
            : selection?.kind === "biography" ? <BiographyRecap memory={memory} index={index} notes={noteRows.filter((n) => n.section === "biography")}
              snap={snap} dayKey={selection.id} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
            : index && memory && selection ? <Detail key={`${selection.kind}:${selection.id}`} memory={memory} index={index} selection={selection} onOpen={open} onForgot={rescan}
            onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />
            : <p className="memory-pick">{t("memoryPick")}</p>)}
        </article>
      </div>
    </div></OpenMyNote.Provider>
  );
}

function MemoryTop({ data, query, setQuery, segment, searching, onSegment, onOpenLibrary, real, mine }: {
  data: DesktopData; /** Real notes exist: no sample card anywhere on this page. */ real?: boolean; query: string; setQuery: (q: string) => void; segment: MemorySegment; searching: boolean; mine?: boolean;
  onSegment: (id: MemorySegment) => void; onOpenLibrary?: (meetingId: string | null) => void;
}) {
  const { t } = useLanguage();
  return (
      <header className="memory-top">
        <h1 className="visually-hidden">{t("memory")}</h1>
        <RecentRecordings data={data} onOpenLibrary={onOpenLibrary} real={real} />
        <MemoryControls query={query} setQuery={setQuery} segment={segment} searching={searching} onSegment={onSegment} mine={mine} />
      </header>
  );
}

function MemoryControls({ query, setQuery, segment, searching, onSegment, mine }: {
  query: string; setQuery: (q: string) => void; segment: MemorySegment; searching: boolean; onSegment: (id: MemorySegment) => void;
  /** This build keeps notes the person writes: the Notes tab shows. */
  mine?: boolean;
}) {
  const { t } = useLanguage();
  return <>
    <label className="memory-search"><Icon name="search" />
      <input type="search" value={query} onChange={(event) => setQuery(event.target.value)}
        placeholder={t("memorySearch")} aria-label={t("memorySearch")} /></label>
    <div className="memory-segments" role="tablist" aria-label={t("memorySegments")} data-hidden={searching || undefined}>
      {SEGMENTS.filter((s) => mine || s.id !== "notes").map(({ id, label }) => <button key={id} type="button" role="tab" aria-selected={!searching && segment === id}
        onClick={() => onSegment(id)}>{t(label)}</button>)}
    </div>
  </>;
}

/** The latest three local meetings, newest first; "See all" opens the Library search. */
export function RecentRecordings({ data, onOpenLibrary, real }: { data: DesktopData; onOpenLibrary?: (meetingId: string | null) => void; real?: boolean }) {
  const { t, lang } = useLanguage();
  const api = data.localMeetings;
  const [rows, setRows] = useState<MeetingRow[] | "error" | null>(null);
  useEffect(() => {
    if (!api) return;
    let current = true;
    const read = () => (api.recent ? api.recent() : api.list().then(({ meetings }) => meetings.slice(0, 3))).then((recent) => { if (current) setRows(recent); }, () => { if (current) setRows((prev) => prev ?? "error"); });
    const stop = pollWhileVisible(read, 5000);
    return () => { current = false; stop(); };
  }, [api]);
  // Library has no nav place: this strip is the way in, so it always shows See all.
  return <section className="memory-recent" aria-label={t("memoryRecentRecordings")}>
    <div className="memory-recent-head">
      <h2>{t("memoryRecentRecordings")}</h2>
      {onOpenLibrary && <button type="button" className="memory-inline-link" onClick={() => onOpenLibrary(null)}>{t("memorySeeAll")}</button>}
    </div>
    {!api ? <p className="memory-recent-note">{t("memoryRecordingsInLibrary")}</p>
      : rows === null ? null
        : rows === "error" ? <p role="alert">{t("meetingLoadError")}</p>
        : rows.length === 0 && real ? <p className="memory-recent-note">{t("memoryNoRecordings")}</p>
        : rows.length === 0 ? <Sample hint={t("memoryNoRecordings")} label={t("memoryRecentRecordings")}>
          <ul>{samples(lang).recordings.map((row) => <li key={row.title}><span className="memory-recording">
            <span className="memory-row-title">{row.title}</span>
            <span className="memory-row-detail">{length(row.minutes * 60000, lang)}</span>
            <span className="memory-recording-state" data-ready={row.ready || undefined}>{t(row.ready ? "memoryReady" : "memoryProcessing")}</span>
          </span></li>)}</ul>
        </Sample>
          : <ul>{rows.map((row) => <li key={row.id}>
            <button type="button" className="memory-recording" onClick={() => onOpenLibrary?.(row.id)}>
              <span className="memory-row-title">{row.title || t("meetingUntitled")}</span>
              <span className="memory-row-detail">{[day(row.createdAt, lang), row.durationMs ? length(row.durationMs, lang) : null].filter(Boolean).join(" · ")}</span>
              <span className="memory-recording-state" data-ready={row.phase === "complete" || undefined}>{t(row.phase === "complete" ? "memoryReady" : row.phase === "failed" ? "meetingFailed" : "memoryProcessing")}</span>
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

/** What an empty People, Projects or Writings list will hold. */
function SampleRows({ segment }: { segment: Exclude<MemorySegment, "biography"> }) {
  const { t, lang } = useLanguage();
  const example = samples(lang);
  const rows = segment === "people" ? example.people.map((p) => ({ title: p.name, detail: p.detail, promises: p.promises }))
    : segment === "projects" ? example.projects.map((p) => ({ title: p.name, detail: p.detail, promises: 0 }))
      : example.writings.map((w) => ({ title: w, detail: null, promises: 0 }));
  return <div className="memory-sample"><Sample hint={t(EMPTY[segment])} label={t(SEGMENTS.find((s) => s.id === segment)!.label)}>
    <ul>{rows.map((row) => <li key={row.title}><span className="memory-row">
      <span className="memory-row-text">
        <span className="memory-row-title">{row.title}</span>
        {row.detail && <span className="memory-row-detail">{row.detail}</span>}
      </span>
      {row.promises > 0 && <span className="memory-count">{countLabel(row.promises, t)}</span>}
    </span></li>)}</ul>
  </Sample></div>;
}

/** What an empty Biography will hold: one day card. */
function SampleDay() {
  const { t, lang } = useLanguage();
  const { day: d } = samples(lang);
  return <div className="memory-biography"><div className="memory-days memory-sample">
    <Sample hint={t(EMPTY.biography)} label={t("memoryBiography")}>
      <div className="memory-day">
        <h2 className="memory-day-title">{d.title}</h2>
        <p className="memory-day-summary">{d.summary}</p>
        <div className="memory-day-row"><h3>{t("memoryMet")}</h3>
          <ul className="memory-chips">{d.people.map((name) => <li key={name}><span className="memory-chip">{name}</span></li>)}</ul></div>
        <div className="memory-day-row"><h3>{t("memoryPromises")}</h3>
          <ul className="memory-plain"><li className="memory-day-line"><span>{d.promise}</span></li></ul></div>
        <div className="memory-day-row"><h3>{t("memoryDecisions")}</h3>
          <p className="memory-declaration">{d.decision}</p></div>
      </div>
    </Sample>
  </div></div>;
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
    if (needsYou.length + rest.length + noteRows.length === 0) return <SampleRows segment={segment} />;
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
      {snap.detected.slice(0, 3).map((v, i) => <button key={v.id} type="button" className={i === 0 ? "memory-notes-primary" : "memory-notes-secondary"}
        onClick={() => onConnect(v.id)}>{fill(t("memoryObsidianConnect"), { name: v.name })}</button>)}
      <button type="button" className={first ? "memory-inline-link" : "memory-notes-primary"} onClick={() => onConnect()}>{t("memoryObsidianPick")}</button>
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
  if (writings.length + highlights.length + noteRows.length === 0) return <SampleRows segment="writings" />;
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

/** Load-more pages of days, newest first, generating missing entries one at a time. */
function useDays(memory: MemoryData | null, visible: ReadonlySet<string>) {
  const { lang } = useLanguage();
  const [days, setDays] = useState<MemoryDay[]>([]);
  const [done, setDone] = useState(false);
  const [loading, setLoading] = useState(false);
  const [writing, setWriting] = useState<string | null>(null);
  const attempted = useRef(new Set<string>());
  const inFlight = useRef<string | null>(null);
  const deferred = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  const [retry, setRetry] = useState(0);
  const mounted = useRef(true);
  const reading = useRef(false);
  useEffect(() => {
    mounted.current = true;
    const timers = deferred.current;
    return () => { mounted.current = false; for (const timer of timers.values()) clearTimeout(timer); timers.clear(); };
  }, []);
  const offset = timezoneOffset();
  const loadMore = useRef<() => void>(() => undefined);
  loadMore.current = () => {
    const read = memory?.memoryDays?.bind(memory);
    if (!read) { setDone(true); return; }
    if (reading.current || done) return;
    reading.current = true;
    setLoading(true);
    read(days.at(-1)?.day ?? null, offset, lang).then((r) => {
      if (!mounted.current) return;
      setDays((prev) => [...prev, ...r.days.filter((d) => !prev.some((p) => p.day === d.day))]);
      if (r.days.length === 0) setDone(true);
    }, () => { if (mounted.current) setDone(true); }).finally(() => { reading.current = false; if (mounted.current) setLoading(false); });
  };
  useEffect(() => { loadMore.current(); }, []);
  const missing = days.find((d) => !d.summary && d.episodes.length > 0 &&
    (visible.has(d.day) || (typeof IntersectionObserver === "undefined" && d === days[0])) &&
    !attempted.current.has(d.key));
  useEffect(() => {
    if (!memory?.summarizeDay || !missing || inFlight.current) return;
    const { day, key } = missing;
    inFlight.current = key;
    attempted.current.add(key);
    setWriting(day);
    memory.summarizeDay(day, offset, lang).then(({ summary, deferred: busy }) => {
      if (mounted.current && busy) {
        deferred.current.set(key, setTimeout(() => {
          deferred.current.delete(key);
          attempted.current.delete(key);
          setRetry((n) => n + 1);
        }, 30_000));
      }
      if (mounted.current && summary?.trim()) setDays((prev) => prev.map((d) =>
        d.day === day && d.key === key ? { ...d, summary } : d));
    }, () => {}).finally(() => {
      inFlight.current = null;
      if (mounted.current) setWriting(null);
    });
  }, [memory, missing, writing, offset, lang, retry]);
  return { days, done, loading, writing, loadMore: () => loadMore.current() };
}

/** One vertical, endless timeline: one card per day, newest on top. */
function Biography({ memory, index, notes, snap, onOpen, onOpenChat, onOpenLibrary }: {
  memory: MemoryData | null; index: MemoryIndex | null; notes: NoteRow[]; snap: NotesSnapshot | null; onOpen: (s: Selection) => void;
  onOpenChat?: (threadId: string) => void; onOpenLibrary?: (meetingId: string | null) => void;
}) {
  const { t, lang } = useLanguage();
  const [visible, setVisible] = useState<ReadonlySet<string>>(new Set());
  const [zoom, setZoom] = useState<"year" | "month" | "week" | "day">("month");
  const [starred, setStarred] = useState<Set<string>>(new Set());
  const list = useRef<HTMLOListElement>(null);
  const { days, done, loading, writing, loadMore } = useDays(memory, visible);
  useEffect(() => {
    if (!list.current || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver((entries) => {
      setVisible((prev) => {
        const next = new Set(prev);
        for (const entry of entries) {
          const day = entry.target.getAttribute("data-day");
          if (day) { if (entry.isIntersecting) next.add(day); else next.delete(day); }
        }
        return next;
      });
    });
    for (const card of list.current.children) observer.observe(card);
    return () => observer.disconnect();
  }, [days.length, notes.length]);
  const sentinel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = sentinel.current;
    if (!node || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) loadMore(); }, { rootMargin: "600px" });
    observer.observe(node);
    return () => observer.disconnect();
  });
  // Daily notes join the day they belong to; a day only the notes know gets a card of its own, but never
  // above a day the Brain has not paged in yet.
  const entries = useMemo(() => {
    const byDay = new Map<string, NoteRow[]>();
    for (const note of notes) if (note.date) byDay.set(note.date, [...(byDay.get(note.date) ?? []), note]);
    const floor = done ? "" : days.at(-1)?.day ?? "";
    const known = new Set(days.map((d) => d.day));
    const merged = days.map((d) => ({ day: d.day, brain: d as MemoryDay | null, notes: byDay.get(d.day) ?? [] }));
    for (const [key, rows] of byDay) if (!known.has(key) && key >= floor) merged.push({ day: key, brain: null, notes: rows });
    return merged.sort((a, b) => b.day.localeCompare(a.day));
  }, [notes, days, done]);
  if (entries.length === 0 && done) return <SampleDay />;
  const title = (d: string) => new Intl.DateTimeFormat(locale[lang], { month: "long", day: "numeric", weekday: "long", year: "numeric", timeZone: "UTC" })
    .format(new Date(`${d}T12:00:00Z`));
  return <div className="memory-biography" onWheel={(event) => {
    if (!event.metaKey || Math.abs(event.deltaY) < 1) return;
    const levels = ["year", "month", "week", "day"] as const;
    const next = levels[Math.max(0, Math.min(levels.length - 1, levels.indexOf(zoom) + (event.deltaY > 0 ? 1 : -1)))];
    if (next && next !== zoom) { event.preventDefault(); setZoom(next); }
  }}>
    <div className="memory-timeline-tools" role="toolbar" aria-label={t("memoryTimelineZoom")}>
      <span>{t("memoryTimelineZoom")}</span>
      {(["year", "month", "week", "day"] as const).map((level) => <button key={level} type="button" aria-pressed={zoom === level}
        onClick={() => setZoom(level)}>{t(`memoryZoom${level.charAt(0).toUpperCase()}${level.slice(1)}` as StringKey)}</button>)}
    </div>
    <ol ref={list} className="memory-days" data-zoom={zoom}>{entries.map(({ day: key, brain: d, notes: dayNotes }) => {
      const special = d?.episodes.map((episode) => ({ episode, kind: specialEpisodeKind(episode, d) })).find((item) => item.kind) ?? null;
      const specialDayKeys = entries.filter((entry) => entry.brain?.episodes.some((episode) => specialEpisodeKind(episode, entry.brain!))).map((entry) => entry.day);
      const anniversary = isAnniversary(key, specialDayKeys);
      const marked = Boolean(special || anniversary || starred.has(key));
      return <li key={key} data-day={key} className="memory-day" data-special={marked || undefined}>
      <h2 className="memory-day-title">{title(key)}</h2>
      {marked && <div className="memory-day-moment"><MomentPet kind={special?.kind ?? "moment"} anniversary={anniversary} />
        <button type="button" className="memory-star" aria-label={starred.has(key) ? t("memoryUnstar") : t("memoryStar")} aria-pressed={starred.has(key)} onClick={() => setStarred((prev) => {
          const next = new Set(prev); if (next.has(key)) next.delete(key); else next.add(key); return next;
        })}><Icon name="star" /></button>
      </div>}
      {d && <>
      {d.summary ? <p className="memory-day-summary">{d.summary}</p>
        : writing === d.day ? <p className="memory-day-summary memory-day-pending" role="status">{t("memoryDayWriting")}</p> : null}
      {d.people.length > 0 && <div className="memory-day-row"><h3>{t("memoryMet")}</h3>
        <ul className="memory-chips">{d.people.map((p) => <li key={p.id}>
          <button type="button" className="memory-chip" onClick={() => onOpen({ kind: "entity", id: p.id })}>{p.name}</button></li>)}</ul></div>}
      {d.promises.length > 0 && <div className="memory-day-row"><h3>{t("memoryPromises")}</h3>
        <ul className="memory-plain">{d.promises.map((p) => <li key={p.id} className="memory-day-line">
          <span>{p.action}</span>{index && <span className="memory-row-detail" data-overdue={isOverdue(p) || undefined}>{counterparty(index, p, t)}</span>}</li>)}</ul></div>}
      {d.decisions.length > 0 && <div className="memory-day-row"><h3>{t("memoryDecisions")}</h3>
        <ul className="memory-plain">{d.decisions.map((dec) => <li key={dec.id}><Declaration decision={dec} /></li>)}</ul></div>}
      {d.episodes.length > 0 && <div className="memory-day-row"><h3>{t("memoryHappened")}</h3>
        <ul className="memory-plain">{d.episodes.map((e) => <li key={e.eventId}>
          <EpisodeButton episode={e} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} /></li>)}</ul></div>}
      </>}
      {dayNotes.length > 0 && <div className="memory-day-row"><h3>{t("memoryNotes")}</h3>
        <ul className="memory-plain">{dayNotes.map((n) => <li key={n.id}>
          <button type="button" className="memory-plain-row" onClick={() => onOpen({ kind: "note", id: n.id })}>
            <span>{n.title === n.date ? t("memoryDailyNote") : n.title}</span>
            <span className="memory-row-detail">{n.source === "arca" ? t("memoryArcaMemories") : snap?.vault?.name ?? t("memoryVaultFallback")}</span></button></li>)}</ul></div>}
      {marked && <button type="button" className="memory-recap-link" onClick={() => onOpen({ kind: "biography", id: key })}>{t("memoryOpenRecap")}</button>}
    </li>;
    })}</ol>
    <div ref={sentinel} className="memory-days-end">{loading && <span role="status">{t("loading")}</span>}
      {!done && !loading && <button type="button" className="memory-inline-link" onClick={loadMore}>{t("memoryEarlier")}</button>}</div>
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

function BiographyList({ memory, notes, selection, onOpen }: { memory: MemoryData | null; notes: NoteRow[]; selection: Selection; onOpen: (selection: Selection) => void }) {
  const { lang, t } = useLanguage();
  const [days, setDays] = useState<MemoryDay[]>([]);
  useEffect(() => { let live = true; const read = memory?.memoryDays; if (read) read.call(memory, null, timezoneOffset(), lang).then((result) => { if (live) setDays(result.days); }, () => undefined); return () => { live = false; }; }, [memory, lang]);
  const rows = days.map((item) => ({ day: item, note: notes.find((note) => note.date === item.day) }));
  return <div className="memory-biography-list"><h2>{t("memoryBiography")}</h2>{rows.map(({ day, note }) => <button key={day.day} type="button" className="memory-row" aria-current={selection?.kind === "biography" && selection.id === day.day || undefined}
    onClick={() => onOpen({ kind: "biography", id: day.day })}><span className="memory-row-text"><span className="memory-row-title">{day.summary || note?.detail || day.day}</span><span className="memory-row-detail">{day.day}</span></span></button>)}</div>;
}

function BiographyRecap({ memory, index, notes, snap, dayKey, onOpenChat, onOpenLibrary }: {
  memory: MemoryData | null; index: MemoryIndex | null; notes: NoteRow[]; snap: NotesSnapshot | null; dayKey: string | null;
  onOpenChat?: (threadId: string) => void; onOpenLibrary?: (meetingId: string | null) => void;
}) {
  const { lang, t } = useLanguage();
  const [days, setDays] = useState<MemoryDay[]>([]);
  useEffect(() => { let live = true; const read = memory?.memoryDays; if (read) read.call(memory, null, timezoneOffset(), lang).then((result) => { if (live) setDays(result.days); }, () => undefined); return () => { live = false; }; }, [memory, lang]);
  const current = days.find((day) => day.day === dayKey);
  if (!current) return <p className="memory-pick">{t("memoryPick")}</p>;
  return <div className="memory-page memory-recap"><p className="memory-eyebrow">{t("memoryRecap")}</p><h2 className="memory-title">{new Intl.DateTimeFormat(locale[lang], { dateStyle: "full", timeZone: "UTC" }).format(new Date(`${current.day}T12:00:00Z`))}</h2>
    {current.summary && <p className="memory-day-summary">{current.summary}</p>}
    {current.people.length > 0 && <section className="memory-section"><h3>{t("memoryMet")}</h3><p>{current.people.map((person) => person.name).join(", ")}</p></section>}
    {current.decisions.length > 0 && <section className="memory-section"><h3>{t("memoryDecisions")}</h3><ul className="memory-plain">{current.decisions.map((decision) => <li key={decision.id}><Declaration decision={decision} /><SourceLink source={decision.evidence[0] ?? null} onOpenChat={onOpenChat} /></li>)}</ul></section>}
    {current.episodes.length > 0 && <section className="memory-section"><h3>{t("memoryHappened")}</h3><ul className="memory-plain">{current.episodes.map((episode) => <li key={episode.eventId}><EpisodeButton episode={episode} onOpenChat={onOpenChat} onOpenLibrary={onOpenLibrary} />{episode.tldr && <p className="memory-meta">{episode.tldr}</p>}</li>)}</ul></section>}
    {notes.filter((note) => note.date === current.day).map((note) => <p key={note.id} className="memory-note">{note.detail || note.title}<span className="memory-row-detail">{note.source === "arca" ? t("memoryArcaMemories") : snap?.vault?.name ?? "Obsidian"}</span></p>)}
    {index && current.promises.length > 0 && <section className="memory-section"><h3>{t("memoryPromises")}</h3>{current.promises.map((promise) => <p key={promise.id} className="memory-meta">{`${promise.action} · ${counterparty(index, promise, t)}`}</p>)}</section>}
  </div>;
}

function isAnniversary(dayKey: string, days: string[]) {
  const [, month, date] = dayKey.split("-");
  return days.some((other) => other !== dayKey && other.slice(5) === `${month}-${date}` && other.slice(0, 4) < dayKey.slice(0, 4));
}

function MomentPet({ kind, anniversary }: { kind: SpecialEpisodeKind; anniversary: boolean }) {
  return <span className="memory-moment-pet" data-kind={kind} data-anniversary={anniversary || undefined}><ArcaPet size="card" />
    <svg className="memory-accessory" viewBox="0 0 48 48" aria-hidden="true"><path d={accessoryPath(kind)} /></svg></span>;
}

function accessoryPath(kind: SpecialEpisodeKind) {
  switch (kind) {
    case "founding": return "M10 14h28l-4-7H14zM15 7h18M24 2v5";
    case "launch": return "M24 5c7 8 7 15 0 23-7-8-7-15 0-23ZM19 34l-4 9 9-5 9 5-4-9";
    case "talk": return "M10 17h20a6 6 0 0 1 6 6v5H10zM36 28l7 4M17 36h18";
    case "travel": return "M12 17h24v22H12zM18 17v-5h12v5M18 25h12";
    case "birthday": return "M10 22h28v18H10zM8 22h32M16 17v5M24 13v9M32 17v5";
    case "deal": return "M7 25l9-7 8 7 8-7 9 7M16 18l5 5M32 18l-5 5";
    case "graduation": return "M5 16l19-9 19 9-19 9zM12 21v10c7 5 17 5 24 0V21";
    default: return "M24 5v38M5 24h38";
  }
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
  const mine = promise.promisorId === index.ownerId;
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
