import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DragEvent, KeyboardEvent as ReactKeyboardEvent, RefObject } from "react";
import { ScheduleIndicator } from "./ScheduleIndicator";
import { useRegisterCommands } from "../data/commandPalette";
import type { ChatProject, ChatThread, ThreadAction, ThreadSearchHit } from "../data/contract";
import { useDraftThreads } from "../data/sidebarDrafts";
import { prefersReducedMotion } from "../data/motion";
import { setSidebarPrefs, useSidebarPrefs } from "../data/sidebarPrefs";
import { modelDisplay } from "../data/modelNames";
import { diffTotals, shortAgo } from "../data/threadCards";
import { groupThreads, isBriefingThread, isBuiltIn, isMainThread, planReorder, projectOrder, sectionOrder, timestamp, visibleThreads } from "../data/threadSections";
import { isWorking, nextWake, threadStatus } from "../data/threadStatus";
import type { ThreadStatus } from "../data/threadStatus";
import type { ChatThreadList, useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import { IconPicker, ProjectBadge, useProjectLogo } from "./ProjectIcon";
import { SearchField } from "./SearchField";
import { ProjectMenu, ThreadMenu, useMenu } from "./ThreadMenus";
import type { Menu, RowState, UndoLabel } from "./ThreadMenus";
import "../styles/thread-list.css";

export { isBriefingThread, isMainThread } from "../data/threadSections";

// The threads in the sidebar: two quiet lines each, what it is and where it stands, waiting and working
// ones first. Everything else about a thread is in its tooltip. The engine reports each thread's shell
// state (project, provider, model, status, pending request, latest run, read/settle/snooze state,
// lineage, changes); every field is read defensively, so a thread without them still renders.
type ThreadExtras = { project?: unknown; projectName?: unknown };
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

export type OrderOptions = { now?: number; only?: string | null };

/** Thread ids in the order the sidebar shows them (⌘1-9, ⇧⌘[ / ⇧⌘]); with a project filter, only that project's cards. */
export function threadOrder(threads: ChatThreadList, projectIds: string[] = [], options: OrderOptions = {}): string[] {
  if (!Array.isArray(threads)) return [];
  const groups = groupThreads(threads, options.now);
  const only = options.only && projectIds.includes(options.only) ? options.only : null;
  if (only) groups.cards = groups.cards.filter((thread) => thread.projectId === only);
  return sectionOrder(groups);
}

export { groupThreads } from "../data/threadSections";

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

export const STATUS_KEY = {
  approval: "threadStatusApproval", input: "threadStatusInput", working: "threadStatusWorking", connecting: "threadStatusConnecting",
  failed: "threadStatusFailed", plan: "threadStatusPlan", completed: "threadStatusCompleted",
} as const satisfies Record<ThreadStatus, string>;

type Undo = { id: number; thread: string; label: UndoLabel; inverse: ThreadAction };
type Drag = { id: string; group: string };
type Drop = { id: string; edge: "before" | "after" };
type ReorderGroup = { group: string; rows: ChatThread[] };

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
  // A filter on a project that is gone (removed elsewhere) reads as no filter.
  const only = prefs.onlyProject && chat.projects.some(({ id }) => id === prefs.onlyProject) ? prefs.onlyProject : null;
  const setOnly = useCallback((id: string | null) => setSidebarPrefs({ onlyProject: id }), []);
  const undoId = useRef(0);
  const searchInput = useRef<HTMLInputElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const { manage, loadThreads } = chat;
  const threads = Array.isArray(chat.threads) ? chat.threads : [];

  // A snoozed thread leaves its shelf exactly when its time passes; ages and "Waiting 7m" tick once a minute.
  const wake = Array.isArray(chat.threads) ? nextWake(chat.threads, now) : null;
  useEffect(() => {
    if (wake === null) return;
    const timer = setTimeout(() => setNow(Date.now()), Math.min(Math.max(wake - Date.now() + 250, 0), 2 ** 31 - 1));
    return () => clearTimeout(timer);
  }, [wake]);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(timer);
  }, []);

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
  const current = chat.selectedId ? threads.find((thread) => thread.id === chat.selectedId) : undefined;
  useEffect(() => {
    if (!active || !current) return;
    const onKey = (event: KeyboardEvent) => {
      if (!event.metaKey || !event.shiftKey || event.altKey || event.repeat || event.isComposing) return;
      if (event.target instanceof HTMLElement && event.target.closest("input, textarea, [contenteditable=true], .xterm")) return;
      const key = event.key.toLowerCase();
      if (key === "s" && chat.manage && !isBuiltIn(current)) {
        event.preventDefault();
        const runId = current.latestRun?.id;
        act(current, current.settledOverride === "settled" ? { action: "unsettle" }
          : { action: "settle", ...(runId && /^[\w.:-]{1,128}$/.test(runId) ? { expectedRunId: runId } : {}) },
          current.settledOverride === "settled" ? undefined : { label: "undoSettle", inverse: { action: "unsettle", restoreUnsettledAt: current.unsettledAt ?? null } });
      } else if (key === "c") {
        event.preventDefault();
        void navigator.clipboard?.writeText(current.pullRequest?.url ?? current.id).catch(() => undefined);
      } else if (key === "p" && current.projectId && chat.updateProject) {
        const project = chat.projects.find((p) => p.id === current.projectId);
        if (!project) return;
        event.preventDefault();
        void chat.updateProject(project.id, { pinned: !project.pinned });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, current, chat.projects, chat.manage, chat.updateProject]);
  useEffect(() => { if (searching) searchInput.current?.focus(); }, [searching]);
  // Chat search opens from its button and ⌘K; ⌘F is left to find text in the page (T3: chat.find).
  useRegisterCommands("threads", active ? [{ id: "search-chats", label: t("searchChats"),
    run: () => { setSearching(true); searchInput.current?.focus(); } }] : []);

  const messageSearch = useMessageSearch(chat.searchMessages, query);
  const projectIds = chat.projects.map(({ id }) => id);
  const projectTitles = new Map(chat.projects.map((project) => [project.id, project.title]));
  const needle = query.trim().toLocaleLowerCase(lang);
  const byId = new Map(visibleThreads(threads.filter((thread) => !thread.archived)).map((thread) => [thread.id, thread]));
  const shown = [...byId.values()].filter((thread) => {
    if (only && thread.projectId !== only) return false;
    if (!needle) return true;
    if (messageSearch.hits.has(thread.id)) return true;
    const extra = thread as ChatThread & ThreadExtras;
    const projectTitle = thread.projectId ? projectTitles.get(thread.projectId) : undefined;
    return [thread.title || t("newChat"), projectTitle ?? text(extra.project) ?? text(extra.projectName) ?? "", thread.branch ?? ""]
      .some((value) => value.toLocaleLowerCase(lang).includes(needle));
  });
  const groups = groupThreads(shown, now);
  const order = threadOrder(chat.threads, projectIds, { now, only });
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

  // Drag reordering among the pinned cards (the rest follow activity); ⌥↑/⌥↓ does the same from the keyboard.
  const [drag, setDrag] = useState<Drag | null>(null);
  const [drop, setDrop] = useState<Drop | null>(null);
  const pinnedRows = groups.cards.filter((thread) => thread.pinned && !isWorking(thread) && threadStatus(thread) !== "approval" && threadStatus(thread) !== "input");
  const pinGroup: ReorderGroup = { group: "pinned", rows: pinnedRows };
  const move = (from: string, to: string, edge: "before" | "after") => {
    const writes = planReorder(pinGroup.rows, from, to, edge, (row) => row.pinOrderKey);
    void (async () => {
      for (const { id, orderKey } of writes) await manage?.(id, { action: "pin_reorder", orderKey });
    })();
  };
  const reorder = needle || !manage ? undefined : {
    drag, drop, group: (name: string) => name === "pinned" ? pinGroup : undefined,
    start: (id: string, group: string) => setDrag({ id, group }),
    over: (id: string, edge: "before" | "after") => setDrop({ id, edge }),
    end: () => { setDrag(null); setDrop(null); },
    drop_: (group: string) => {
      if (drag && drop && group === "pinned" && drag.group === group) move(drag.id, drop.id, drop.edge);
      setDrag(null); setDrop(null);
    },
    key: (group: string, id: string, step: -1 | 1) => {
      if (group !== "pinned") return;
      const at = pinGroup.rows.findIndex((row) => row.id === id);
      const neighbour = pinGroup.rows[at + step];
      if (neighbour) move(id, neighbour.id, step < 0 ? "before" : "after");
    },
  };

  // ↑/↓ walk the visible threads and folds; F2 renames the focused one.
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
  const cardList = useRef<HTMLOListElement>(null);
  useFlip(cardList, groups.cards.map(({ id }) => id).join(" "));
  const groupProps: GroupProps = { chat, order, active, onOpen, lang, rowState, snippets: messageSearch.hits, reorder, now, oneProject: only !== null };
  const removedProjects = Array.isArray(chat.archivedProjects) ? chat.archivedProjects : [];
  // The app's Agent entry is the main chat, so the list has a row for it only when a search finds it.
  const rows = needle && groups.main ? [groups.main, ...groups.cards] : groups.cards;
  const empty = needle ? shown.length === 0 : shown.every(isMainThread);
  const openSearch = () => { setSearching(true); searchInput.current?.focus(); };
  const closeSearch = () => { setSearching(false); setQuery(""); };
  const filtered = only ? chat.projects.find(({ id }) => id === only) : undefined;
  const projects = useProjects(chat, onOpen, filtered, setOnly);
  const historyOpen = prefs.historyOpen || Boolean(needle);
  const history = groups.snoozed.length + groups.settled.length > 0 || chat.listArchivedProjects || chat.listArchived;
  const newChatLabel = filtered ? t("newChatInProject").replace("{project}", filtered.title) : t("newChat");
  return (
    <section className="thread-list" aria-label={t("recentChats")}>
      <header className="thread-list-header">
        {projects.title}
        <span className="thread-list-tools">
          {projects.button}
          <button type="button" className="icon-button subtle" aria-label={t("searchChats")} title={t("searchChats")} onClick={openSearch}><Icon name="search" /></button>
          <button type="button" className="icon-button subtle" aria-label={newChatLabel} title={`${newChatLabel} ${t("newChatShortcut")}`}
            onClick={() => { setQuery(""); if (only) chat.newChatIn(only); onOpen(null); }}><Icon name="plus" /></button>
        </span>
      </header>
      {searching && <SearchField compact ref={searchInput} wrapperClassName="thread-search-field" aria-label={t("searchChatsPlaceholder")}
        placeholder={t("searchChatsPlaceholder")} value={query} onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => { if (event.key === "Escape") closeSearch(); }}
        trailing={<button type="button" className="icon-button subtle" aria-label={t("closeSearch")} onClick={closeSearch}><Icon name="close" /></button>} />}
      {projects.sheets}
      <div className="thread-scroll" ref={scroller} onKeyDown={onListKey}>
      {searching && messageSearch.searching && <p className="thread-note" role="status">{t("searchMessagesHint")}</p>}
      {chat.actionFailed && <p className="thread-note" role="alert">{t("threadActionError")}</p>}
      {chat.keptWorktree && <div className="thread-note" role="status"><p>{t("worktreeKept").replace("{path}", chat.keptWorktree)}</p>
        <button className="button" type="button" onClick={chat.dismissKeptWorktree}>{t("closeSheet")}</button></div>}
      {chat.threads === null ? <p className="thread-note" role="status">{t("loading")}</p>
        : chat.threads === "error" ? <div className="thread-note" role="alert"><p>{t("loadError")}</p>
          <button className="button" type="button" onClick={chat.reloadThreads}>{t("tryAgain")}</button></div>
          : <section aria-label={t("threads")}>
            {empty && <p className="thread-note">{t(needle ? "noChatMatches" : "emptyChats")}</p>}
            <ol className="thread-rows" ref={cardList}>{rows.map((thread) =>
              <ThreadRow key={thread.id} {...groupProps} thread={thread} group={pinnedRows.includes(thread) ? "pinned" : undefined} />)}</ol>
          </section>}
      {history && <section className="thread-history" aria-label={t("history")}>
      <button type="button" className="thread-fold" aria-expanded={historyOpen} data-nav
        onClick={() => setSidebarPrefs({ historyOpen: !prefs.historyOpen })}><Icon name="chevron" />{t("history")}</button>
      {historyOpen && <>
      {groups.snoozed.length > 0 && <Shelf name="snoozed" title={t("sectionSnoozed")} open={prefs.snoozedOpen} count={groups.snoozed.length}
        toggle={() => setSidebarPrefs({ snoozedOpen: !prefs.snoozedOpen })}>
        {groups.snoozed.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} />)}</Shelf>}
      {groups.settled.length > 0 && <Shelf name="settled" title={t("sectionSettled")} open={prefs.settledOpen || Boolean(needle)} count={groups.settled.length}
        toggle={() => setSidebarPrefs({ settledOpen: !prefs.settledOpen })}>
        {groups.settled.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} />)}</Shelf>}
      {chat.listArchivedProjects && !needle && <RemovedProjects chat={chat} projects={removedProjects} />}
      {chat.listArchived && !needle && <section aria-label={t("archivedChats")}>
        <button type="button" className="thread-fold" aria-expanded={showArchived}
          onClick={() => { if (!showArchived) void chat.loadArchived(); setShowArchived(!showArchived); }}>
          <Icon name="chevron" />{t("archivedChats")}
        </button>
        {showArchived && (chat.archived === null ? <p className="thread-note" role="status">{t("loading")}</p>
          : chat.archived === "error" ? <p className="thread-note" role="alert">{t("loadError")}</p>
            : archived.length === 0 ? <p className="thread-note">{t("archivedEmpty")}</p>
              : <ol className="thread-rows">{archived.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} archived />)}</ol>)}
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

