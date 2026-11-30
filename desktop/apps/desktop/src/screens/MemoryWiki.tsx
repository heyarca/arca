import { useEffect, useMemo, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import { Icon } from "../components/Icon";
import type { BrainPerson, DesktopData } from "../data/contract";
import type { MeetingRow } from "../data/localMeetings";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Memory } from "./local/Memory";
import type { MemoryNode, MemoryViewData } from "./local/Memory";
import "../styles/memory-wiki.css";

// Memory as a wiki: one page per person, project, decision and fact Arca remembers. Pages come
// from the device memory graph (nodes + their links) and the cloud people list; the graph view is
// the existing Memory screen. Nothing is invented: a missing source leaves its group out.
type Person = Awaited<ReturnType<DesktopData["peoplePage"]>>["people"][number];
type Page =
  | { id: string; group: Group; title: string; kind: "node"; node: MemoryNode }
  | { id: string; group: "people"; title: string; kind: "person"; person: Person }
  | { id: string; group: "people"; title: string; kind: "brainPerson"; person: BrainPerson };
type Group = "people" | "projects" | "decisions" | "notes";

const GROUPS: { id: Group; label: StringKey }[] = [
  { id: "people", label: "memoryWikiPeople" },
  { id: "projects", label: "memoryWikiProjects" },
  { id: "decisions", label: "memoryWikiDecisions" },
  { id: "notes", label: "memoryWikiNotes" },
];

function groupOf(node: MemoryNode): Group | null {
  switch (node.kind) {
    case "user": return "people";
    case "project": return "projects";
    case "insight": return "decisions";
    case "fact": case "preference": return "notes";
    default: return null;
  }
}

function fill(template: string, values: Record<string, string>) {
  return template.replace(/\{(\w+)\}/g, (whole, key: string) => values[key] ?? whole);
}

export function MemoryWiki({ data, memory, initialView = "pages", onOpenLibrary }: {
  data: DesktopData; memory?: MemoryViewData | null; initialView?: "pages" | "graph";
  onOpenLibrary?: (recordingId: string | null) => void;
}) {
  const { lang, t } = useLanguage();
  const [view, setView] = useState(initialView);
  const [people, setPeople] = useState<Person[]>([]);
  const [brainPeople, setBrainPeople] = useState<BrainPerson[]>([]);
  useEffect(() => {
    let current = true;
    if (!data.brainPeople) return;
    void Promise.resolve().then(() => data.brainPeople!()).then(
      (rows) => { if (current) setBrainPeople(rows); },
      (error: unknown) => { console.warn("Arca memory: people could not be read", error); },
    );
    return () => { current = false; };
  }, [data]);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    void Promise.resolve().then(() => data.peoplePage(null, 0)).then(
      (page) => { if (current) setPeople(page.people); },
      () => { if (current) setPeople([]); },
    );
    return () => { current = false; };
  }, [data]);
  const pages = useMemo<Page[]>(() => {
    const fromNodes = (memory?.nodes ?? []).flatMap((node): Page[] => {
      const group = groupOf(node);
      return group ? [{ id: `node:${node.id}`, group, title: node.label, kind: "node", node }] : [];
    });
    const fromPeople = people.map((person): Page => ({ id: `person:${person.id}`, group: "people", title: person.name, kind: "person", person }));
    const cloudNames = new Set(people.map(({ name }) => name.trim().toLowerCase()));
    const fromBrain = brainPeople.filter(({ name }) => !cloudNames.has(name.trim().toLowerCase()))
      .map((person): Page => ({ id: `brain:${person.id}`, group: "people", title: person.name, kind: "brainPerson", person }));
    return [...fromPeople, ...fromBrain, ...fromNodes];
  }, [memory, people, brainPeople]);
  const needle = query.trim().toLocaleLowerCase(lang);
  const visible = needle ? pages.filter((page) => [page.title, page.kind === "node" ? page.node.text ?? "" : page.kind === "person" ? page.person.company ?? "" : ""]
    .some((value) => value.toLocaleLowerCase(lang).includes(needle))) : pages;
  const selected = pages.find(({ id }) => id === selectedId) ?? visible[0] ?? null;
  // With local recordings there is always somewhere to start, so a missing graph is an empty memory.
  const unavailable = !memory && people.length === 0 && brainPeople.length === 0 && !data.localMeetings;
  return (
    <div className="memory-wiki">
      <header className="memory-wiki-header">
        <h1>{t("memory")}</h1>
        <div className="segmented" role="radiogroup" aria-label={t("memoryWikiView")}>
          {(["pages", "graph"] as const).map((option) => <button key={option} type="button" role="radio" aria-checked={view === option}
            onClick={() => setView(option)}>{t(option === "pages" ? "memoryWikiPages" : "memoryWikiGraph")}</button>)}
        </div>
      </header>
      {view === "pages" && (data.localMeetings || onOpenLibrary) && <RecentRecordings data={data} onOpen={onOpenLibrary} />}
      {view === "graph" ? <div className="memory-wiki-graph"><Memory data={memory} /></div>
        : unavailable ? <WikiEmpty title={t("memoryWikiUnavailable")} />
          : pages.length === 0 ? <WikiEmpty title={t("memoryWikiEmpty")} detail={t("memoryWikiEmptyDetail")} />
            : <div className="memory-wiki-body">
              <nav className="memory-wiki-index" aria-label={t("memoryWikiPages")}>
                <label className="memory-wiki-search"><Icon name="search" />
                  <input type="search" value={query} onChange={(event) => setQuery(event.target.value)}
                    placeholder={t("memoryWikiSearch")} aria-label={t("memoryWikiSearch")} /></label>
                {visible.length === 0 ? <p className="memory-wiki-note">{t("memoryWikiNoMatches")}</p>
                  : GROUPS.map(({ id, label }) => {
                    const items = visible.filter((page) => page.group === id);
                    if (items.length === 0) return null;
                    return <section key={id} className="memory-wiki-group">
                      <h2>{t(label)} <span>{items.length}</span></h2>
                      <ul>{items.map((page) => <li key={page.id}>
                        <button type="button" className="memory-wiki-link" aria-current={selected?.id === page.id || undefined}
                          onClick={() => setSelectedId(page.id)}>{page.title}</button>
                      </li>)}</ul>
                    </section>;
                  })}
              </nav>
              <article className="memory-wiki-page" aria-live="polite">
                {selected ? <WikiPage page={selected} pages={pages} memory={memory} onOpen={setSelectedId} lang={lang} />
                  : <p className="memory-wiki-note">{t("memoryWikiPick")}</p>}
              </article>
            </div>}
    </div>
  );
}

