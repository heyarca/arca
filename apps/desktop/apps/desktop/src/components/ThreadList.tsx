import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DragEvent, KeyboardEvent as ReactKeyboardEvent, RefObject } from "react";
import { ScheduleIndicator } from "./ScheduleIndicator";
import { useRegisterCommands } from "../data/commandPalette";
import type { ChatProject, ChatThread, ThreadAction, ThreadSearchHit } from "../data/contract";
import { useDraftThreads } from "../data/sidebarDrafts";
import { prefersReducedMotion } from "../data/motion";
import { setSidebarPrefs, useSidebarPrefs } from "../data/sidebarPrefs";
import { diffTotals, pillFor, shortAgo } from "../data/threadCards";
import { chipOrder, groupThreads, isBriefingThread, isMainThread, isSystem, planReorder, sectionOrder, timestamp, visibleThreads } from "../data/threadSections";
import { isWorking, nextWake, threadStatus } from "../data/threadStatus";
import type { ThreadStatus } from "../data/threadStatus";
import type { ChatThreadList, useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { Icon } from "./Icon";
import { markFor, ProviderLogo } from "./ModelPicker";
import { IconPicker, ProjectBadge, useProjectLogo } from "./ProjectIcon";
import { SearchField } from "./SearchField";
import { ProjectMenu, ThreadMenu } from "./ThreadMenus";
import type { Menu, RowState, UndoLabel } from "./ThreadMenus";
import "../styles/thread-list.css";

export { isBriefingThread, isMainThread } from "../data/threadSections";

// The thread sidebar under Chat: the main chat on top, then one card per thread (T3 Code's card list),
// waiting and working threads first, with a row of project chips to filter by. The engine reports each
// thread's shell state (project, provider, model, status, pending request, latest run, read/settle/snooze
// state, lineage, changes); every field is read defensively, so a thread without them still renders.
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
const PILL_KEY = { waiting: "pillWaiting", working: "pillWorking", starting: "pillStarting", failed: "pillFailed", plan: "pillPlan", done: "pillDone" } as const;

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
  const projectTitles = new Map(chat.projects.map((project) => [project.id, project.title]));
  const needle = query.trim().toLocaleLowerCase(lang);
  const byId = new Map(visibleThreads(threads.filter((thread) => !thread.archived)).map((thread) => [thread.id, thread]));
  const shown = [...byId.values()].filter((thread) => {
    if (only && thread.projectId !== only && !isSystem(thread)) return false;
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
  // Running threads across every project: the header count and the chips' live dots.
  const listed = visibleThreads(threads.filter((thread) => !thread.archived && !isSystem(thread)));
  const runningIn = new Map<string, number>();
  for (const thread of listed) if (isWorking(thread)) runningIn.set(thread.projectId ?? "", (runningIn.get(thread.projectId ?? "") ?? 0) + 1);
  const running = [...runningIn.values()].reduce((sum, n) => sum + n, 0);
  const chips = chipOrder(chat.projects, listed);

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

  // ↑/↓ walk the visible cards and folds; F2 renames the focused card. ←/→ walk the project chips.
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
  const groupProps: GroupProps = { chat, order, active, onOpen, lang, rowState, snippets: messageSearch.hits, reorder, now };
  const removedProjects = Array.isArray(chat.archivedProjects) ? chat.archivedProjects : [];
  const empty = shown.length === 0;
  const toggleSearch = () => { setSearching(true); searchInput.current?.focus(); };
  const closeSearch = () => { setSearching(false); setQuery(""); };
  const projectAdd = useProjectAdd(chat, onOpen);
  const hasMain = groups.system.some(isMainThread);
  const historyOpen = prefs.historyOpen || Boolean(needle);
  const history = groups.snoozed.length + groups.settled.length > 0 || chat.listArchivedProjects || chat.listArchived;
  const filtered = only ? chat.projects.find(({ id }) => id === only) : undefined;
  return (
    <section className="thread-list" aria-label={t("recentChats")}>
      {!needle && !only && !hasMain && <button type="button" className="thread-row thread-main-start" data-nav data-main aria-label={t("mainChat")}
        onClick={() => { onOpen(null); chat.startMain(); }}>
        <span className="thread-avatar" aria-hidden="true"><ArcaPet size="nav" /></span>
        <span className="thread-stack"><span className="thread-title">{t("mainChat")}</span>
          <span className="thread-meta">{t("mainChatStart")}</span></span>
      </button>}
      {groups.system.length > 0 && <section className="thread-group thread-system" aria-label={t("systemChats")}>
        <ol className="thread-rows">{groups.system.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} />)}</ol>
      </section>}
      <header className="thread-list-header">
        <h2>{t("threads")}</h2>
        {running > 0 && <span className="threads-running" role="img" aria-label={t("threadsRunning").replace("{n}", String(running))}
          title={t("threadsRunning").replace("{n}", String(running))}><span className="threads-running-dot" aria-hidden="true" />{running}</span>}
        <span className="thread-list-tools">
          <button type="button" className="icon-button subtle" aria-label={t("searchChats")} title={t("searchChats")} onClick={toggleSearch}><Icon name="search" /></button>
          {projectAdd.buttons}
          <button type="button" className="icon-button subtle" aria-label={t("newChat")} title={`${t("newChat")} ${t("newChatShortcut")}`}
            onClick={() => { setQuery(""); if (only) chat.newChatIn(only); onOpen(null); }}><Icon name="plus" /></button>
        </span>
      </header>
      {searching && <SearchField compact ref={searchInput} wrapperClassName="thread-search-field" aria-label={t("searchChatsPlaceholder")}
        placeholder={t("searchChatsPlaceholder")} value={query} onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => { if (event.key === "Escape") closeSearch(); }}
        trailing={<button type="button" className="icon-button subtle" aria-label={t("closeSearch")} onClick={closeSearch}><Icon name="close" /></button>} />}
      {chips.length > 0 && <ProjectChips chat={chat} chips={chips} only={only} setOnly={setOnly} runningIn={runningIn} />}
      {filtered && <ProjectHead chat={chat} project={filtered} onOpen={onOpen} clear={() => setOnly(null)} setOnly={setOnly} />}
      {projectAdd.form}
      <div className="thread-scroll" ref={scroller} onKeyDown={onListKey}>
      {searching && messageSearch.searching && <p className="thread-note" role="status">{t("searchMessagesHint")}</p>}
      {chat.actionFailed && <p className="thread-note" role="alert">{t("threadActionError")}</p>}
      {chat.keptWorktree && <div className="thread-note" role="status"><p>{t("worktreeKept").replace("{path}", chat.keptWorktree)}</p>
        <button className="button" type="button" onClick={chat.dismissKeptWorktree}>{t("closeSheet")}</button></div>}
      {chat.threads === null ? <p className="thread-note" role="status">{t("loading")}</p>
        : chat.threads === "error" ? <div className="thread-note" role="alert"><p>{t("loadError")}</p>
          <button className="button" type="button" onClick={chat.reloadThreads}>{t("tryAgain")}</button></div>
          : empty && chat.projects.length === 0 ? <p className="thread-note">{t(query ? "noChatMatches" : "emptyChats")}</p>
            : <section className="thread-group thread-cards" aria-label={t("threads")}>
              {groups.cards.length === 0 && query ? <p className="thread-note">{t("noChatMatches")}</p> : null}
              <ol className="thread-rows" ref={cardList}>{groups.cards.map((thread) =>
                <ThreadRow key={thread.id} {...groupProps} thread={thread} group={pinnedRows.includes(thread) ? "pinned" : undefined} />)}</ol>
            </section>}
      {history && <section className="thread-history" aria-label={t("history")}>
      <button type="button" className="thread-history-toggle" aria-expanded={historyOpen} data-nav
        onClick={() => setSidebarPrefs({ historyOpen: !prefs.historyOpen })}><Icon name="chevron" />{t("history")}</button>
      {historyOpen && <>
      {groups.snoozed.length > 0 && <Shelf name="snoozed" title={t("sectionSnoozed")} open={prefs.snoozedOpen} count={groups.snoozed.length}
        toggle={() => setSidebarPrefs({ snoozedOpen: !prefs.snoozedOpen })}>
        {groups.snoozed.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} />)}</Shelf>}
      {groups.settled.length > 0 && <Shelf name="settled" title={t("sectionSettled")} open={prefs.settledOpen || Boolean(needle)} count={groups.settled.length}
        toggle={() => setSidebarPrefs({ settledOpen: !prefs.settledOpen })}>
        {groups.settled.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} />)}</Shelf>}
      {chat.listArchivedProjects && !needle && <RemovedProjects chat={chat} projects={removedProjects} />}
      {chat.listArchived && !needle && <section className="thread-archived" aria-label={t("archivedChats")}>
        <button type="button" className="thread-archived-toggle" aria-expanded={showArchived}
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

/** The project chips: tap one to see only its threads, tap it (or All) again to see everything. Right-click for its menu. */
function ProjectChips({ chat, chips, only, setOnly, runningIn }: {
  chat: Chat; chips: ChatProject[]; only: string | null; setOnly: (id: string | null) => void; runningIn: Map<string, number>;
}) {
  const { t } = useLanguage();
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [iconFor, setIconFor] = useState<string | null>(null);
  const strip = useRef<HTMLDivElement>(null);
  // ←/→ move between chips; Home/End jump to the ends.
  const onKey = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    const items = [...(strip.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    event.preventDefault();
    const to = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : at + (event.key === "ArrowRight" ? 1 : -1);
    items[Math.max(0, Math.min(items.length - 1, to))]?.focus();
  };
  const manageable = Boolean(chat.renameProject || chat.removeProject || chat.moveProject || chat.revealProject || chat.updateProject);
  const target = (id: string | null) => chat.projects.find((project) => project.id === id);
  return <>
    <div className="project-chips" role="toolbar" aria-label={t("projectChips")} ref={strip} onKeyDown={onKey}>
      <button type="button" className="project-chip project-chip-all" aria-pressed={!only} onClick={() => setOnly(null)}>{t("projectFilterAll")}</button>
      {chips.map((project) => {
        const count = runningIn.get(project.id) ?? 0;
        const label = count ? t("threadProjectRunning").replace("{project}", project.title).replace("{n}", String(count)) : project.title;
        return <button key={project.id} type="button" className="project-chip" aria-pressed={only === project.id} aria-label={project.title}
          title={label} data-running={count > 0 || undefined} data-current={chat.target.projectId === project.id || undefined} aria-haspopup={manageable ? "menu" : undefined}
          onClick={() => setOnly(only === project.id ? null : project.id)}
          onContextMenu={(event) => { if (!manageable) return; event.preventDefault(); setMenu({ id: project.id, x: event.clientX, y: event.clientY }); }}
          onKeyDown={(event) => {
            if (!manageable || !(event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey))) return;
            event.preventDefault();
            const box = event.currentTarget.getBoundingClientRect();
            setMenu({ id: project.id, x: box.left, y: box.bottom + 4 });
          }}>
          <ChipBadge chat={chat} project={project} />
        </button>;
      })}
    </div>
    <ProjectSheets chat={chat} project={target(renaming ?? removing ?? iconFor)} renaming={renaming} setRenaming={setRenaming}
      removing={removing} setRemoving={setRemoving} iconFor={iconFor} setIconFor={setIconFor} />
    {menu && <ProjectMenu chat={chat} menu={menu} close={setMenu} onRename={setRenaming} onRemove={setRemoving} onIcon={setIconFor} onFilter={setOnly} />}
  </>;
}

function ChipBadge({ chat, project }: { chat: Chat; project: ChatProject }) {
  const logo = useProjectLogo(project, chat.projectLogo);
  return <ProjectBadge id={project.id} title={project.title} icon={project.projectIcon} logo={logo} size={22} />;
}

/** The filtered project's own row: its name, its menu, a new chat in it, and the way back to all threads. */
function ProjectHead({ chat, project, onOpen, clear, setOnly }: {
  chat: Chat; project: ChatProject; onOpen: (id: string | null) => void; clear: () => void; setOnly: (id: string | null) => void;
}) {
  const { t } = useLanguage();
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [iconFor, setIconFor] = useState<string | null>(null);
  const logo = useProjectLogo(project, chat.projectLogo);
  const manageable = Boolean(chat.renameProject || chat.removeProject || chat.moveProject || chat.revealProject || chat.updateProject);
  const chosen = chat.target.projectId === project.id;
  return <>
    <div className="thread-group-head project-filter-head" data-current={chosen || undefined} data-pinned={project.pinned || undefined}
      onContextMenu={(event) => { if (!manageable) return; event.preventDefault(); setMenu({ id: project.id, x: event.clientX, y: event.clientY }); }}>
      <ProjectBadge id={project.id} title={project.title} icon={project.projectIcon} logo={logo} size={20} />
      {renaming === project.id ? <RenameField title={project.title}
        onDone={(next) => { setRenaming(null); if (next && next !== project.title) void chat.renameProject?.(project.id, next); }} />
        : <span className="thread-group-title" title={project.workspaceRoot || undefined}
          onDoubleClick={() => { if (chat.renameProject) setRenaming(project.id); }}>{project.title}</span>}
      {project.pinned && <Icon name="pin" />}
      {manageable && <button type="button" className="icon-button subtle project-more" aria-label={t("projectActions").replace("{project}", project.title)}
        title={t("projectActions").replace("{project}", project.title)} aria-haspopup="menu"
        onClick={(event) => { const box = event.currentTarget.getBoundingClientRect(); setMenu({ id: project.id, x: box.left, y: box.bottom + 4 }); }}><Icon name="more" /></button>}
      <button type="button" className="icon-button subtle" aria-label={t("newChatInProject").replace("{project}", project.title)}
        title={t("newChatInProject").replace("{project}", project.title)} onClick={() => { chat.newChatIn(project.id); onOpen(null); }}><Icon name="plus" /></button>
      <button type="button" className="icon-button subtle" aria-label={t("projectFilterClear")} title={t("projectFilterClear")} onClick={clear}><Icon name="close" /></button>
    </div>
    <ProjectSheets chat={chat} project={project} renaming={null} setRenaming={setRenaming}
      removing={removing} setRemoving={setRemoving} iconFor={iconFor} setIconFor={setIconFor} />
    {menu && <ProjectMenu chat={chat} menu={menu} close={setMenu} onRename={setRenaming} onRemove={setRemoving} onIcon={setIconFor} onFilter={setOnly} />}
  </>;
}

/** The inline forms a project menu opens: rename (chips only; the project row renames in place), icon and remove. */
function ProjectSheets({ chat, project, renaming, setRenaming, removing, setRemoving, iconFor, setIconFor }: {
  chat: Chat; project: ChatProject | undefined; renaming: string | null; setRenaming: (id: string | null) => void;
  removing: string | null; setRemoving: (id: string | null) => void; iconFor: string | null; setIconFor: (id: string | null) => void;
}) {
  const { t } = useLanguage();
  if (!project) return null;
  const id = project.id;
  return <>
    {renaming === id && <div className="project-rename"><RenameField title={project.title}
      onDone={(next) => { setRenaming(null); if (next && next !== project.title) void chat.renameProject?.(id, next); }} /></div>}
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
type GroupProps = { chat: Chat; order: string[]; active: boolean; onOpen: (id: string | null) => void; lang: string; rowState: RowState; snippets: Map<string, string>; reorder?: Reorder; now: number };

/** A folded section below the cards (Snoozed, Settled). */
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

function ThreadRow({ thread, chat, order, active, onOpen, lang, rowState, snippets, reorder, now, group, archived = false }: GroupProps & {
  thread: ChatThread; archived?: boolean; group?: string;
}) {
  const { t } = useLanguage();
  const hasDraft = useDraftThreads().has(thread.id);
  const [fileOver, setFileOver] = useState(false);
  const extra = thread as ChatThread & ThreadExtras;
  const main = isMainThread(thread);
  const system = isSystem(thread);
  const project = thread.projectId ? chat.projects.find(({ id }) => id === thread.projectId) : undefined;
  const projectName = project?.title ?? thread.projectTitle ?? text(extra.project) ?? text(extra.projectName) ?? projectLabel(thread.projectId ?? null);
  const status = threadStatus(thread);
  const running = isWorking(thread);
  const index = archived ? -1 : order.indexOf(thread.id);
  const title = main && !thread.title.trim() ? t("mainControl")
    : isBriefingThread(thread) && !thread.title.trim() ? t("briefingChatTitle")
      : thread.title || t("newChat");
  const snippet = snippets.get(thread.id);
  const wakes = thread.snoozedUntil && Date.parse(thread.snoozedUntil) > now ? new Date(thread.snoozedUntil).toLocaleString(lang, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }) : null;
  const device = text(extra.device) ?? t("threadOnMac");
  const ago = shortAgo(timestamp(thread), now, lang);
  // The reserved Briefings thread is read-only: the daemon rejects its management.
  const manageable = Boolean(chat.manage) && !system;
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
  const statusText = status ? <span className="thread-status visually-hidden" id={`status-${thread.id}`} data-status={status}>{t(STATUS_KEY[status])}</span> : null;
  const kbd = index >= 0 && index < 9 ? <kbd className="thread-kbd" aria-hidden="true">{t("threadShortcut").replace("{n}", String(index + 1))}</kbd> : null;
  return <li data-flip={system || archived ? undefined : thread.id} data-drop={dropEdge} data-dragging={reorder?.drag?.id === thread.id || undefined} data-file-over={fileOver || undefined}
    onDragLeave={() => setFileOver(false)}
    draggable={drag ? true : undefined}
    onDragStart={(event) => { if (!drag) return; event.dataTransfer.effectAllowed = "move"; event.dataTransfer.setData("text/plain", thread.id); drag.reorder.start(thread.id, drag.group); }}
    onDragOver={onDragOver} onDrop={(event) => {
      if (fileDrop && hasFiles(event)) { event.preventDefault(); setFileOver(false); const files = [...event.dataTransfer.files]; onOpen(thread.id); if (files.length) chat.attachFiles!(thread.id, files); return; }
      if (drag) { event.preventDefault(); drag.reorder.drop_(drag.group); } }} onDragEnd={() => reorder?.end()}>
    <button type="button" className={system ? "thread-row" : "thread-row thread-card"} data-nav aria-current={active && chat.selectedId === thread.id ? "true" : undefined}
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
      {system ? <SystemBody thread={thread} title={title} main={main} status={status} meta={snippet ?? [device, text(thread.model) ?? text(thread.provider), running ? null : ago].filter(Boolean).join(" · ")}
        manageable={manageable} rowState={rowState} />
        : <CardBody chat={chat} thread={thread} project={project} projectName={projectName} title={title} status={status} now={now} lang={lang}
          foot={snippet ?? (wakes ? t("snoozeUntil").replace("{time}", wakes) : null)} device={device} ago={ago} draft={hasDraft}
          manageable={manageable} rowState={rowState} />}
      {statusText}
      {kbd}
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

/** The main chat and other system chats: Arca's avatar beside the title, as the screen's anchor. */
function SystemBody({ thread, title, main, status, meta, manageable, rowState }: {
  thread: ChatThread; title: string; main: boolean; status: ThreadStatus | null; meta: string; manageable: boolean; rowState: RowState;
}) {
  const { t } = useLanguage();
  return <>
    <span className="thread-avatar" aria-hidden="true">
      <ArcaPet size="nav" />
      {status && <span className="thread-live" data-status={status} />}
    </span>
    <span className="thread-stack">
      <span className="thread-project">{main ? t("mainChat") : t("systemChats")}</span>
      <span className="thread-title" onDoubleClick={(event) => { if (!manageable) return; event.preventDefault(); rowState.setRenaming(thread.id); }}>{title}</span>
      <span className="thread-meta">{meta}</span>
    </span>
  </>;
}

/**
 * A thread card (T3 Code's card list): project icon and name over a bold title, then where it runs; on
 * the right, its age or status, and below that its diff and the provider's mark.
 */
function CardBody({ chat, thread, project, projectName, title, status, now, lang, foot, device, ago, draft, manageable, rowState }: {
  chat: Chat; thread: ChatThread; project: ChatProject | undefined; projectName: string | null; title: string; status: ThreadStatus | null; now: number; lang: string;
  foot: string | null; device: string; ago: string | null; draft: boolean; manageable: boolean; rowState: RowState;
}) {
  const { t } = useLanguage();
  const logo = useProjectLogo(project, chat.projectLogo);
  const pill = pillFor(status);
  const waitedFrom = Date.parse(thread.pendingRuntimeRequest?.createdAt ?? "") || timestamp(thread);
  const waited = pill === "waiting" && now - waitedFrom >= 60_000 ? shortAgo(waitedFrom, now, lang) : null;
  const diff = diffTotals(thread.changes);
  const mark = markFor(text(thread.provider) ?? text(thread.model) ?? "");
  const where = thread.branch ? thread.branch : null;
  return <>
    <span className="card-head">
      <ProjectBadge id={thread.projectId ?? null} title={projectName} icon={project?.projectIcon} logo={logo} size={16} />
      {thread.pinned && <Icon name="pin" />}
      <span className="card-project">{projectName ?? t("noProject")}</span>
      {thread.pullRequest && <span className="thread-badge">{t("threadPR").replace("{n}", String(thread.pullRequest.number))}</span>}
      {pill ? <span className="card-pill" data-pill={pill} title={status ? t(STATUS_KEY[status]) : undefined} aria-hidden="true">
        {pill === "done" ? <Icon name="check" /> : <span className="card-pill-dot" />}
        {t(PILL_KEY[pill])}{waited ? ` ${waited}` : ""}</span>
        : ago && <span className="card-when">{ago}</span>}
    </span>
    <span className="thread-title" onDoubleClick={(event) => { if (!manageable) return; event.preventDefault(); rowState.setRenaming(thread.id); }}>{title}</span>
    <span className="card-foot">
      {foot ? <span className="card-where thread-meta" data-snippet>{foot}</span> : <span className="card-where">
        <Icon name="laptop" /><span className="card-device">{device}</span>
        {where && <><Icon name="branch" /><span className="card-branch" title={thread.worktreePath ?? undefined}>{where}</span></>}
      </span>}
      <ScheduleIndicator at={thread.nextScheduledAt} />
      {draft && <span className="thread-draft">{t("threadDraft")}</span>}
      {diff && <span className="card-diff" title={t("threadDiff").replace("{add}", String(diff.additions)).replace("{del}", String(diff.deletions))}>
        {diff.additions > 0 && <span data-add>{`+${compact(diff.additions)}`}</span>}{diff.deletions > 0 && <span data-del>{`−${compact(diff.deletions)}`}</span>}</span>}
      {mark && <span className="card-model" title={text(thread.model) ?? undefined}><ProviderLogo mark={mark} size={13} /></span>}
    </span>
  </>;
}

const compact = (n: number) => n >= 10_000 ? `${Math.round(n / 1000)}k` : n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);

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