/**
 * Cards glide to their new place when the order changes (FLIP): measure where each card was, let React
 * move it, then animate from the old spot with a light spring. Reduced motion moves them at once.
 */
function useFlip(list: RefObject<HTMLOListElement | null>, order: string) {
  const tops = useRef(new Map<string, number>());
  const last = useRef(order);
  useLayoutEffect(() => {
    const root = list.current;
    if (!root) return;
    const moved = last.current !== order;
    last.current = order;
    const still = prefersReducedMotion();
    const next = new Map<string, number>();
    for (const item of root.querySelectorAll<HTMLElement>(":scope > li[data-flip]")) {
      const id = item.dataset.flip!;
      next.set(id, item.offsetTop);
      const before = tops.current.get(id);
      if (!moved || still || before === undefined || before === item.offsetTop || typeof item.animate !== "function") continue;
      item.animate([{ transform: `translateY(${before - item.offsetTop}px)` }, { transform: "none" }],
        { duration: 460, easing: "cubic-bezier(.2, 1.2, .35, 1)" });
    }
    tops.current = next;
  });
}

/** A project's own icon: in the menu that picks one, and beside the name of the one picked. */
function Badge({ chat, project }: { chat: Chat; project: ChatProject }) {
  const logo = useProjectLogo(project, chat.projectLogo);
  return <ProjectBadge id={project.id} title={project.title} icon={project.projectIcon} logo={logo} size={16} />;
}

