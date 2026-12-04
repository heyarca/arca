import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { DragEvent, KeyboardEvent as ReactKeyboardEvent } from "react";
import { useRegisterCommands } from "../data/commandPalette";
import type { ChatProject, ChatThread, ThreadAction, ThreadSearchHit } from "../data/contract";
import { useDraftThreads } from "../data/sidebarDrafts";
import { setSidebarPrefs, toggleProjectCollapsed, useSidebarPrefs } from "../data/sidebarPrefs";
import { groupThreads, isBriefingThread, isMainThread, isSystem, planReorder, sectionOrder, visibleThreads } from "../data/threadSections";
import { isWorking, nextWake, threadStatus } from "../data/threadStatus";
import type { ThreadStatus } from "../data/threadStatus";
import type { ChatThreadList, useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { Icon } from "./Icon";
import { IconPicker, ProjectGlyph } from "./ProjectIcon";
import { ProjectMenu, ThreadMenu } from "./ThreadMenus";
import type { Menu, RowState, UndoLabel } from "./ThreadMenus";
import "../styles/thread-list.css";

export { isBriefingThread, isMainThread } from "../data/threadSections";

// The T3 Code-style thread sidebar under Chat. The engine reports each thread's shell state (project,
// provider, model, status, pending request, latest run, read/settle/snooze state, lineage); every field
// is read defensively, so a thread without them still renders as a plain Arca chat on this Mac.
type ThreadExtras = { project?: unknown; projectName?: unknown; device?: unknown };
type Chat = ReturnType<typeof useChat>;

const text = (value: unknown): string | null => {
  if (typeof value === "string") return value.trim() || null;
  if (value && typeof value === "object") {
    const named = (value as { name?: unknown; title?: unknown; label?: unknown });
    return text(named.name ?? named.title ?? named.label);
  }
  return null;
};

// The engine reports a project id; ids that only name the scratch project are not a project to show.
function projectLabel(id: string | null) {
  if (!id || /scratch|default|^[0-9a-f-]{20,}$/i.test(id)) return null;
  return id.split(/[/\\]/).filter(Boolean).at(-1) ?? null;
}

export type OrderOptions = { collapsed?: readonly string[]; now?: number; pinnedProjects?: ReadonlySet<string>; only?: string | null };

/** Thread ids in the order the sidebar shows them (⌘1-9, ⇧⌘[ / ⇧⌘]); rows of a collapsed or filtered-out project are not in it. */
export function threadOrder(threads: ChatThreadList, projectIds: string[] = [], options: OrderOptions = {}): string[] {
  if (!Array.isArray(threads)) return [];
  const groups = groupThreads(threads, projectIds, options.now, options.pinnedProjects);
  for (const id of groups.projects.keys()) {
    if (options.collapsed?.includes(id) || (options.only && options.only !== id)) groups.projects.set(id, []);
  }
  if (options.only) groups.scratch = [];
  return sectionOrder(groups);
}

export { groupThreads } from "../data/threadSections";

function relative(iso: string, lang: string) {
  const ms = Date.now() - new Date(iso).getTime();
  if (!Number.isFinite(ms)) return null;
  const format = new Intl.RelativeTimeFormat(lang, { numeric: "auto", style: "narrow" });
  const minutes = Math.round(ms / 60000);
  if (minutes < 1) return format.format(0, "second");
  if (minutes < 60) return format.format(-minutes, "minute");
  const hours = Math.round(minutes / 60);
  if (hours < 24) return format.format(-hours, "hour");
  return format.format(-Math.round(hours / 24), "day");
}

/** Message hits from the engine search for a query of at least 2 characters, debounced. */
function useMessageSearch(search: Chat["searchMessages"], query: string) {
  const [hits, setHits] = useState<{ query: string; hits: ThreadSearchHit[] } | null>(null);
  const needle = query.trim();
  useEffect(() => {
    if (!search || needle.length < 2) return;
    let current = true;
    const timer = setTimeout(() => {
      search(needle).then((found) => { if (current) setHits({ query: needle, hits: found }); },
        () => { if (current) setHits({ query: needle, hits: [] }); });
    }, 250);
    return () => { current = false; clearTimeout(timer); };
  }, [search, needle]);
  if (!search || needle.length < 2) return { hits: new Map<string, string>(), searching: false };
  return {
    hits: new Map((hits?.query === needle ? hits.hits : []).map((hit) => [hit.threadId, hit.snippet])),
    searching: hits?.query !== needle,
  };
}

const STATUS_KEY = {
  approval: "threadStatusApproval", input: "threadStatusInput", working: "threadStatusWorking", connecting: "threadStatusConnecting",
  failed: "threadStatusFailed", plan: "threadStatusPlan", completed: "threadStatusCompleted",
} as const satisfies Record<ThreadStatus, string>;

type Undo = { id: number; thread: string; label: UndoLabel; inverse: ThreadAction };
type Drag = { id: string; group: string };
type Drop = { id: string; edge: "before" | "after" };
type ReorderGroup = { group: string; kind: "pin" | "active"; rows: ChatThread[] };

export function ThreadList({ chat, active, onOpen }: {
  chat: Chat; active: boolean; onOpen: (id: string | null) => void;
}) {
  const { lang, t } = useLanguage();
  const prefs = useSidebarPrefs();
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [archiving, setArchiving] = useState<{ id: string; count: number | null } | null>(null);
  const [showArchived, setShowArchived] = useState(false);
  const [undo, setUndo] = useState<Undo | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const only = prefs.onlyProject;
  const setOnly = useCallback((id: string | null) => setSidebarPrefs({ onlyProject: id }), []);
  const undoId = useRef(0);
  const searchInput = useRef<HTMLInputElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const { manage, loadThreads } = chat;
  const threads = Array.isArray(chat.threads) ? chat.threads : [];

  // A snoozed thread leaves its shelf exactly when its time passes.
  const wake = Array.isArray(chat.threads) ? nextWake(chat.threads, now) : null;
  useEffect(() => {
    if (wake === null) return;
    const timer = setTimeout(() => setNow(Date.now()), Math.min(Math.max(wake - Date.now() + 250, 0), 2 ** 31 - 1));
    return () => clearTimeout(timer);
  }, [wake]);

  const act = (thread: ChatThread, action: ThreadAction, inverse?: { label: UndoLabel; inverse: ThreadAction }) => {
    void manage?.(thread.id, action).then((ok) => {
      if (!ok || !inverse) return;
      setUndo({ id: ++undoId.current, thread: thread.id, label: inverse.label, inverse: inverse.inverse });
    });
  };
  const runUndo = () => {
    if (!undo) return;
    const { thread, inverse } = undo;
    setUndo(null);
    void manage?.(thread, inverse).then(() => loadThreads());
  };
  // The toast lives 5 seconds; ⌘Z inside it undoes (never while typing in a field).
  useEffect(() => {
    if (!undo) return;
    const timer = setTimeout(() => setUndo(null), 5000);
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || event.shiftKey || event.altKey || event.key.toLowerCase() !== "z") return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, select, [contenteditable=true]")) return;
      event.preventDefault();
      runUndo();
    };
    window.addEventListener("keydown", onKey);
    return () => { clearTimeout(timer); window.removeEventListener("keydown", onKey); };
  }, [undo]);

  const archive = async (thread: ChatThread) => {
    // An unreadable thread is asked about too; a wrong "nothing runs" would lose work.
    const count = await chat.runsToCancel(thread.id).catch(() => null);
    if (count !== 0) setArchiving({ id: thread.id, count });
    else act(thread, { action: "archive" }, { label: "undoArchive", inverse: { action: "unarchive" } });
  };
  const turnIntoProject = (thread: ChatThread) => {
    void chat.projectFromThread?.(thread.id).then((made) => {
      if (made) chat.newChatIn(made.id);
    }, () => undefined);
  };
  const rowState: RowState = { menu, setMenu, renaming, setRenaming, confirming, setConfirming, archiving, setArchiving, act, archive: (thread) => void archive(thread), turnIntoProject };

  // ⇧⌘S settles the open chat, ⇧⌘C copies its reference (the PR link, else its id), ⇧⌘P pins its project (T3).
  const open = chat.selectedId ? threads.find((thread) => thread.id === chat.selectedId) : undefined;
  useEffect(() => {
    if (!active || !open) return;
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || !event.shiftKey || event.altKey || event.repeat || event.isComposing) return;
      if (event.target instanceof HTMLElement && event.target.closest("input, textarea, [contenteditable=true], .xterm")) return;
      const key = event.key.toLowerCase();
      if (key === "s" && chat.manage && !isSystem(open)) {
        event.preventDefault();
        const runId = open.latestRun?.id;
        act(open, open.settledOverride === "settled" ? { action: "unsettle" }
          : { action: "settle", ...(runId && /^[\w.:-]{1,128}$/.test(runId) ? { expectedRunId: runId } : {}) },
          open.settledOverride === "settled" ? undefined : { label: "undoSettle", inverse: { action: "unsettle", restoreUnsettledAt: open.unsettledAt ?? null } });
      } else if (key === "c") {
        event.preventDefault();
        void navigator.clipboard?.writeText(open.pullRequest?.url ?? open.id).catch(() => undefined);
      } else if (key === "p" && open.projectId && chat.updateProject) {
        const project = chat.projects.find((p) => p.id === open.projectId);
        if (!project) return;
        event.preventDefault();
        void chat.updateProject(project.id, { pinned: !project.pinned });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, open, chat.projects, chat.manage, chat.updateProject]);
  useEffect(() => { if (searching) searchInput.current?.focus(); }, [searching]);
  // Chat search opens from its button and ⌘K; ⌘F is left to find text in the page (T3: chat.find).
  useRegisterCommands("threads", active ? [{ id: "search-chats", label: t("searchChats"),
    run: () => { setSearching(true); searchInput.current?.focus(); } }] : []);

  const messageSearch = useMessageSearch(chat.searchMessages, query);
  const projectIds = chat.projects.map(({ id }) => id);
  const pinnedProjects = useMemo(() => new Set(chat.projects.filter((p) => p.pinned).map(({ id }) => id)), [chat.projects]);
  const projectTitles = new Map(chat.projects.map((project) => [project.id, project.title]));
  const needle = query.trim().toLocaleLowerCase(lang);
  const byId = new Map(visibleThreads(threads.filter((thread) => !thread.archived)).map((thread) => [thread.id, thread]));
  const shown = [...byId.values()].filter((thread) => {
    if (only && thread.projectId !== only && !isSystem(thread) && !thread.pinned) return false;
    if (!needle) return true;
    if (messageSearch.hits.has(thread.id)) return true;
    const extra = thread as ChatThread & ThreadExtras;
    const projectTitle = thread.projectId ? projectTitles.get(thread.projectId) : undefined;
    return [thread.title || t("newChat"), projectTitle ?? text(extra.project) ?? text(extra.projectName) ?? "", thread.branch ?? ""]
      .some((value) => value.toLocaleLowerCase(lang).includes(needle));
  });
  const groups = groupThreads(shown, projectIds, now, pinnedProjects);
  const order = threadOrder(chat.threads, projectIds, { collapsed: prefs.collapsedProjects, now, pinnedProjects, only });
  const archived = Array.isArray(chat.archived) ? visibleThreads(chat.archived) : [];

  // Screen readers hear a thread's status change (T3 announces approvals, questions, failures and results).
  const [announcement, setAnnouncement] = useState("");
  const lastStatus = useRef(new Map<string, ThreadStatus | null>());
  useEffect(() => {
    const seen = lastStatus.current;
    const loud = new Set<ThreadStatus>(["approval", "input", "failed", "plan", "completed"]);
    for (const thread of threads) {
      const status = threadStatus(thread);
      if (seen.has(thread.id) && seen.get(thread.id) !== status && status && loud.has(status)) {
        setAnnouncement(t("threadStatusAnnounce").replace("{title}", thread.title || t("newChat")).replace("{status}", t(STATUS_KEY[status])));
      }
      seen.set(thread.id, status);
    }
  }, [chat.threads]);

  // Drag reordering inside Pinned and inside one project's active rows; ⌥↑/⌥↓ does the same from the keyboard.
  const [drag, setDrag] = useState<Drag | null>(null);
  const [drop, setDrop] = useState<Drop | null>(null);
  const groupsByName = new Map<string, ReorderGroup>([
    ["pinned", { group: "pinned", kind: "pin", rows: groups.pinned }],
    ...groups.projectOrder.map((id): [string, ReorderGroup] => [`p:${id}`, { group: `p:${id}`, kind: "active", rows: groups.projects.get(id) ?? [] }]),
    ["p:", { group: "p:", kind: "active", rows: groups.scratch }],
  ]);
  const move = (group: ReorderGroup, from: string, to: string, edge: "before" | "after") => {
    const keyOf = group.kind === "pin" ? (row: ChatThread) => row.pinOrderKey : (row: ChatThread) => row.activeOrderKey;
    const writes = planReorder(group.rows, from, to, edge, keyOf);
    void (async () => {
      for (const { id, orderKey } of writes) await manage?.(id, { action: group.kind === "pin" ? "pin_reorder" : "active_reorder", orderKey });
    })();
  };
  const reorder = needle || !manage ? undefined : {
    drag, drop, group: (name: string) => groupsByName.get(name),
    start: (id: string, group: string) => setDrag({ id, group }),
    over: (id: string, edge: "before" | "after") => setDrop({ id, edge }),
    end: () => { setDrag(null); setDrop(null); },
    drop_: (group: string) => {
      const target = groupsByName.get(group);
      if (drag && drop && target && drag.group === group) move(target, drag.id, drop.id, drop.edge);
      setDrag(null); setDrop(null);
    },
    key: (group: string, id: string, step: -1 | 1) => {
      const target = groupsByName.get(group);
      const at = target?.rows.findIndex((row) => row.id === id) ?? -1;
      const neighbour = target?.rows[at + step];
      if (target && neighbour) move(target, id, neighbour.id, step < 0 ? "before" : "after");
    },
  };

  // ↑/↓ walk the visible rows and group headers; F2 renames the focused row.
  const onListKey = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    if (target.closest("input, textarea, [role=menu]")) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (event.altKey) return;
      const items = [...(scroller.current?.querySelectorAll<HTMLElement>("[data-nav]") ?? [])];
      const at = items.indexOf(document.activeElement as HTMLElement);
      if (at < 0 && !(target === scroller.current)) return;
      event.preventDefault();
      items[Math.max(0, Math.min(items.length - 1, at + (event.key === "ArrowDown" ? 1 : -1)))]?.focus();
    }
  };
  const groupProps: GroupProps = { chat, order, active, onOpen, lang, rowState, snippets: messageSearch.hits, reorder, now };
  const removedProjects = Array.isArray(chat.archivedProjects) ? chat.archivedProjects : [];
  const empty = shown.length === 0 && chat.projects.length === 0;
  const toggleSearch = () => { setSearching(true); searchInput.current?.focus(); };
  const projectAdd = useProjectAdd(chat, onOpen);
  const hasMain = groups.system.some(isMainThread);
  const historyOpen = prefs.historyOpen || Boolean(needle);
  const history = groups.snoozed.length + groups.settled.length > 0 || chat.listArchivedProjects || chat.listArchived;
  return (
    <section className="thread-list" aria-label={t("recentChats")}>
      {!needle && !only && !hasMain && <button type="button" className="thread-row thread-main-start" data-nav data-main aria-label={t("mainChat")}
        onClick={() => { onOpen(null); chat.startMain(); }}>
        <span className="thread-avatar" aria-hidden="true"><ArcaPet size="nav" /></span>
        <span className="thread-stack"><span className="thread-title">{t("mainChat")}</span>
          <span className="thread-meta">{t("mainChatStart")}</span></span>
      </button>}
      {groups.system.length > 0 && <section className="thread-group thread-system" aria-label={t("systemChats")}>
        <ol className="thread-rows">{groups.system.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} />)}</ol>
      </section>}
      <header className="thread-list-header">
        <h2>{t("threads")}</h2>
        <button type="button" className="icon-button subtle" aria-label={t("searchChats")} title={t("searchChats")} onClick={toggleSearch}><Icon name="search" /></button>
        {projectAdd.buttons}
        <button type="button" className="icon-button subtle" aria-label={t("newChat")} title={`${t("newChat")} ${t("newChatShortcut")}`}
          onClick={() => { setQuery(""); onOpen(null); }}><Icon name="plus" /></button>
      </header>
      {searching && <div className="thread-search-field"><input ref={searchInput} type="search" className="thread-search" aria-label={t("searchChatsPlaceholder")}
        placeholder={t("searchChatsPlaceholder")} value={query} onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => { if (event.key === "Escape") { setSearching(false); setQuery(""); } }} />
        <button type="button" className="thread-search-clear" aria-label={t("closeSearch")} onClick={() => { setSearching(false); setQuery(""); }}><Icon name="close" /></button>
      </div>}
      {only && <button type="button" className="thread-filter-chip" onClick={() => setOnly(null)} title={t("projectFilterClear")} aria-label={t("projectFilterClear")}>
        {projectTitles.get(only) ?? ""}<Icon name="close" /></button>}
      {projectAdd.form}
      <div className="thread-scroll" ref={scroller} onKeyDown={onListKey}>
      {groups.pinned.length > 0 && <section className="thread-group thread-pinned" aria-label={t("pinnedThread")}>
        <ol className="thread-rows">{groups.pinned.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} group="pinned" />)}</ol>
      </section>}
      {groups.working.length > 0 && <section className="thread-group" aria-label={t("sectionWorking")}>
        <div className="thread-group-head"><span className="thread-group-title">{t("sectionWorking")}</span></div>
        <ol className="thread-rows">{groups.working.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} />)}</ol>
      </section>}
      {searching && messageSearch.searching && <p className="thread-note" role="status">{t("searchMessagesHint")}</p>}
      {chat.actionFailed && <p className="thread-note" role="alert">{t("threadActionError")}</p>}
      {chat.keptWorktree && <div className="thread-note" role="status"><p>{t("worktreeKept").replace("{path}", chat.keptWorktree)}</p>
        <button className="button" type="button" onClick={chat.dismissKeptWorktree}>{t("closeSheet")}</button></div>}
      {chat.threads === null ? <p className="thread-note" role="status">{t("loading")}</p>
        : chat.threads === "error" ? <div className="thread-note" role="alert"><p>{t("loadError")}</p>
          <button className="button" type="button" onClick={chat.reloadThreads}>{t("tryAgain")}</button></div>
          : empty ? <p className="thread-note">{t(query ? "noChatMatches" : "emptyChats")}</p>
            : <ThreadGroups {...groupProps} groups={groups} collapsed={prefs.collapsedProjects} only={only} setOnly={setOnly} />}
      {history && <section className="thread-history" aria-label={t("history")}>
      <button type="button" className="thread-history-toggle" aria-expanded={historyOpen} data-nav
        onClick={() => setSidebarPrefs({ historyOpen: !prefs.historyOpen })}><Icon name="chevron" />{t("history")}</button>
      {historyOpen && <>
      {groups.snoozed.length > 0 && <Shelf name="snoozed" title={t("sectionSnoozed")} open={prefs.snoozedOpen} count={groups.snoozed.length}
        toggle={() => setSidebarPrefs({ snoozedOpen: !prefs.snoozedOpen })}>
        {groups.snoozed.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} />)}</Shelf>}
      {groups.settled.length > 0 && <Shelf name="settled" title={t("sectionSettled")} open={prefs.settledOpen || Boolean(needle)} count={groups.settled.length}
        toggle={() => setSidebarPrefs({ settledOpen: !prefs.settledOpen })}>
        {groups.settled.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} />)}</Shelf>}
      {chat.listArchivedProjects && !needle && <RemovedProjects chat={chat} projects={removedProjects} />}
      {chat.listArchived && !needle && <section className="thread-archived" aria-label={t("archivedChats")}>
        <button type="button" className="thread-archived-toggle" aria-expanded={showArchived}
          onClick={() => { if (!showArchived) void chat.loadArchived(); setShowArchived(!showArchived); }}>
          <Icon name="chevron" />{t("archivedChats")}
        </button>
        {showArchived && (chat.archived === null ? <p className="thread-note" role="status">{t("loading")}</p>
          : chat.archived === "error" ? <p className="thread-note" role="alert">{t("loadError")}</p>
            : archived.length === 0 ? <p className="thread-note">{t("archivedEmpty")}</p>
              : <ol className="thread-rows">{archived.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} archived />)}</ol>)}
      </section>}
      </>}
      </section>}
      </div>
      {undo && <div className="thread-toast" role="status" key={undo.id}>
        <span>{t(undo.label)}</span>
        <button type="button" onClick={runUndo}>{t("undo")}<kbd aria-hidden="true">{t("undoShortcut")}</kbd></button>
      </div>}
      <p className="visually-hidden" aria-live="polite">{announcement}</p>
      {menu && <ThreadMenu chat={chat} menu={menu} rowState={rowState} />}
    </section>
  );
}

