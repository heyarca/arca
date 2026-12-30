import { pollWhileVisible } from "../data/visiblePolling";
import { parse, toPlainText } from "@arca/markdown/core";
import { createContext, Fragment, lazy, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ContextType, ReactNode } from "react";
import { Icon } from "../components/Icon";
import { PersonIdentityPanel } from "../components/PersonIdentityPanel";
import { SearchField } from "../components/SearchField";
import { CHANNEL_LABELS, PREDICATE_LABELS } from "../data/brain";
import type { DesktopData } from "../data/contract";
import { MeetingHandoffContext } from "../data/meetingHandoff";
import { isSelfWord } from "../data/meetingOwner";
import {
  buildSection, comparePromises, decisionHistory, earlierValues, entityName, hasMemory, isListed, isOverdue, isOwnersPromise, isPromisedToOwner, searchIndex, sortedDecisions, timezoneOffset,
} from "../data/memory";
import type { MemoryClaim, MemoryData, MemoryDay, MemoryEpisode, MemoryIndex, MemoryKind, MemoryPage, MemoryPromise, MemorySource, SectionRow } from "../data/memory";
import { prepareNoteMarkdown } from "../data/notes";
import type { NoteRow, NotesData, NotesSnapshot } from "../data/notes";
import { useMemoryIndex } from "../data/useMemoryIndex";
import { useNotes } from "../data/useNotes";
import { newNoteId } from "../data/myNotes";
import type { MyNoteRow } from "../data/myNotes";
import { useMyNotes } from "../data/useMyNotes";
import { MyNotePage, MyNotesList, NoteCapturePage } from "../components/notes/MyNotes";
import type { CaptureApi } from "../components/notes/QuickCapture";
import { CloudOffer } from "../components/CloudMemory";
import { ImportedGroup } from "../components/MemoryImport";
import type { ImportedDocument } from "../data/memoryImport";
import { locale } from "../strings/catalog";
import type { Language, StringKey } from "../strings/catalog";
import { dayLabel } from "../strings/format";
import { useLanguage } from "../strings/language";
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
/** Opens what an entry came from: the person's own note, a recording or a chat. Undefined when it cannot. */
const OpenSource = createContext<(source: { threadId: string | null; meetingId?: string | null; noteId?: string | null } | null | undefined) => (() => void) | undefined>(() => undefined);

function fill(template: string, values: Record<string, string>) {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => values[key] ?? whole);
}
/** "Dec 18", with the year when it is not this one. */
function day(ms: number, lang: Language) {
  const at = new Date(ms);
  return new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", ...(at.getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) }).format(at);
}
/** When a promise is due; null when nobody said. */
function dueLabel(p: MemoryPromise, lang: Language, t: (key: StringKey) => string) {
  const date = p.dueAt !== null ? day(p.dueAt, lang) : p.dueLocalDate ? dayLabel(p.dueLocalDate, lang) : null;
  if (!date) return null;
  return (isOverdue(p) ? `${t("memoryOverdue")} · ` : "") + fill(t("memoryDue"), { date });
}
const useOwnerName = () => useContext(MeetingHandoffContext)?.ownerName ?? null;
/** What a promise is to the person using Arca, and who else is in it: who owes it first when it is between two others. */
function sides(index: MemoryIndex, p: MemoryPromise, ownerName: string | null) {
  const mine = isOwnersPromise(index, p, ownerName);
  const forMe = !mine && isPromisedToOwner(index, p, ownerName);
  // A side nobody named is a topic, not someone.
  const others = [...(mine ? [] : [p.promisorId]), ...(forMe ? [] : [p.beneficiaryId])]
    .flatMap((id) => index.entries.filter((e) => e.id === id && e.kind !== "topic" && isListed(index, e, ownerName)));
  return { label: mine ? "memoryIOwe" as const : forMe ? "memoryOwedToMe" as const : null, others };
}
/** A promise's grey line: "I owe · Hana Kim · Due Dec 25". Hana's own page leaves her name out, unless it says who owes whom. */
function usePromiseLine(index: MemoryIndex) {
  const { t, lang } = useLanguage();
  const ownerName = useOwnerName();
  return (p: MemoryPromise, pageId?: string) => {
    const { label, others } = sides(index, p, ownerName);
    return [label && t(label), others.filter((e) => others.length > 1 || e.id !== pageId).map((e) => e.name).join(" → "), dueLabel(p, lang, t)].filter(Boolean).join(" · ");
  };
}
/** Notes are Markdown; a row says only their words. */
const plain = (markdown: string) => toPlainText(parse(markdown, { profile: "arca" }), "search");
function countLabel(count: number, t: (key: StringKey) => string) {
  return count === 1 ? t("memoryPromiseCountOne") : fill(t("memoryPromiseCount"), { count: String(count) });
}