/** The inline forms a project menu opens: icon and remove. The heading renames in place. */
function ProjectSheets({ chat, project, removing, setRemoving, iconFor, setIconFor }: {
  chat: Chat; project: ChatProject;
  removing: string | null; setRemoving: (id: string | null) => void; iconFor: string | null; setIconFor: (id: string | null) => void;
}) {
  const { t } = useLanguage();
  const id = project.id;
  return <>
    {iconFor === id && <IconPicker current={project.projectIcon} onClose={() => setIconFor(null)}
      onApply={(icon) => { setIconFor(null); void chat.updateProject?.(id, { projectIcon: icon }); }}
      onReset={() => { setIconFor(null); void chat.updateProject?.(id, { clearIcon: true }); }} />}
    {removing === id && <div className="thread-confirm" role="alertdialog" aria-label={t("projectRemove")}>
      <p>{t("projectRemoveConfirm").replace("{project}", project.title)}</p>
      <div>
        <button type="button" className="button" onClick={() => setRemoving(null)}>{t("cancel")}</button>
        <button type="button" className="button danger" autoFocus onClick={() => { setRemoving(null); void chat.removeProject?.(id); }}>{t("projectRemove")}</button>
      </div>
    </div>}
  </>;
}

type Reorder = {
  drag: Drag | null; drop: Drop | null; group: (name: string) => ReorderGroup | undefined;
  start: (id: string, group: string) => void; over: (id: string, edge: "before" | "after") => void; end: () => void;
  drop_: (group: string) => void; key: (group: string, id: string, step: -1 | 1) => void;
};
type GroupProps = { chat: Chat; order: string[]; active: boolean; onOpen: (id: string | null) => void; lang: string; rowState: RowState; snippets: Map<string, string>; reorder?: Reorder; now: number;
  /** The heading already names the project of every row. */
  oneProject: boolean };