type Reorder = {
  drag: Drag | null; drop: Drop | null; group: (name: string) => ReorderGroup | undefined;
  start: (id: string, group: string) => void; over: (id: string, edge: "before" | "after") => void; end: () => void;
  drop_: (group: string) => void; key: (group: string, id: string, step: -1 | 1) => void;
};
type GroupProps = { chat: Chat; order: string[]; active: boolean; onOpen: (id: string | null) => void; lang: string; rowState: RowState; snippets: Map<string, string>; reorder?: Reorder; now: number };

/** A folded section below the projects (Snoozed, Settled). */
function Shelf({ name, title, open, count, toggle, children }: { name: string; title: string; open: boolean; count: number; toggle: () => void; children: React.ReactNode }) {
  return <section className="thread-archived" aria-label={title} data-shelf={name}>
    <button type="button" className="thread-archived-toggle" aria-expanded={open} data-nav onClick={toggle}>
      <Icon name="chevron" />{title}<span className="thread-count">{count}</span>
    </button>
    {open && <ol className="thread-rows">{children}</ol>}
  </section>;
}

/** The add-project buttons for the Threads header and, when the host can, the clone and new-repository forms below it. */
function useProjectAdd(chat: Chat, onOpen: (id: string | null) => void) {
  const { t } = useLanguage();
  const [form, setForm] = useState<"clone" | "new" | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [value, setValue] = useState("");
  const [failed, setFailed] = useState(false);
  const more = chat.cloneProject || chat.createProject;
  const submit = async () => {
    const input = value.trim();
    if (!input || !form) return;
    setFailed(false);
    try {
      const made = form === "clone" ? await chat.cloneProject!(input) : await chat.createProject!(input);
      if (made) { setForm(null); setValue(""); chat.newChatIn(made.id); onOpen(null); }
    } catch { setFailed(true); }
  };
  return {
    buttons: <>
      {more && <button type="button" className="icon-button subtle" aria-label={t("addProjectMore")} title={t("addProjectMore")} aria-haspopup="menu"
        onClick={(event) => { const box = event.currentTarget.getBoundingClientRect(); setMenu({ id: "add", x: box.left, y: box.bottom + 4 }); }}><Icon name="more" /></button>}
      <button type="button" className="icon-button subtle" aria-label={t(chat.addProject ? "addProject" : "addProjectUnavailable")}
        title={t(chat.addProject ? "addProject" : "addProjectUnavailable")} disabled={!chat.addProject}
        onClick={() => { void chat.addProject?.().then((p) => { if (p) onOpen(null); }); }}><Icon name="folderAdd" /></button>
    </>,
    form: <>
    {menu && <AddMenu menu={menu} close={() => setMenu(null)} items={[
      chat.cloneProject && { key: "projectClone" as const, run: () => { setValue(""); setForm("clone"); } },
      chat.createProject && { key: "projectNewRepo" as const, run: () => { setValue(""); setForm("new"); } },
    ]} />}
    {form && <form className="thread-confirm" aria-label={t(form === "clone" ? "projectClone" : "projectNewRepo")} onSubmit={(event) => { event.preventDefault(); void submit(); }}>
      <input className="thread-rename" autoFocus value={value} maxLength={form === "clone" ? 512 : 200} spellCheck={false}
        aria-label={t(form === "clone" ? "projectCloneUrl" : "projectNewName")} placeholder={t(form === "clone" ? "projectCloneUrl" : "projectNewName")}
        onChange={(event) => setValue(event.target.value)} onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); setForm(null); } }} />
      {failed && <p role="alert">{t("projectAddFailed")}</p>}
      <div>
        <button type="button" className="button" onClick={() => setForm(null)}>{t("cancel")}</button>
        <button type="submit" className="button primary" disabled={!value.trim()}>{t(form === "clone" ? "projectCloneGo" : "projectNewGo")}</button>
      </div>
    </form>}
  </>,
  };
}