export function MemoryWiki({ data, account, initialSegment = "people", initialPromiseId, initialPersonId, initialNoteId, onOpenChat, onOpenLibrary, chrome, newNote = 0, onNewNoteTaken }: {
  data: DesktopData; account?: string; initialSegment?: MemorySegment; initialPromiseId?: string; initialPersonId?: string; onOpenChat?: (threadId: string) => void;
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
  const { index, failed, refresh } = useMemoryIndex(memory);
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
  const banner = snap ? <NotesBanner snap={snap} offer={!selection} brainEmpty={brainEmpty} onConnect={connect} onDisconnect={disconnect} onNew={onNew} />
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
    : selection?.kind === "biography" ? <BiographyPage day={biography.days?.find((d) => d.key === selection.id)} index={index} snap={snap} onOpen={open} />
    : index && memory && selection ? <Detail key={`${selection.kind}:${selection.id}`} memory={memory} index={index} selection={selection} onOpen={open} onForgot={rescan} refreshIndex={refresh} />
    : <p className="memory-pick">{t("memoryPick")}</p>);
  const openSource: ContextType<typeof OpenSource> = (source) => {
    const { noteId, meetingId, threadId } = source ?? {};
    if (noteId && mineApi) return () => { setSegment("notes"); setQuery(""); setSelection({ kind: "mynote", id: noteId }); };
    if (meetingId && onOpenLibrary) return () => onOpenLibrary(meetingId);
    return threadId && onOpenChat ? () => onOpenChat(threadId) : undefined;
  };
  return <OpenSource.Provider value={openSource}><div className="swiftLib memory-lib" data-detail={selection ? "open" : undefined}>
    <aside className="swiftLib-list">
      {chrome}
      <MemoryControls query={query} setQuery={setQuery} segment={segment} searching={searching} onSegment={onSegment} mine={Boolean(mineApi)} />
      <nav className="memory-list" aria-label={searching ? t("memorySearch") : t(SEGMENTS.find((s) => s.id === segment)!.label)}>{list}</nav>
    </aside>
    <article className="swiftLib-detail memory-detail" aria-live="polite">
      {account && data.cloudMemory && <CloudOffer key={account} api={data.cloudMemory} account={account} />}
      {banner}
      {selection && <button type="button" className="memory-back" onClick={() => setSelection(null)}><Icon name="back" />{t("memoryBack")}</button>}
      {page}
    </article>
  </div></OpenSource.Provider>;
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

function Empty({ text }: { text: string }) {
  return <p className="memory-empty">{text}</p>;
}

function Group({ title, children }: { title?: string; children: ReactNode }) {
  return <section className="memory-group">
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
  const ownerName = useOwnerName();
  if (segment === "people" || segment === "projects") {
    const owner: SectionRow | undefined = segment === "people" && memory?.reviewPerson && index.ownerId
      ? { id: index.ownerId, name: ownerName || t("memoryMe"), kind: "person", lastAt: null, role: null, org: null, promiseCount: 0, overdue: false }
      : undefined;
    const { needsYou, rest } = buildSection(index, segment === "people" ? "person" : "project", memory?.reviewPerson ? null : ownerName);
    if (!owner && needsYou.length + rest.length + noteRows.length === 0) return <Empty text={t(segment === "people" ? "memoryEmptyPeople" : "memoryEmptyProjects")} />;
    return <>
      {owner && <Group><EntityRows rows={[owner]}
        selection={selection} onOpen={onOpen} /></Group>}
      {needsYou.length > 0 && <Group title={t("memoryNeedsYou")}><EntityRows rows={needsYou} selection={selection} onOpen={onOpen} /></Group>}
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

function NotesBanner({ snap, offer, brainEmpty, onConnect, onDisconnect, onNew }: {
  /** Nothing is open: the place to offer connecting a vault. */
  snap: NotesSnapshot; offer: boolean; brainEmpty: boolean; onConnect: (vaultId?: string) => void; onDisconnect: () => void; onNew?: () => void;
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
  if (!offer || (!first && !brainEmpty)) return bar;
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

function PromiseRows({ index, rows, selection, onOpen }: { index: MemoryIndex; rows: MemoryPromise[]; selection: Selection; onOpen: (s: Selection) => void }) {
  const line = usePromiseLine(index);
  return <>{rows.map((p) => <Row key={p.id} selected={selection?.kind === "promise" && selection.id === p.id} onClick={() => onOpen({ kind: "promise", id: p.id })}
    title={p.action} overdue={isOverdue(p)} detail={line(p)} />)}</>;
}

function SearchList({ index, query, notes, noteHits, imported = [], mine = [], snap, selection, onOpen }: {
  index: MemoryIndex; query: string; notes: MemoryClaim[]; noteHits: NoteRow[]; imported?: ImportedDocument[]; mine?: MyNoteRow[]; snap: NotesSnapshot | null; selection: Selection; onOpen: (s: Selection) => void;
}) {
  const { t, lang } = useLanguage();
  const groups = searchIndex(index, query, useOwnerName(), notes);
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

function Detail({ memory, index, selection, onOpen, onForgot, refreshIndex }: {
  memory: MemoryData; index: MemoryIndex; selection: NonNullable<Selection>; onOpen: (s: Selection) => void;
  /** A forget ran (either way): the notes list rescans so a removed mirror leaves it. */
  onForgot: () => void;
  refreshIndex: () => void;
}) {
  if (selection.kind === "writing") return <WritingPage memory={memory} id={selection.id} onForgot={onForgot} />;
  if (selection.kind === "promise") {
    const promise = index.promises.find((p) => p.id === selection.id);
    return promise ? <PromisePage index={index} promise={promise} onOpen={onOpen} /> : null;
  }
  if (selection.kind === "decision") {
    const decision = index.decisions.find((d) => d.id === selection.id);
    return decision ? <DecisionPage index={index} decision={decision} onOpen={onOpen} /> : null;
  }
  return <EntityPage memory={memory} index={index} id={selection.id} onOpen={onOpen} refreshIndex={refreshIndex} />;
}

/** One line on a page: what it says, a grey line about it, and a press when there is something to open. */
function PageRow({ title, detail, text, struck, overdue, onOpen }: {
  title: string; detail?: string; text?: string; struck?: boolean; overdue?: boolean; onOpen?: () => void;
}) {
  const body = <>
    <span className="memory-plain-title" data-struck={struck || undefined}>{title}</span>
    {detail && <span className="memory-row-detail" data-overdue={overdue || undefined}>{detail}</span>}
    {text && <span className="memory-plain-text">{text}</span>}
  </>;
  return <li>{onOpen ? <button type="button" className="memory-plain-row" onClick={onOpen}>{body}</button> : <div className="memory-plain-row">{body}</div>}</li>;
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return <section className="memory-section"><h3>{title}</h3><ul className="memory-plain">{children}</ul></section>;
}

const LINKED: [MemoryKind, StringKey][] = [["org", "memoryCompany"], ["person", "memoryPeople"], ["project", "memoryProjects"], ["topic", "memoryLinked"]];
/** Names that open their own page, a line for each kind, then what else is known in the same two columns. */
function Links({ entries, onOpen, children }: { entries: { id: string; kind: MemoryKind; name: string }[]; onOpen: (s: Selection) => void; children?: ReactNode }) {
  const { t } = useLanguage();
  const kinds = LINKED.map(([kind, label]) => ({ label, some: entries.filter((e) => e.kind === kind && !isSelfWord(e.name)) })).filter(({ some }) => some.length > 0);
  if (kinds.length === 0 && !children) return null;
  return <dl className="memory-facts">
    {kinds.map(({ label, some }) => <div key={label}><dt>{t(label)}</dt>
      <dd>{some.map((e) => <button key={e.id} type="button" className="memory-link" onClick={() => onOpen({ kind: "entity", id: e.id })}>{e.name}</button>)}</dd></div>)}
    {children}
  </dl>;
}

/** Where something was said: the words when they are kept, then the chat or recording and a way to open it.
 * `said` is what the page shows already, so it is not shown twice. */
function Source({ source, said }: { source: MemorySource | null | undefined; said: string }) {
  const { t, lang } = useLanguage();
  const open = useContext(OpenSource)(source);
  if (!source) return null;
  const from = source.title && !said.startsWith(source.title) ? source.title : CHANNEL_LABELS[source.channel][lang];
  return <div className="memory-source">
    {source.quote && source.quote !== said && <blockquote className="memory-quote">{source.before}<mark>{source.quote}</mark>{source.after}</blockquote>}
    <p className="memory-meta">{[from, day(source.occurredAt, lang)].join(" · ")}
      {open && <> <button type="button" className="memory-source-link" onClick={open}>{t(source.meetingId ? "memoryOpenRecording" : "memoryOpenSource")}</button></>}</p>
  </div>;
}

function WritingPage({ memory, id, onForgot }: { memory: MemoryData; id: string; onForgot: () => void }) {
  const { t } = useLanguage();
  const groups = useWritings(memory);
  // Once a forget starts the page stays, so a failed mirror cleanup can be retried here.
  const [kept, setKept] = useState<{ writing: MemoryClaim; inWritings: boolean } | null>(null);
  const listed = groups?.writings.find((c) => c.id === id) ?? groups?.highlights.find((c) => c.id === id);
  const writing = listed ?? kept?.writing;
  if (!writing) return null;
  const inWritings = listed ? groups!.writings.some((c) => c.id === id) : kept!.inWritings;
  return <div className="memory-page">
    {!inWritings && <p className="memory-meta">{t("memorySavedHighlights")}</p>}
    <p className="memory-writing">{writing.value}</p>
    <Source source={writing.evidence[0]} said={writing.value} />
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
      <button type="button" className="button danger" disabled={stage === "busy"} onClick={async () => {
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
      <button type="button" className="button" disabled={stage === "busy"} onClick={() => setStage("idle")}>{t("cancel")}</button>
    </div>
  </div>;
  return <div className="memory-forget-actions">
    <button type="button" className="button danger" onClick={() => setStage("confirm")}>{t("memoryForget")}</button>
    {(stage === "failed" || stage === "cleanupFailed") && <p className="memory-forget-note" role="alert">{t(stage === "failed" ? "memoryForgetFailed" : "memoryForgetCleanupFailed")}</p>}
  </div>;
}

/** Something that happened, opened where it is kept. A page about one day says the time, any other page the day. */
function EpisodeRow({ episode, onDay }: { episode: MemoryEpisode; onDay?: boolean }) {
  const { t, lang } = useLanguage();
  const what = episode.noteId ? t("memoryMyNote") : CHANNEL_LABELS[episode.channel][lang];
  const when = onDay ? new Intl.DateTimeFormat(locale[lang], { hour: "numeric", minute: "2-digit" }).format(new Date(episode.occurredAt)) : day(episode.occurredAt, lang);
  return <PageRow title={episode.title || (episode.meetingId ? t("meetingUntitled") : what)} detail={`${what} · ${when}`}
    text={episode.tldr ? plain(episode.tldr) : undefined} onOpen={useContext(OpenSource)(episode)} />;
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
  const at = new Date(`${key}T12:00:00Z`);
  return new Intl.DateTimeFormat(locale[lang], { weekday: "long", month: "long", day: "numeric", timeZone: "UTC",
    ...(at.getUTCFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) }).format(at);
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

function BiographyPage({ day, index, snap, onOpen }: {
  day: BiographyDay | undefined; index: MemoryIndex | null; snap: NotesSnapshot | null; onOpen: (s: Selection) => void;
}) {
  const { lang, t } = useLanguage();
  const line = usePromiseLine(index ?? EMPTY_INDEX);
  if (!day) return null;
  const { brain, notes } = day;
  const promises = brain?.promises.filter((p) => p.status !== "discarded") ?? [];
  return <div className="memory-page">
    <h2 className="memory-title">{dayTitle(day.key, lang)}</h2>
    {brain && <Links entries={brain.people.map((p) => ({ ...p, kind: "person" }))} onOpen={onOpen} />}
    {brain?.summary && <p className="memory-day-summary">{brain.summary}</p>}
    {brain && brain.episodes.length > 0 && <Section title={t("memoryHappened")}>{brain.episodes.map((e) => <EpisodeRow key={e.eventId} episode={e} onDay />)}</Section>}
    {brain && brain.decisions.length > 0 && <Section title={t("memoryDecisions")}>{brain.decisions.map((d) => <PageRow key={d.id} title={d.value} struck={d.replacedBy !== null}
      onOpen={index?.decisions.some((open) => open.id === d.id) ? () => onOpen({ kind: "decision", id: d.id }) : undefined} />)}</Section>}
    {promises.length > 0 && <Section title={t("memoryPromises")}>{promises.map((p) => <PageRow key={p.id} title={p.action} struck={p.status === "done"} detail={line(p)} overdue={isOverdue(p)}
      onOpen={index?.promises.some((open) => open.id === p.id) ? () => onOpen({ kind: "promise", id: p.id }) : undefined} />)}</Section>}
    {notes.length > 0 && <Section title={t("memoryNotes")}>{notes.map((n) => <PageRow key={n.id} title={dailyNoteTitle(n, t)}
      detail={n.source === "arca" ? t("memoryArcaMemories") : snap?.vault?.name ?? t("memoryVaultFallback")} onOpen={() => onOpen({ kind: "note", id: n.id })} />)}</Section>}
  </div>;
}

function PromisePage({ index, promise, onOpen }: { index: MemoryIndex; promise: MemoryPromise; onOpen: (s: Selection) => void }) {
  const { t, lang } = useLanguage();
  const { label, others } = sides(index, promise, useOwnerName());
  const due = dueLabel(promise, lang, t);
  const parts = [
    label && t(label),
    others.length > 0 && others.map((e, i) => <Fragment key={e.id}>{i > 0 && " → "}
      <button type="button" className="memory-inline-link" onClick={() => onOpen({ kind: "entity", id: e.id })}>{e.name}</button></Fragment>),
    due && <span data-overdue={isOverdue(promise) || undefined}>{due}</span>,
  ].filter(Boolean);
  return <div className="memory-page">
    <div className="memory-heading"><h2 className="memory-title">{promise.action}</h2>
      {parts.length > 0 && <p className="memory-meta">{parts.map((part, i) => <Fragment key={i}>{i > 0 && " · "}{part}</Fragment>)}</p>}</div>
    <Source source={promise.source} said={promise.action} />
  </div>;
}

function decidedBy(d: MemoryClaim, t: (key: StringKey) => string) {
  if (!d.decidedBy) return null;
  return isSelfWord(d.decidedBy) || d.decidedBy.toLowerCase() === "i" ? t("memoryDecidedByMe") : fill(t("memoryDecidedBy"), { name: d.decidedBy });
}

function DecisionPage({ index, decision, onOpen }: { index: MemoryIndex; decision: MemoryIndex["decisions"][number]; onOpen: (s: Selection) => void }) {
  const { t, lang } = useLanguage();
  const history = decisionHistory(index, decision);
  return <div className="memory-page">
    <div className="memory-heading"><h2 className="memory-title" data-struck={decision.replacedBy !== null || undefined}>{decision.value}</h2>
      <p className="memory-meta">{[day(decision.validFrom, lang), decidedBy(decision, t)].filter(Boolean).join(" · ")}</p></div>
    <Links entries={index.entries.filter((e) => e.id === decision.subjectId)} onOpen={onOpen} />
    {decision.why && <p className="memory-why">{fill(t("memoryWhy"), { why: decision.why })}</p>}
    {decision.replacedBy && <button type="button" className="memory-inline-link" onClick={() => onOpen({ kind: "decision", id: decision.replacedBy! })}>{t("memoryReplacedBy")}</button>}
    <Source source={decision.evidence[0]} said={decision.value} />
    {history.length > 1 && <Section title={t("memoryHistory")}>{history.map((d) => <PageRow key={d.id} title={d.value} struck={d.replacedBy !== null} detail={day(d.validFrom, lang)}
      onOpen={d.id === decision.id ? undefined : () => onOpen({ kind: "decision", id: d.id })} />)}</Section>}
  </div>;
}

/** Something Arca knows, what it was before, and where it was said (the words are in the tooltip). */
function Fact({ fact, earlier }: { fact: MemoryClaim; earlier: MemoryClaim[] }) {
  const { t, lang } = useLanguage();
  const source = fact.evidence.filter((e) => e.polarity !== "contradicts").at(-1);
  const open = useContext(OpenSource)(source);
  const from = source && `${CHANNEL_LABELS[source.channel][lang]} · ${day(source.occurredAt, lang)}`;
  return <div><dt>{PREDICATE_LABELS[fact.predicate][lang]}</dt><dd>{fact.value}
    {earlier.map((c) => <small key={c.id}>{fill(t("memoryUntil"), { value: c.value, date: day(c.validTo!, lang) })}</small>)}
    {source && <small title={source.quote || undefined}>{open ? <button type="button" onClick={open}>{from}</button> : from}</small>}
  </dd></div>;
}

const KIND_NAME: Partial<Record<MemoryKind, StringKey>> = { project: "noteKindProject", org: "memoryCompany" };
/** Not listed as facts: the page has a place of its own for each. */
const ELSEWHERE = new Set<string>(["decision", "note", "preference", "works_at", "works_on"]);

/** A person, a project, a company or a topic: who and what it belongs with, what is open, what happened. */
function EntityPage({ memory, index, id, onOpen, refreshIndex }: { memory: MemoryData; index: MemoryIndex; id: string; onOpen: (s: Selection) => void; refreshIndex: () => void }) {
  const { t, lang } = useLanguage();
  const line = usePromiseLine(index);
  const ownerName = useOwnerName();
  const [page, setPage] = useState<MemoryPage | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  // The index is read again when the Brain changed, and the page with it. What is on screen stays until then.
  useEffect(() => {
    let current = true;
    memory.memoryEntity(id).then((value) => { if (current) { setPage(value); setFailed(false); } }, () => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [memory, id, index, attempt]);
  const name = page?.entity.name ?? index.entries.find((e) => e.id === id)?.name;
  if (!page) return <div className="memory-page">
    {name && <h2 className="memory-title">{name}</h2>}
    {failed && <><p role="alert">{t("loadError")}</p><button type="button" className="button" onClick={() => setAttempt(attempt + 1)}>{t("tryAgain")}</button></>}
  </div>;
  const kind = KIND_NAME[page.entity.kind];
  const decisions = sortedDecisions({ ...index, decisions: index.decisions.filter((d) => d.subjectId === page.entity.id) });
  const facts = page.facts.filter((c) => !ELSEWHERE.has(c.predicate));
  const remembered = page.facts.filter((c) => c.predicate === "note" || c.predicate === "preference");
  const promises = (page.entity.kind === "project" ? index.promises.filter((p) => p.status === "open" && p.projectIds.includes(id)) : [...page.owedBy, ...page.owedTo])
    .sort((a, b) => comparePromises(a, b));
  const empty = [decisions, facts, remembered, promises, page.events, page.links].every((part) => part.length === 0);
  return <div className="memory-page">
    <div className="memory-heading"><h2 className="memory-title">{name}</h2>{kind && <p className="memory-meta">{t(kind)}</p>}</div>
    {page.entity.kind === "person" && memory.personIdentity && memory.reviewPerson &&
      <PersonIdentityPanel key={page.entity.id} id={page.entity.id} index={index} ownerName={ownerName}
        load={memory.personIdentity} review={memory.reviewPerson}
        onChanged={(next) => { refreshIndex(); if (next !== id) onOpen({ kind: "entity", id: next }); setAttempt((value) => value + 1); }} />}
    <Links entries={page.links} onOpen={onOpen}>{facts.length > 0 && facts.map((c) => <Fact key={c.id} fact={c} earlier={earlierValues(page, c)} />)}</Links>
    {promises.length > 0 && <Section title={t("memoryOpenPromises")}>{promises.map((p) => <PageRow key={p.id} title={p.action} detail={line(p, id)} overdue={isOverdue(p)}
      onOpen={() => onOpen({ kind: "promise", id: p.id })} />)}</Section>}
    {decisions.length > 0 && <Section title={t("memoryDecisions")}>{decisions.map((d) => <PageRow key={d.id} title={d.value} struck={d.replacedBy !== null} detail={day(d.validFrom, lang)}
      onOpen={() => onOpen({ kind: "decision", id: d.id })} />)}</Section>}
    {remembered.length > 0 && <Section title={t("memoryRemembered")}>{remembered.map((c) => <Remembered key={c.id} claim={c} />)}</Section>}
    {page.events.length > 0 && <Section title={t("memoryHappened")}>{page.events.map((e) => <EpisodeRow key={e.eventId} episode={e} />)}</Section>}
    {empty && <p className="memory-meta">{t("memoryEmptyPage")}</p>}
  </div>;
}

function Remembered({ claim }: { claim: MemoryClaim }) {
  const { lang } = useLanguage();
  const source = claim.evidence[0];
  return <PageRow title={claim.value} detail={[source && CHANNEL_LABELS[source.channel][lang], day(source?.occurredAt ?? claim.validFrom, lang)].filter(Boolean).join(" · ")}
    onOpen={useContext(OpenSource)(source)} />;
}