function WikiPage({ page, pages, memory, onOpen, lang }: {
  page: Page; pages: Page[]; memory?: MemoryViewData | null; onOpen: (id: string) => void; lang: "ko" | "en";
}) {
  const { t } = useLanguage();
  const group = GROUPS.find(({ id }) => id === page.group)!;
  if (page.kind === "brainPerson") {
    return <>
      <p className="memory-wiki-eyebrow">{t(group.label)}</p>
      <h2 className="memory-wiki-title">{page.person.name}</h2>
      <p className="memory-wiki-meta">{page.person.openPromises > 0 ? fill(t("connectOpenPromises"), { count: String(page.person.openPromises) }) : t("memoryWikiFromMeetings")}</p>
    </>;
  }
  if (page.kind === "person") {
    const { person } = page;
    const facts = [person.role, person.company].filter(Boolean).join(" · ");
    return <>
      <p className="memory-wiki-eyebrow">{t(group.label)}</p>
      <h2 className="memory-wiki-title">{person.name}</h2>
      {facts && <p className="memory-wiki-text">{facts}</p>}
      <dl className="memory-wiki-facts">
        {person.encounterCount > 0 && <div><dt>{fill(t("memoryWikiMet"), { count: String(person.encounterCount) })}</dt></div>}
        {person.lastMetAt && <div><dt>{fill(t("memoryWikiLastMet"), { date: dateAndTime(person.lastMetAt, lang) })}</dt></div>}
      </dl>
    </>;
  }
  const { node } = page;
  const ids = new Set((memory?.edges ?? []).flatMap((edge) => edge.a === node.id ? [edge.b] : edge.b === node.id ? [edge.a] : []));
  const linked = pages.filter((other) => other.kind === "node" && ids.has(other.node.id));
  const body = node.text && node.text.trim() !== node.label.trim() ? node.text : null;
  return <>
    <p className="memory-wiki-eyebrow">{t(group.label)}</p>
    <h2 className="memory-wiki-title">{node.label}</h2>
    {body && <p className="memory-wiki-text">{body}</p>}
    <p className="memory-wiki-meta">{fill(t("memoryWikiRemembered"), { date: dateAndTime(node.createdAt, lang) })}</p>
    {linked.length > 0 && <section className="memory-wiki-linked">
      <h3>{t("memoryWikiLinked")}</h3>
      <ul>{linked.map((other) => <li key={other.id}><button type="button" className="memory-wiki-chip" onClick={() => onOpen(other.id)}>{other.title}</button></li>)}</ul>
    </section>}
  </>;
}

/// The three newest recordings on this Mac; "See all" opens Library with its search (and, without
/// local recordings, the synced meetings Library reads from the GitHub relay).
function RecentRecordings({ data, onOpen }: { data: DesktopData; onOpen?: (recordingId: string | null) => void }) {
  const { lang, t } = useLanguage();
  const [rows, setRows] = useState<MeetingRow[] | null>(null);
  useEffect(() => {
    let current = true;
    if (!data.localMeetings) return;
    void Promise.resolve().then(() => data.localMeetings!.list()).then(
      (index) => { if (current) setRows(index.meetings.slice(0, 3)); },
      (error: unknown) => { console.warn("Arca memory: recordings could not be read", error); if (current) setRows([]); },
    );
    return () => { current = false; };
  }, [data]);
  return <section className="memory-recent" aria-label={t("memoryRecentRecordings")}>
    <div className="memory-recent-head">
      <h2>{t("memoryRecentRecordings")}</h2>
      {onOpen && <button type="button" className="text-button" onClick={() => onOpen(null)}>{t("memorySeeAll")}</button>}
    </div>
    {!data.localMeetings ? <p className="memory-wiki-note">{t("memoryRecordingsInLibrary")}</p>
      : rows === null ? <p className="memory-wiki-note" role="status">{t("loading")}</p>
      : rows.length === 0 ? <p className="memory-wiki-note">{t("memoryNoRecordings")}</p>
        : <ul className="memory-recent-list">{rows.map((row) => <li key={row.id}>
          <button type="button" className="memory-recent-card" disabled={!onOpen} onClick={() => onOpen?.(row.id)}>
            <strong>{row.title || t("meetingUntitled")}</strong>
            {row.tldr && <span className="memory-recent-tldr">{row.tldr}</span>}
            <small>{dateAndTime(new Date(row.createdAt).toISOString(), lang)}</small>
          </button>
        </li>)}</ul>}
  </section>;
}

function WikiEmpty({ title, detail }: { title: string; detail?: string }) {
  return <div className="memory-wiki-empty"><ArcaPet size="empty" /><h2>{title}</h2>{detail && <p>{detail}</p>}</div>;
}