function AddMenu({ menu, close, items }: { menu: Menu; close: () => void; items: ({ key: "projectClone" | "projectNewRepo"; run: () => void } | undefined | false | 0)[] }) {
  const { t } = useLanguage();
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const onPointer = (event: PointerEvent) => { if (!ref.current?.contains(event.target as Node)) close(); };
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); close(); } };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("pointerdown", onPointer); window.removeEventListener("keydown", onKey); };
  }, [close]);
  return <div ref={ref} className="thread-menu" role="menu" aria-label={t("addProjectMore")} style={{ top: menu.y, left: Math.min(menu.x, window.innerWidth - 220) }}>
    {items.flatMap((item) => item ? [item] : []).map((item) =>
      <button key={item.key} type="button" role="menuitem" onClick={() => { close(); item.run(); }}>{t(item.key)}</button>)}
  </div>;
}

/** Projects taken off the list, with a way back. */
function RemovedProjects({ chat, projects }: { chat: Chat; projects: ChatProject[] }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  return <section className="thread-archived" aria-label={t("projectsRemoved")}>
    <button type="button" className="thread-archived-toggle" aria-expanded={open} data-nav
      onClick={() => { if (!open) void chat.loadArchivedProjects(); setOpen(!open); }}><Icon name="chevron" />{t("projectsRemoved")}</button>
    {open && (chat.archivedProjects === null ? <p className="thread-note" role="status">{t("loading")}</p>
      : projects.length === 0 ? <p className="thread-note">{t("projectsRemovedEmpty")}</p>
        : <ul className="thread-rows">{projects.map((project) => <li key={project.id} className="project-removed">
          <span className="thread-group-title" title={project.workspaceRoot}>{project.title}</span>
          <button type="button" className="button" onClick={() => void chat.updateProject?.(project.id, { restore: true })}>{t("projectRestore")}</button>
        </li>)}</ul>)}
  </section>;
}