/** A folded section of History (Snoozed, Settled). */
function Shelf({ name, title, open, count, toggle, children }: { name: string; title: string; open: boolean; count: number; toggle: () => void; children: React.ReactNode }) {
  return <section aria-label={title} data-shelf={name}>
    <button type="button" className="thread-fold" aria-expanded={open} data-nav onClick={toggle}>
      <Icon name="chevron" />{title}<span>{count}</span>
    </button>
    {open && <ol className="thread-rows">{children}</ol>}
  </section>;
}

/**
 * The heading and its menu. Without a filter the menu picks a project or adds one; with a filter the heading
 * is that project, its menu is the project's own, and the cross shows every thread again.
 */
function useProjects(chat: Chat, onOpen: (id: string | null) => void, filtered: ChatProject | undefined, setOnly: (id: string | null) => void) {
  const { t } = useLanguage();
  const [form, setForm] = useState<"clone" | "new" | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [value, setValue] = useState("");
  const [failed, setFailed] = useState(false);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [iconFor, setIconFor] = useState<string | null>(null);
  const close = useCallback(() => setMenu(null), []);
  const start = (next: "clone" | "new") => { setValue(""); setForm(next); };
  const submit = async () => {
    const input = value.trim();
    if (!input || !form) return;
    setFailed(false);
    try {
      const made = form === "clone" ? await chat.cloneProject!(input) : await chat.createProject!(input);
      if (made) { setForm(null); setValue(""); chat.newChatIn(made.id); onOpen(null); }
    } catch { setFailed(true); }
  };
  const label = filtered ? t("projectActions").replace("{project}", filtered.title) : t("projects");
  return {
    title: !filtered ? <h2>{t("threads")}</h2>
      : renaming === filtered.id ? <RenameField title={filtered.title}
        onDone={(next) => { setRenaming(null); if (next && next !== filtered.title) void chat.renameProject?.(filtered.id, next); }} />
        : <>
          <h2 title={filtered.workspaceRoot || undefined} onDoubleClick={() => { if (chat.renameProject) setRenaming(filtered.id); }}>
            <Badge chat={chat} project={filtered} /><span>{filtered.title}</span></h2>
          <button type="button" className="icon-button subtle" aria-label={t("projectFilterClear")} title={t("projectFilterClear")} onClick={() => setOnly(null)}><Icon name="close" /></button>
        </>,
    button: <button type="button" className="icon-button subtle" data-quiet aria-label={label} title={label} aria-haspopup="menu" aria-expanded={menu !== null}
      onClick={(event) => { const box = event.currentTarget.getBoundingClientRect(); setMenu({ id: filtered?.id ?? "", x: box.left, y: box.bottom + 4 }); }}><Icon name="more" /></button>,
    sheets: <>
    {menu && (filtered ? <ProjectMenu chat={chat} menu={menu} close={setMenu} onRename={setRenaming} onRemove={setRemoving} onIcon={setIconFor} />
      : <ProjectsMenu chat={chat} menu={menu} close={close} onPick={setOnly} onAdd={() => { void chat.addProject?.().then((added) => { if (added) onOpen(null); }); }} onForm={start} />)}
    {filtered && <ProjectSheets chat={chat} project={filtered} removing={removing} setRemoving={setRemoving} iconFor={iconFor} setIconFor={setIconFor} />}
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

/** Which project's threads to see, the one worked in last first, and the ways to add one. */
function ProjectsMenu({ chat, menu, close, onPick, onAdd, onForm }: {
  chat: Chat; menu: Menu; close: () => void; onPick: (id: string) => void; onAdd: () => void; onForm: (form: "clone" | "new") => void;
}) {
  const { t } = useLanguage();
  const { ref, onKeyDown } = useMenu(close);
  const pick = (run: () => void) => () => { close(); run(); };
  const projects = projectOrder(chat.projects, Array.isArray(chat.threads) ? chat.threads : []);
  return <div ref={ref} className="thread-menu" role="menu" aria-label={t("projects")} onKeyDown={onKeyDown} style={{ top: menu.y, left: Math.min(menu.x, window.innerWidth - 220) }}>
    {projects.map((project) => <button key={project.id} type="button" role="menuitem" onClick={pick(() => onPick(project.id))}><Badge chat={chat} project={project} /><span>{project.title}</span></button>)}
    {projects.length > 0 && <hr role="separator" />}
    <button type="button" role="menuitem" disabled={!chat.addProject} title={chat.addProject ? undefined : t("addProjectUnavailable")} onClick={pick(onAdd)}>{t("addProject")}</button>
    {chat.cloneProject && <button type="button" role="menuitem" onClick={pick(() => onForm("clone"))}>{t("projectClone")}</button>}
    {chat.createProject && <button type="button" role="menuitem" onClick={pick(() => onForm("new"))}>{t("projectNewRepo")}</button>}
  </div>;
}

/** Projects taken off the list, with a way back. */
function RemovedProjects({ chat, projects }: { chat: Chat; projects: ChatProject[] }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  return <section aria-label={t("projectsRemoved")}>
    <button type="button" className="thread-fold" aria-expanded={open} data-nav
      onClick={() => { if (!open) void chat.loadArchivedProjects(); setOpen(!open); }}><Icon name="chevron" />{t("projectsRemoved")}</button>
    {open && (chat.archivedProjects === null ? <p className="thread-note" role="status">{t("loading")}</p>
      : projects.length === 0 ? <p className="thread-note">{t("projectsRemovedEmpty")}</p>
        : <ul className="thread-rows">{projects.map((project) => <li key={project.id} className="project-removed">
          <span title={project.workspaceRoot}>{project.title}</span>
          <button type="button" className="button" onClick={() => void chat.updateProject?.(project.id, { restore: true })}>{t("projectRestore")}</button>
        </li>)}</ul>)}
  </section>;
}

function ThreadRow({ thread, chat, order, active, onOpen, lang, rowState, snippets, reorder, now, oneProject, group, archived = false }: GroupProps & {
  thread: ChatThread; archived?: boolean; group?: string;
}) {
  const { t } = useLanguage();
  const hasDraft = useDraftThreads().has(thread.id);
  const [fileOver, setFileOver] = useState(false);
  const extra = thread as ChatThread & ThreadExtras;
  const project = thread.projectId ? chat.projects.find(({ id }) => id === thread.projectId) : undefined;
  const projectName = oneProject ? null : project?.title ?? thread.projectTitle ?? text(extra.project) ?? text(extra.projectName) ?? projectLabel(thread.projectId ?? null);
  const status = threadStatus(thread);
  const index = archived ? -1 : order.indexOf(thread.id);
  const title = isMainThread(thread) && !thread.title.trim() ? t("mainChat")
    : isBriefingThread(thread) && !thread.title.trim() ? t("briefingChatTitle")
      : thread.title || t("newChat");
  const snippet = snippets.get(thread.id);
  const wakes = thread.snoozedUntil && Date.parse(thread.snoozedUntil) > now ? new Date(thread.snoozedUntil).toLocaleString(lang, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) : null;
  const manageable = Boolean(chat.manage) && !isBuiltIn(thread);
  const openMenu = (x: number, y: number) => { if (manageable) rowState.setMenu({ id: thread.id, x, y }); };
  const draggable = Boolean(reorder && group && manageable && !archived && reorder.group(group));
  const dropEdge = reorder?.drop?.id === thread.id && reorder.drag?.group === group ? reorder.drop.edge : undefined;
  if (rowState.renaming === thread.id) return <li><RenameField title={thread.title}
    onDone={(next) => { rowState.setRenaming(null); if (next && next !== thread.title) void chat.manage?.(thread.id, { action: "rename", title: next }); }} /></li>;
  const drag = draggable && reorder && group ? { reorder, group } : null;
  // Files dragged from Finder onto a card open that chat and attach them to its composer.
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
  const shortcut = index >= 0 && index < 9 ? t("threadShortcut").replace("{n}", String(index + 1)) : null;
  return <li data-flip={thread.id} data-drop={dropEdge} data-dragging={reorder?.drag?.id === thread.id || undefined} data-file-over={fileOver || undefined}
    onDragLeave={() => setFileOver(false)}
    draggable={drag ? true : undefined}
    onDragStart={(event) => { if (!drag) return; event.dataTransfer.effectAllowed = "move"; event.dataTransfer.setData("text/plain", thread.id); drag.reorder.start(thread.id, drag.group); }}
    onDragOver={onDragOver} onDrop={(event) => {
      if (fileDrop && hasFiles(event)) { event.preventDefault(); setFileOver(false); const files = [...event.dataTransfer.files]; onOpen(thread.id); if (files.length) chat.attachFiles!(thread.id, files); return; }
      if (drag) { event.preventDefault(); drag.reorder.drop_(drag.group); } }} onDragEnd={() => reorder?.end()}>
    <button type="button" className="thread-row" title={detailsOf(thread, title, shortcut)} data-nav aria-current={active && chat.selectedId === thread.id ? "true" : undefined}
      aria-label={title} aria-describedby={`about-${thread.id}`} onClick={() => onOpen(thread.id)}
      data-status={status ?? undefined} data-archived={archived || undefined}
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
      <RowBody thread={thread} projectName={projectName} title={title} status={status} now={now} lang={lang}
        note={snippet ?? (wakes ? t("snoozeUntil").replace("{time}", wakes) : null)} draft={hasDraft} rename={manageable ? () => rowState.setRenaming(thread.id) : undefined} />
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

/** What a row leaves out, for its tooltip: the whole title and its shortcut, then the branch, the model and the size of the change. */
function detailsOf(thread: ChatThread, title: string, shortcut: string | null) {
  const diff = diffTotals(thread.changes);
  const more = [thread.branch, modelDisplay(text(thread.provider), text(thread.model)), diff && `+${diff.additions} −${diff.deletions}`].filter(Boolean).join(" · ");
  return [shortcut ? `${title} ${shortcut}` : title, more].filter(Boolean).join("\n");
}

/**
 * The two lines of a row: its title, then its project, what it is doing and how old that is. A dot at the end
 * of the title marks what is there for the person; a grey one breathes while the agent works.
 */
function RowBody({ thread, projectName, title, status, now, lang, note, draft, rename }: {
  thread: ChatThread; projectName: string | null; title: string; status: ThreadStatus | null; now: number; lang: string;
  /** A matching message or the wake time, in place of the second line. */
  note: string | null; draft: boolean; rename?: () => void;
}) {
  const { t } = useLanguage();
  // How long it has been waiting for the person counts from the question, not from the last activity.
  const since = Date.parse((status === "approval" || status === "input") && thread.pendingRuntimeRequest?.createdAt || "") || timestamp(thread);
  // A finished thread reads like any other; its dot says that the result is new.
  const word = status && <span className={note !== null || status === "completed" ? "thread-status visually-hidden" : "thread-status"} data-status={status}>{t(STATUS_KEY[status])}</span>;
  return <>
    <span className="thread-title-line">
      <span className="thread-title" onDoubleClick={(event) => { if (!rename) return; event.preventDefault(); rename(); }}>{title}</span>
      {thread.pinned && <Icon name="pin" />}
      {status && <span className="thread-mark" data-status={status} aria-hidden="true" />}
    </span>
    <span className="thread-meta" id={`about-${thread.id}`}>
      {note !== null ? <><span className="thread-lead">{note}</span>{word}</> : <>
        {draft && <span className="thread-draft">{t("threadDraft")}</span>}
        {projectName && <span className="thread-lead">{projectName}</span>}
        {thread.pullRequest && <span>{t("threadPR").replace("{n}", String(thread.pullRequest.number))}</span>}
        {word}
        {!isWorking(thread) && <span>{shortAgo(since, now, lang)}</span>}
      </>}
      <ScheduleIndicator at={thread.nextScheduledAt} />
    </span>
  </>;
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
