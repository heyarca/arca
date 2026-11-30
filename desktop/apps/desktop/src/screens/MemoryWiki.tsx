import { useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import { PREDICATE_LABELS } from "../data/brain";
import type { DesktopData } from "../data/contract";
import {
  buildSection, decisionHistory, entityName, hasMemory, isOverdue, liveBrain, promiseGroups, searchIndex, sortedDecisions,
} from "../data/memory";
import type { MemoryClaim, MemoryData, MemoryDecision, MemoryIndex, MemoryPage, MemoryPromise, MemorySource, SectionRow } from "../data/memory";
import { locale } from "../strings/catalog";
import type { Language, StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { Dossier } from "./Dossier";
import "../styles/memory-wiki.css";

// Memory: one searchable wiki over the local Brain, two panes like Notes and
// Mail. The list follows the segment (People, Projects, Promises, Decisions)
// with the "Needs you" group pinned on top; typing in search swaps it for
// results grouped across every section. The right pane is the selected page.
// Orgs and topics have pages but no segment: they open from links and search.

export type MemorySegment = "people" | "projects" | "promises" | "decisions";
type Selection = { kind: "entity" | "promise" | "decision"; id: string } | null;

const SEGMENTS: { id: MemorySegment; label: StringKey }[] = [
  { id: "people", label: "memoryPeople" },
  { id: "projects", label: "memoryProjects" },
  { id: "promises", label: "memoryPromises" },
  { id: "decisions", label: "memoryDecisions" },
];
const EMPTY: Record<MemorySegment, StringKey> = {
  people: "memoryEmptyPeople", projects: "memoryEmptyProjects", promises: "memoryEmptyPromises", decisions: "memoryEmptyDecisions",
};
const REFRESH_MS = 3000;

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

/** The live index, re-read every few seconds so new chat memory appears without a reload. */
function useMemoryIndex(memory: MemoryData | null) {
  const [state, setState] = useState<{ index: MemoryIndex | null; failed: boolean }>({ index: null, failed: false });
  useEffect(() => {
    if (!memory) return;
    let current = true;
    const read = () => memory.memoryIndex().then(
      (index) => { if (current) setState({ index, failed: false }); },
      () => { if (current) setState((prev) => ({ index: prev.index, failed: prev.index === null })); },
    );
    void read();
    const timer = setInterval(() => { void read(); }, REFRESH_MS);
    return () => { current = false; clearInterval(timer); };
  }, [memory]);
  return state;
}

export function MemoryWiki({ data, initialSegment = "people", onOpenChat }: {
  data: DesktopData; initialSegment?: MemorySegment; onOpenChat?: (threadId: string) => void;
}) {
  const { t } = useLanguage();
  const memory = hasMemory(data) ? data : null;
  const { index, failed } = useMemoryIndex(memory);
  const [segment, setSegment] = useState<MemorySegment>(initialSegment);
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState<Selection>(null);
  const [notes, setNotes] = useState<MemoryClaim[]>([]);
  const searching = query.trim() !== "";
  useEffect(() => {
    if (!memory || !searching) { setNotes([]); return; }
    let current = true;
    const timer = setTimeout(() => {
      memory.memorySearch(query.trim()).then((r) => { if (current) setNotes(r.claims); }, () => { if (current) setNotes([]); });
    }, 150);
    return () => { current = false; clearTimeout(timer); };
  }, [memory, query, searching]);
  const open = (next: Selection) => setSelection(next);
  const unavailable = !memory || (failed && !index);
  return (
    <div className="memory" data-detail={selection ? "open" : undefined}>
      <header className="memory-top">
        <h1 className="visually-hidden">{t("memory")}</h1>
        <label className="memory-search"><Icon name="search" />
          <input type="search" value={query} onChange={(event) => setQuery(event.target.value)}
            placeholder={t("memorySearch")} aria-label={t("memorySearch")} /></label>
        <div className="memory-segments" role="tablist" aria-label={t("memorySegments")} data-hidden={searching || undefined}>
          {SEGMENTS.map(({ id, label }) => <button key={id} type="button" role="tab" aria-selected={!searching && segment === id}
            onClick={() => { setSegment(id); setQuery(""); setSelection(null); }}>{t(label)}</button>)}
        </div>
      </header>
      <div className="memory-panes">
        <nav className="memory-list" aria-label={searching ? t("memorySearch") : t(SEGMENTS.find((s) => s.id === segment)!.label)}>
          {unavailable ? <Empty text={t("memoryUnavailable")} /> : !index ? null : searching
            ? <SearchList index={index} query={query} notes={notes} selection={selection} onOpen={open} />
            : <SegmentList index={index} segment={segment} selection={selection} onOpen={open} />}
        </nav>
        <article className="memory-detail" aria-live="polite">
          {selection && <button type="button" className="memory-back" onClick={() => setSelection(null)}><Icon name="back" />{t("memoryBack")}</button>}
          {index && memory && selection ? <Detail key={`${selection.kind}:${selection.id}`} memory={memory} index={index} selection={selection} onOpen={open} onOpenChat={onOpenChat} />
            : <p className="memory-pick">{t("memoryPick")}</p>}
        </article>
      </div>
    </div>
  );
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

function SegmentList({ index, segment, selection, onOpen }: { index: MemoryIndex; segment: MemorySegment; selection: Selection; onOpen: (s: Selection) => void }) {
  const { t, lang } = useLanguage();
  if (segment === "people" || segment === "projects") {
    const { needsYou, rest } = buildSection(index, segment === "people" ? "person" : "project");
    if (needsYou.length + rest.length === 0) return <Empty text={t(EMPTY[segment])} />;
    return <>
      {needsYou.length > 0 && <Group title={t("memoryNeedsYou")} accent><EntityRows rows={needsYou} selection={selection} onOpen={onOpen} /></Group>}
      {rest.length > 0 && <Group title={needsYou.length > 0 ? t(segment === "people" ? "memoryEveryoneElse" : "memoryOtherProjects") : undefined}>
        <EntityRows rows={rest} selection={selection} onOpen={onOpen} /></Group>}
    </>;
  }
  if (segment === "promises") {
    const { iOwe, owedToMe } = promiseGroups(index);
    if (iOwe.length + owedToMe.length === 0) return <Empty text={t(EMPTY.promises)} />;
    return <>
      {iOwe.length > 0 && <Group title={t("memoryIOwe")}><PromiseRows index={index} rows={iOwe} selection={selection} onOpen={onOpen} /></Group>}
      {owedToMe.length > 0 && <Group title={t("memoryOwedToMe")}><PromiseRows index={index} rows={owedToMe} selection={selection} onOpen={onOpen} /></Group>}
    </>;
  }
  const decisions = sortedDecisions(index);
  if (decisions.length === 0) return <Empty text={t(EMPTY.decisions)} />;
  return <Group>{decisions.map((d) => <Row key={d.id} selected={selection?.kind === "decision" && selection.id === d.id}
    onClick={() => onOpen({ kind: "decision", id: d.id })} title={d.value} detail={day(d.validFrom, lang)} struck={d.replacedBy !== null} />)}</Group>;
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

function SearchList({ index, query, notes, selection, onOpen }: { index: MemoryIndex; query: string; notes: MemoryClaim[]; selection: Selection; onOpen: (s: Selection) => void }) {
  const { t, lang } = useLanguage();
  const groups = searchIndex(index, query, notes);
  const row = (e: SectionRow | MemoryIndex["entries"][number]) => ({ ...e, promiseCount: 0, overdue: false });
  const total = groups.people.length + groups.projects.length + groups.others.length + groups.promises.length + groups.decisions.length + groups.notes.length;
  if (total === 0) return <Empty text={t("memoryNoMatches")} />;
  return <>
    {groups.people.length > 0 && <Group title={t("memoryPeople")}><EntityRows rows={groups.people.map(row)} selection={selection} onOpen={onOpen} /></Group>}
    {groups.projects.length > 0 && <Group title={t("memoryProjects")}><EntityRows rows={groups.projects.map(row)} selection={selection} onOpen={onOpen} /></Group>}
    {groups.promises.length > 0 && <Group title={t("memoryPromises")}><PromiseRows index={index} rows={groups.promises} selection={selection} onOpen={onOpen} /></Group>}
    {groups.decisions.length > 0 && <Group title={t("memoryDecisions")}>{groups.decisions.map((d) => <Row key={d.id}
      selected={selection?.kind === "decision" && selection.id === d.id} onClick={() => onOpen({ kind: "decision", id: d.id })}
      title={d.value} detail={day(d.validFrom, lang)} struck={d.replacedBy !== null} />)}</Group>}
    {groups.notes.length > 0 && <Group title={t("memoryRemembered")}>{groups.notes.map((c) => <Row key={c.id}
      selected={selection?.kind === "entity" && selection.id === c.subjectId} onClick={() => onOpen({ kind: "entity", id: c.subjectId })}
      title={c.value} detail={entityName(index, c.subjectId) ?? t("memoryMe")} />)}</Group>}
    {groups.others.length > 0 && <Group title={t("memoryOthers")}><EntityRows rows={groups.others.map(row)} selection={selection} onOpen={onOpen} /></Group>}
  </>;
}

function Detail({ memory, index, selection, onOpen, onOpenChat }: {
  memory: MemoryData; index: MemoryIndex; selection: NonNullable<Selection>; onOpen: (s: Selection) => void; onOpenChat?: (threadId: string) => void;
}) {
  const brain = useMemo(() => liveBrain(memory), [memory]);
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
      onOpenEntity={(id) => onOpen({ kind: "entity", id })} onOpenThread={onOpenChat} /></div>;
  }
  return <EntityPage memory={memory} index={index} id={selection.id} onOpen={onOpen} onOpenChat={onOpenChat} />;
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

function EntityPage({ memory, index, id, onOpen, onOpenChat }: { memory: MemoryData; index: MemoryIndex; id: string; onOpen: (s: Selection) => void; onOpenChat?: (threadId: string) => void }) {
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
    {page.events.length > 0 && <section className="memory-section"><h3>{t("memoryRecent")}</h3>
      <ul className="memory-plain">{page.events.map((e) => <li key={e.eventId}>
        <button type="button" className="memory-plain-row" disabled={!e.threadId || !onOpenChat} onClick={() => { if (e.threadId) onOpenChat?.(e.threadId); }}>
          <span>{e.title || t("memoryOpenSource")}</span><span className="memory-row-detail">{day(e.occurredAt, lang)}</span></button></li>)}</ul></section>}
    {others.length > 0 && <section className="memory-section"><h3>{t("memoryLinked")}</h3>
      <ul className="memory-chips">{others.map((l) => <li key={l.id}><button type="button" className="memory-chip" onClick={() => onOpen({ kind: "entity", id: l.id })}>{l.name}</button></li>)}</ul></section>}
  </div>;
}