function ThreadGroups({ groups: grouped, collapsed, only, setOnly, ...props }: GroupProps & {
  groups: ReturnType<typeof groupThreads>; collapsed: readonly string[]; only: string | null; setOnly: (id: string | null) => void;
}) {
  const { chat } = props;
  const { t } = useLanguage();
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [iconFor, setIconFor] = useState<string | null>(null);
  const manageable = Boolean(chat.renameProject || chat.removeProject || chat.moveProject || chat.revealProject || chat.updateProject);
  const byId = new Map(chat.projects.map(project => [project.id, project]));
  const groups = [
    ...grouped.projectOrder.flatMap(id => {
      const project = byId.get(id);
      return project ? [{ id: project.id, title: project.title, path: project.workspaceRoot, rows: grouped.projects.get(id) ?? [], project }] : [];
    }),
    ...(only ? [] : [{ id: null, title: t("projectScratch"), path: "", rows: grouped.scratch, project: undefined as ChatProject | undefined }]),
  ].filter((g) => !only || g.id === only);
  return <div className="thread-groups">
    {groups.map((g) => {
      const chosen = chat.target.projectId === g.id;
      const folded = g.id !== null && collapsed.includes(g.id);
      const label = (key: "projectCollapse" | "projectExpand") => t(key).replace("{project}", g.title);
      return <section key={g.id ?? "scratch"} className="thread-group" aria-label={g.title}>
        <div className="thread-group-head" data-current={chosen || undefined} data-pinned={g.project?.pinned || undefined}
          onContextMenu={(event) => { if (!g.id || !manageable) return; event.preventDefault(); setMenu({ id: g.id, x: event.clientX, y: event.clientY }); }}>
          {g.id && <button type="button" className="thread-group-fold" data-nav aria-expanded={!folded} aria-label={label(folded ? "projectExpand" : "projectCollapse")}
            title={label(folded ? "projectExpand" : "projectCollapse")} onClick={() => toggleProjectCollapsed(g.id!, !folded)}
            onKeyDown={(event) => {
              if (event.key === "ArrowLeft" && !folded) { event.preventDefault(); toggleProjectCollapsed(g.id!, true); }
              if (event.key === "ArrowRight" && folded) { event.preventDefault(); toggleProjectCollapsed(g.id!, false); }
            }}><Icon name="chevron" /></button>}
          <ProjectGlyph icon={g.project?.projectIcon} />
          {g.id && renaming === g.id ? <RenameField title={g.title}
            onDone={(next) => { setRenaming(null); if (next && next !== g.title) void chat.renameProject?.(g.id!, next); }} />
            : <span className="thread-group-title" title={g.path || undefined}
              onDoubleClick={() => { if (g.id && chat.renameProject) setRenaming(g.id); }}>{g.title}</span>}
          {g.project?.pinned && <Icon name="pin" />}
          {g.id && manageable && <button type="button" className="icon-button subtle project-more" aria-label={t("projectActions").replace("{project}", g.title)}
            title={t("projectActions").replace("{project}", g.title)} aria-haspopup="menu"
            onClick={(event) => { const box = event.currentTarget.getBoundingClientRect(); setMenu({ id: g.id!, x: box.left, y: box.bottom + 4 }); }}><Icon name="more" /></button>}
          <button type="button" className="icon-button subtle" aria-label={t("newChatInProject").replace("{project}", g.title)}
            title={t("newChatInProject").replace("{project}", g.title)} onClick={() => { chat.newChatIn(g.id); props.onOpen(null); }}><Icon name="plus" /></button>
        </div>
        {g.id && iconFor === g.id && <IconPicker current={g.project?.projectIcon} onClose={() => setIconFor(null)}
          onApply={(icon) => { setIconFor(null); void chat.updateProject?.(g.id!, { projectIcon: icon }); }}
          onReset={() => { setIconFor(null); void chat.updateProject?.(g.id!, { clearIcon: true }); }} />}
        {g.id && removing === g.id && <div className="thread-confirm" role="alertdialog" aria-label={t("projectRemove")}>
          <p>{t("projectRemoveConfirm").replace("{project}", g.title)}</p>
          <div>
            <button type="button" className="button" onClick={() => setRemoving(null)}>{t("cancel")}</button>
            <button type="button" className="button danger" autoFocus onClick={() => { setRemoving(null); void chat.removeProject?.(g.id!); }}>{t("projectRemove")}</button>
          </div>
        </div>}
        {g.rows.length > 0 && !folded && <ol className="thread-rows">{g.rows.map((thread) => <ThreadRow key={thread.id} {...props} thread={thread} grouped group={`p:${g.id ?? ""}`} />)}</ol>}
      </section>;
    })}
    {menu && <ProjectMenu chat={chat} menu={menu} close={setMenu} onRename={(id) => setRenaming(id)} onRemove={(id) => setRemoving(id)}
      onIcon={(id) => setIconFor(id)} onFilter={(id) => setOnly(id)} />}
  </div>;
}

function ThreadRow({ thread, chat, order, active, onOpen, lang, grouped, rowState, snippets, reorder, now, group, archived = false }: GroupProps & {
  thread: ChatThread; grouped: boolean; archived?: boolean; group?: string;
}) {
  const { t } = useLanguage();
  const hasDraft = useDraftThreads().has(thread.id);
  const [fileOver, setFileOver] = useState(false);
  const extra = thread as ChatThread & ThreadExtras;
  const main = isMainThread(thread);
  const project = grouped ? null : text(extra.project) ?? text(extra.projectName) ?? thread.projectTitle ?? projectLabel(thread.projectId ?? null);
  const status = threadStatus(thread);
  const running = isWorking(thread);
  const index = archived ? -1 : order.indexOf(thread.id);
  const title = main && !thread.title.trim() ? t("mainControl")
    : isBriefingThread(thread) && !thread.title.trim() ? t("briefingChatTitle")
      : thread.title || t("newChat");
  const when = relative(text(thread.lastActivity) ?? thread.updatedAt, lang);
  const snippet = snippets.get(thread.id);
  const wakes = thread.snoozedUntil && Date.parse(thread.snoozedUntil) > now ? new Date(thread.snoozedUntil).toLocaleString(lang, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) : null;
  const rest = [text(extra.device) ?? t("threadOnMac"), text(thread.model) ?? text(thread.provider), status === "working" || status === "connecting" ? null : when];
  const meta = snippet ?? (wakes ? t("snoozeUntil").replace("{time}", wakes) : rest.filter(Boolean).join(" · "));
  // The reserved Briefings thread is read-only: the daemon rejects its management.
  const manageable = Boolean(chat.manage) && !isSystem(thread);
  const openMenu = (x: number, y: number) => { if (manageable) rowState.setMenu({ id: thread.id, x, y }); };
  const draggable = Boolean(reorder && group && manageable && !archived && reorder.group(group));
  const dropEdge = reorder?.drop?.id === thread.id && reorder.drag?.group === group ? reorder.drop.edge : undefined;
  const badge = thread.pullRequest ? t("threadPR").replace("{n}", String(thread.pullRequest.number)) : null;
  const where = thread.branch ? `${thread.worktreePath ? `${t("threadWorktree")} · ` : ""}${thread.branch}` : null;
  if (rowState.renaming === thread.id) return <li><RenameField title={thread.title}
    onDone={(next) => { rowState.setRenaming(null); if (next && next !== thread.title) void chat.manage?.(thread.id, { action: "rename", title: next }); }} /></li>;
  const drag = draggable && reorder && group ? { reorder, group } : null;
  // Files dragged from Finder onto a row open that chat and attach them to its composer.
  const hasFiles = (event: DragEvent) => event.dataTransfer.types.includes("Files");
  const fileDrop = Boolean(chat.attachFiles) && !archived && !isBriefingThread(thread);
  const onDragOver = (event: DragEvent<HTMLLIElement>) => {
    if (fileDrop && hasFiles(event)) { event.preventDefault(); setFileOver(true); return; }
    const dragging = drag?.reorder.drag;
    if (!drag || !dragging || dragging.group !== group || dragging.id === thread.id) return;
    event.preventDefault();
    const box = event.currentTarget.getBoundingClientRect();
    drag.reorder.over(thread.id, event.clientY < box.top + box.height / 2 ? "before" : "after");
  };
  return <li data-drop={dropEdge} data-dragging={reorder?.drag?.id === thread.id || undefined} data-file-over={fileOver || undefined}
    onDragLeave={() => setFileOver(false)}
    draggable={drag ? true : undefined}
    onDragStart={(event) => { if (!drag) return; event.dataTransfer.effectAllowed = "move"; event.dataTransfer.setData("text/plain", thread.id); drag.reorder.start(thread.id, drag.group); }}
    onDragOver={onDragOver} onDrop={(event) => {
      if (fileDrop && hasFiles(event)) { event.preventDefault(); setFileOver(false); const files = [...event.dataTransfer.files]; onOpen(thread.id); if (files.length) chat.attachFiles!(thread.id, files); return; }
      if (drag) { event.preventDefault(); drag.reorder.drop_(drag.group); } }} onDragEnd={() => reorder?.end()}>
    <button type="button" className="thread-row" data-nav aria-current={active && chat.selectedId === thread.id ? "true" : undefined}
      aria-label={title} aria-describedby={status ? `status-${thread.id}` : undefined} onClick={() => onOpen(thread.id)}
      data-main={main || undefined} data-running={running || undefined} data-status={status ?? undefined} data-archived={archived || undefined} data-briefing={isBriefingThread(thread) || undefined}
      aria-haspopup={manageable ? "menu" : undefined}
      onContextMenu={(event) => { if (!manageable) return; event.preventDefault(); openMenu(event.clientX, event.clientY); }}
      onKeyDown={(event: ReactKeyboardEvent<HTMLButtonElement>) => {
        if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) {
          event.preventDefault();
          const box = event.currentTarget.getBoundingClientRect();
          openMenu(box.left + 24, box.bottom);
        } else if (event.key === "F2" && manageable) {
          event.preventDefault();
          rowState.setRenaming(thread.id);
        } else if (event.altKey && (event.key === "ArrowUp" || event.key === "ArrowDown") && drag) {
          event.preventDefault();
          drag.reorder.key(drag.group, thread.id, event.key === "ArrowUp" ? -1 : 1);
        }
      }}>
      <span className="thread-avatar" aria-hidden="true" data-letter={project && !main ? true : undefined}>
        {main || !project ? <ArcaPet size="nav" /> : project.slice(0, 1).toUpperCase()}
        {status && <span className="thread-live" data-status={status} />}
      </span>
      <span className="thread-stack">
        {/* Rows under a project heading don't repeat it; only the main chat, pins, loose rows and PR badges carry a label. */}
        {(main || thread.pinned || !grouped || badge) && <span className="thread-project">{main ? t("mainChat") : thread.pinned ? <><Icon name="pin" />{t("pinnedThread")}</> : project ?? (grouped ? null : t("product"))}
          {badge && <span className="thread-badge">{badge}</span>}</span>}
        <span className="thread-title" onDoubleClick={(event) => { if (!manageable) return; event.preventDefault(); rowState.setRenaming(thread.id); }}>{title}</span>
        <span className="thread-meta" data-snippet={snippet ? true : undefined}>
          {status && <span className="thread-status" id={`status-${thread.id}`} data-status={status}>{t(STATUS_KEY[status])}</span>}
          {status && meta ? " · " : ""}{meta}
          {hasDraft && (status || meta) ? " · " : ""}{hasDraft && <span className="thread-draft">{t("threadDraft")}</span>}
        </span>
        {where && <span className="thread-where" title={thread.worktreePath ?? undefined}>{where}</span>}
      </span>
      {index >= 0 && index < 9 && <kbd className="thread-kbd" aria-hidden="true">{t("threadShortcut").replace("{n}", String(index + 1))}</kbd>}
    </button>
    {rowState.confirming === thread.id && <div className="thread-confirm" role="alertdialog" aria-label={t("threadDelete")}>
      <p>{t("threadDeleteConfirm").replace("{title}", title)}</p>
      <div>
        <button type="button" className="button" onClick={() => rowState.setConfirming(null)}>{t("cancel")}</button>
        <button type="button" className="button danger" autoFocus onClick={() => { rowState.setConfirming(null); void chat.remove(thread.id); }}>{t("threadDelete")}</button>
      </div>
    </div>}
    {rowState.archiving?.id === thread.id && <div className="thread-confirm" role="alertdialog" aria-label={t("threadArchive")}>
      <p>{(rowState.archiving.count === null ? t("threadArchiveConfirmUnknown") : t("threadArchiveConfirm").replace("{count}", String(rowState.archiving.count))).replace("{title}", title)}</p>
      <div>
        <button type="button" className="button" onClick={() => rowState.setArchiving(null)}>{t("cancel")}</button>
        <button type="button" className="button danger" autoFocus onClick={() => {
          rowState.setArchiving(null);
          rowState.act(thread, { action: "archive" }, { label: "undoArchive", inverse: { action: "unarchive" } });
        }}>{t("threadArchiveAnyway")}</button>
      </div>
    </div>}
  </li>;
}

function RenameField({ title, onDone }: { title: string; onDone: (title: string | null) => void }) {
  const { t } = useLanguage();
  const done = useRef(false);
  const finish = (value: string | null) => { if (done.current) return; done.current = true; onDone(value?.trim() || null); };
  return <input className="thread-rename" aria-label={t("threadRenameLabel")} defaultValue={title} autoFocus maxLength={80}
    onFocus={(event) => event.currentTarget.select()}
    onKeyDown={(event) => {
      if (event.nativeEvent.isComposing) return;
      if (event.key === "Enter") { event.preventDefault(); finish(event.currentTarget.value); }
      if (event.key === "Escape") { event.preventDefault(); finish(null); }
    }}
    onBlur={(event) => finish(event.currentTarget.value)} />;
}
