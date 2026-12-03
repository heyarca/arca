import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { useRegisterCommands } from "../data/commandPalette";
import type { ChatThread, ThreadSearchHit } from "../data/contract";
import type { ChatThreadList, useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { Icon } from "./Icon";
import "../styles/thread-list.css";

// The T3 Code-style thread sidebar under Chat. The engine worker adds optional fields to the chat
// thread (project, provider, model, status, lastActivity); every one is read defensively, so a
// thread without them still renders as a plain Arca chat on this Mac.
type ThreadExtras = {
  project?: unknown; projectId?: unknown; projectName?: unknown; provider?: unknown; model?: unknown; status?: unknown; lastActivity?: unknown;
  isMain?: unknown; kind?: unknown; role?: unknown; device?: unknown;
};
type Chat = ReturnType<typeof useChat>;

const text = (value: unknown): string | null => {
  if (typeof value === "string") return value.trim() || null;
  if (value && typeof value === "object") {
    const named = (value as { name?: unknown; title?: unknown; label?: unknown });
    return text(named.name ?? named.title ?? named.label);
  }
  return null;
};

const MAIN_TITLES = ["메인 관제", "main control", "main control tower"];

/** The daemon's reserved read-only Briefings conversation. */
export function isBriefingThread(thread: ChatThread) {
  return thread.briefing === true || thread.id === "arca-briefings";
}

/** The main control thread: flagged by the engine, or titled that way. */
export function isMainThread(thread: ChatThread) {
  const extra = thread as ChatThread & ThreadExtras;
  if (extra.isMain === true || text(extra.kind) === "main" || text(extra.role) === "main") return true;
  const title = thread.title.trim().toLocaleLowerCase();
  return MAIN_TITLES.some((name) => title === name || title.startsWith(`${name} `) || title.startsWith(`${name}(`));
}

// The engine reports a project id; ids that only name the scratch project are not a project to show.
function projectLabel(id: string | null) {
  if (!id || /scratch|default|^[0-9a-f-]{20,}$/i.test(id)) return null;
  return id.split(/[/\\]/).filter(Boolean).at(-1) ?? null;
}

function isRunning(thread: ChatThread) {
  const status = text((thread as ChatThread & ThreadExtras).status)?.toLowerCase();
  return status === "running" || status === "working" || status === "streaming" || status === "busy" || status === "starting" || status === "pending";
}

const timestamp = (thread: ChatThread) => Date.parse(thread.lastActivity ?? thread.updatedAt) || 0;
const newest = (a: ChatThread, b: ChatThread) => timestamp(b) - timestamp(a);
const isSystem = (thread: ChatThread) => thread.system || isMainThread(thread) || isBriefingThread(thread);

function visibleThreads(threads: ChatThread[]) {
  const unique = new Map<string, ChatThread>();
  for (const thread of [...threads].sort(newest)) {
    if ((thread.empty !== true || isRunning(thread) || isSystem(thread)) && !unique.has(thread.id)) unique.set(thread.id, thread);
  }
  return [...unique.values()];
}

export function groupThreads(threads: ChatThread[], projectIds: string[]) {
  const rows = visibleThreads(threads.filter(thread => !thread.archived));
  const projects = new Map<string, ChatThread[]>(projectIds.map(id => [id, []]));
  const scratch: ChatThread[] = [];
  const pinned: ChatThread[] = [];
  const system: ChatThread[] = [];
  for (const thread of rows) {
    if (isSystem(thread)) system.push(thread);
    else if (thread.pinned) pinned.push(thread);
    else (projects.get(thread.projectId ?? "") ?? scratch).push(thread);
  }
  const projectTime = (id: string) => {
    const first = projects.get(id)?.[0];
    return first ? timestamp(first) : 0;
  };
  const projectOrder = [...projects.keys()].sort((a, b) => projectTime(b) - projectTime(a));
  return { projects, projectOrder, scratch, pinned, system };
}

export function threadOrder(threads: ChatThreadList, projectIds: string[] = []): string[] {
  if (!Array.isArray(threads)) return [];
  const { projects, projectOrder, scratch, pinned, system } = groupThreads(threads, projectIds);
  return [...system, ...pinned, ...projectOrder.flatMap(id => projects.get(id) ?? []), ...scratch].map(({ id }) => id);
}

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

type Menu = { id: string; x: number; y: number };
/** `count` is null when the thread could not be read. */
type Archiving = { id: string; count: number | null };
type RowState = {
  menu: Menu | null; setMenu: (menu: Menu | null) => void;
  renaming: string | null; setRenaming: (id: string | null) => void;
  confirming: string | null; setConfirming: (id: string | null) => void;
  /** Archive asks first when it would stop runs: the thread and how many. */
  archiving: Archiving | null; setArchiving: (value: Archiving | null) => void;
};

export function ThreadList({ chat, active, onOpen }: {
  chat: Chat; active: boolean; onOpen: (id: string | null) => void;
}) {
  const { lang, t } = useLanguage();
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [archiving, setArchiving] = useState<Archiving | null>(null);
  const [showArchived, setShowArchived] = useState(false);
  const rowState: RowState = { menu, setMenu, renaming, setRenaming, confirming, setConfirming, archiving, setArchiving };
  const searchInput = useRef<HTMLInputElement>(null);
  useEffect(() => { if (searching) searchInput.current?.focus(); }, [searching]);
  // ⌘F searches chats (T3), here and in message text.
  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey || event.key.toLowerCase() !== "f") return;
      event.preventDefault();
      setSearching(true);
      searchInput.current?.focus();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active]);
  useRegisterCommands("threads", active ? [{ id: "search-chats", label: t("searchChats"), shortcut: t("searchShortcut"),
    run: () => { setSearching(true); searchInput.current?.focus(); } }] : []);
  const messageSearch = useMessageSearch(chat.searchMessages, query);
  const threads = Array.isArray(chat.threads) ? chat.threads : [];
  const projectIds = chat.projects.map(({ id }) => id);
  const order = threadOrder(chat.threads, projectIds);
  const byId = new Map(visibleThreads(threads.filter(thread => !thread.archived)).map(thread => [thread.id, thread]));
  const projectTitles = new Map(chat.projects.map((project) => [project.id, project.title]));
  const needle = query.trim().toLocaleLowerCase(lang);
  const rows = order.map((id) => byId.get(id)!).filter((thread) => {
    if (!needle) return true;
    if (messageSearch.hits.has(thread.id)) return true;
    const extra = thread as ChatThread & ThreadExtras;
    const projectTitle = thread.projectId ? projectTitles.get(thread.projectId) : undefined;
    return [thread.title || t("newChat"), projectTitle ?? text(extra.project) ?? text(extra.projectName) ?? ""].some((value) => value.toLocaleLowerCase(lang).includes(needle));
  });
  const groupProps = { chat, order, active, onOpen, lang, rowState, snippets: messageSearch.hits };
  const groups = groupThreads(rows, projectIds);
  const archived = Array.isArray(chat.archived) ? visibleThreads(chat.archived) : [];
  return (
    <section className="thread-list" aria-label={t("recentChats")}>
      <header className="thread-list-header">
        <h2>{t("chats")}</h2>
        <button type="button" className="icon-button subtle" aria-label={t("searchChats")} title={`${t("searchChats")} ${t("searchShortcut")}`}
          onClick={() => { setSearching(true); searchInput.current?.focus(); }}><Icon name="search" /></button>
        <button type="button" className="icon-button subtle" aria-label={t("newChat")} title={`${t("newChat")} ${t("newChatShortcut")}`}
          onClick={() => { setQuery(""); onOpen(null); }}><Icon name="plus" /></button>
      </header>
      {searching && <div className="thread-search-field"><input ref={searchInput} type="search" className="thread-search" aria-label={t("searchChatsPlaceholder")}
        placeholder={t("searchChatsPlaceholder")} value={query} onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => { if (event.key === "Escape") { setSearching(false); setQuery(""); } }} />
        <button type="button" className="thread-search-clear" aria-label={t("closeSearch")} onClick={() => { setSearching(false); setQuery(""); }}><Icon name="close" /></button>
      </div>}
      <div className="thread-scroll">
      {groups.system.length > 0 && <section className="thread-group" aria-label={t("systemChats")}>
        <div className="thread-group-head"><span className="thread-group-title">{t("systemChats")}</span></div>
        <ol className="thread-rows">{groups.system.map(thread => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} />)}</ol>
      </section>}
      {groups.pinned.length > 0 && <section className="thread-group thread-pinned" aria-label={t("pinnedThread")}>
        <ol className="thread-rows">{groups.pinned.map((thread) => <ThreadRow key={thread.id} {...groupProps} thread={thread} grouped={false} />)}</ol>
      </section>}
      <div className="project-head">
        <h3>{t("projects")}</h3>
        <button type="button" className="icon-button subtle" aria-label={t(chat.addProject ? "addProject" : "addProjectUnavailable")}
          title={t(chat.addProject ? "addProject" : "addProjectUnavailable")} disabled={!chat.addProject}
          onClick={() => { void chat.addProject?.().then((p) => { if (p) onOpen(null); }); }}><Icon name="plus" /></button>
      </div>
      {searching && messageSearch.searching && <p className="thread-note" role="status">{t("searchMessagesHint")}</p>}
      {chat.actionFailed && <p className="thread-note" role="alert">{t("threadActionError")}</p>}
      {chat.keptWorktree && <div className="thread-note" role="status"><p>{t("worktreeKept").replace("{path}", chat.keptWorktree)}</p>
        <button className="button" type="button" onClick={chat.dismissKeptWorktree}>{t("closeSheet")}</button></div>}
      {chat.threads === null ? <p className="thread-note" role="status">{t("loading")}</p>
        : chat.threads === "error" ? <div className="thread-note" role="alert"><p>{t("loadError")}</p>
          <button className="button" type="button" onClick={chat.reloadThreads}>{t("tryAgain")}</button></div>
          : rows.length === 0 && chat.projects.length === 0 ? <p className="thread-note">{t(query ? "noChatMatches" : "emptyChats")}</p>
            : <ThreadGroups {...groupProps} groups={groups} />}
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
      </div>
      {menu && <ThreadMenu chat={chat} menu={menu} rowState={rowState} />}
    </section>
  );
}

type GroupProps = { chat: Chat; order: string[]; active: boolean; onOpen: (id: string | null) => void; lang: string; rowState: RowState; snippets: Map<string, string> };

function ThreadGroups({ groups: grouped, ...props }: GroupProps & { groups: ReturnType<typeof groupThreads> }) {
  const { chat } = props;
  const { t } = useLanguage();
  const [menu, setMenu] = useState<Menu | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const manageable = Boolean(chat.renameProject || chat.removeProject || chat.moveProject || chat.revealProject);
  const byId = new Map(chat.projects.map(project => [project.id, project]));
  const groups = [
    ...grouped.projectOrder.flatMap(id => {
      const project = byId.get(id);
      return project ? [{ id: project.id, title: project.title, path: project.workspaceRoot, rows: grouped.projects.get(id) ?? [] }] : [];
    }),
    { id: null, title: t("projectScratch"), path: "", rows: grouped.scratch },
  ];
  return <div className="thread-groups">
    {groups.map((g) => {
      const chosen = chat.target.projectId === g.id;
      return <section key={g.id ?? "scratch"} className="thread-group" aria-label={g.title}>
        <div className="thread-group-head" data-current={chosen || undefined}
          onContextMenu={(event) => { if (!g.id || !manageable) return; event.preventDefault(); setMenu({ id: g.id, x: event.clientX, y: event.clientY }); }}>
          {g.id && renaming === g.id ? <RenameField title={g.title}
            onDone={(next) => { setRenaming(null); if (next && next !== g.title) void chat.renameProject?.(g.id!, next); }} />
            : <span className="thread-group-title" title={g.path || undefined}
              onDoubleClick={() => { if (g.id && chat.renameProject) setRenaming(g.id); }}>{g.title}</span>}
          {g.id && manageable && <button type="button" className="icon-button subtle project-more" aria-label={t("projectActions").replace("{project}", g.title)}
            title={t("projectActions").replace("{project}", g.title)} aria-haspopup="menu"
            onClick={(event) => { const box = event.currentTarget.getBoundingClientRect(); setMenu({ id: g.id!, x: box.left, y: box.bottom + 4 }); }}><Icon name="more" /></button>}
          <button type="button" className="icon-button subtle" aria-label={t("newChatInProject").replace("{project}", g.title)}
            title={t("newChatInProject").replace("{project}", g.title)} onClick={() => { chat.newChatIn(g.id); props.onOpen(null); }}><Icon name="plus" /></button>
        </div>
        {g.id && removing === g.id && <div className="thread-confirm" role="alertdialog" aria-label={t("projectRemove")}>
          <p>{t("projectRemoveConfirm").replace("{project}", g.title)}</p>
          <div>
            <button type="button" className="button" onClick={() => setRemoving(null)}>{t("cancel")}</button>
            <button type="button" className="button danger" autoFocus onClick={() => { setRemoving(null); void chat.removeProject?.(g.id!); }}>{t("projectRemove")}</button>
          </div>
        </div>}
        {g.rows.length > 0 && <ol className="thread-rows">{g.rows.map((thread) => <ThreadRow key={thread.id} {...props} thread={thread} grouped={g.id !== null} />)}</ol>}
      </section>;
    })}
    {menu && <ProjectMenu chat={chat} menu={menu} close={setMenu}
      onRename={(id) => setRenaming(id)} onRemove={(id) => setRemoving(id)} />}
  </div>;
}

function ThreadRow({ thread, chat, order, active, onOpen, lang, grouped, rowState, snippets, archived = false }: GroupProps & { thread: ChatThread; grouped: boolean; archived?: boolean }) {
  const { t } = useLanguage();
  const extra = thread as ChatThread & ThreadExtras;
  const main = isMainThread(thread);
  const project = grouped ? null : text(extra.project) ?? text(extra.projectName) ?? thread.projectTitle ?? projectLabel(text(extra.projectId));
  const running = isRunning(thread);
  const index = archived ? -1 : order.indexOf(thread.id);
  const title = main && !thread.title.trim() ? t("mainControl")
    : isBriefingThread(thread) && !thread.title.trim() ? t("briefingChatTitle")
      : thread.title || t("newChat");
  const when = relative(text(extra.lastActivity) ?? thread.updatedAt, lang);
  const snippet = snippets.get(thread.id);
  const meta = snippet ?? [running ? t("threadRunning") : null, text(extra.device) ?? t("threadOnMac"),
    text(extra.model) ?? text(extra.provider), running ? null : when].filter(Boolean).join(" · ");
  // The reserved Briefings thread is read-only: the daemon rejects its management.
  const manageable = Boolean(chat.manage) && !isSystem(thread);
  const openMenu = (x: number, y: number) => { if (manageable) rowState.setMenu({ id: thread.id, x, y }); };
  if (rowState.renaming === thread.id) return <li><RenameField title={thread.title}
    onDone={(next) => { rowState.setRenaming(null); if (next && next !== thread.title) void chat.manage?.(thread.id, { action: "rename", title: next }); }} /></li>;
  return <li>
    <button type="button" className="thread-row" aria-current={active && chat.selectedId === thread.id ? "true" : undefined}
      aria-label={title} onClick={() => onOpen(thread.id)} data-main={main || undefined} data-running={running || undefined} data-archived={archived || undefined} data-briefing={isBriefingThread(thread) || undefined}
      aria-haspopup={manageable ? "menu" : undefined}
      onContextMenu={(event) => { if (!manageable) return; event.preventDefault(); openMenu(event.clientX, event.clientY); }}
      onKeyDown={(event: ReactKeyboardEvent<HTMLButtonElement>) => {
        if (!(event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey))) return;
        event.preventDefault();
        const box = event.currentTarget.getBoundingClientRect();
        openMenu(box.left + 24, box.bottom);
      }}>
      <span className="thread-avatar" aria-hidden="true" data-letter={project && !main ? true : undefined}>
        {main || !project ? <ArcaPet size="nav" /> : project.slice(0, 1).toUpperCase()}
        {running && <span className="thread-live" />}
      </span>
      <span className="thread-stack">
        <span className="thread-project">{main || thread.pinned ? <><Icon name="pin" />{t("pinnedThread")}</> : project ?? t("product")}</span>
        <span className="thread-title" onDoubleClick={(event) => { if (!manageable) return; event.preventDefault(); rowState.setRenaming(thread.id); }}>{title}</span>
        <span className="thread-meta" data-snippet={snippet ? true : undefined}>{meta}</span>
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
        <button type="button" className="button danger" autoFocus onClick={() => { rowState.setArchiving(null); void chat.manage?.(thread.id, { action: "archive" }); }}>{t("threadArchiveAnyway")}</button>
      </div>
    </div>}
  </li>;
}

/** Archiving cancels the thread's running and queued runs, so it asks first when there are any. */
async function archive(chat: Chat, thread: ChatThread, rowState: RowState) {
  // An unreadable thread is asked about too; a wrong "nothing runs" would lose work.
  const count = await chat.runsToCancel(thread.id).catch(() => null);
  if (count !== 0) rowState.setArchiving({ id: thread.id, count });
  else void chat.manage?.(thread.id, { action: "archive" });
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

function ThreadMenu({ chat, menu, rowState }: { chat: Chat; menu: Menu; rowState: RowState }) {
  const { t } = useLanguage();
  const ref = useRef<HTMLDivElement>(null);
  const thread = (Array.isArray(chat.threads) ? chat.threads : []).find(({ id }) => id === menu.id)
    ?? (Array.isArray(chat.archived) ? chat.archived : []).find(({ id }) => id === menu.id);
  const close = rowState.setMenu;
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const onPointer = (event: PointerEvent) => { if (!ref.current?.contains(event.target as Node)) close(null); };
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); close(null); } };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("pointerdown", onPointer); window.removeEventListener("keydown", onKey); };
  }, [close]);
  if (!thread) return null;
  const pick = (run: () => void) => () => { close(null); run(); };
  const items = thread.archived
    ? [{ key: "threadUnarchive" as const, run: () => void chat.manage?.(thread.id, { action: "unarchive" }) }]
    : [
      { key: "threadRename" as const, run: () => rowState.setRenaming(thread.id) },
      { key: thread.pinned ? "threadUnpin" as const : "threadPin" as const, run: () => void chat.manage?.(thread.id, { action: thread.pinned ? "unpin" : "pin" }) },
      { key: "threadArchive" as const, run: () => void archive(chat, thread, rowState) },
    ];
  // Arrow keys move between items (WAI-ARIA menu).
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const buttons = [...(ref.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(at + (event.key === "ArrowDown" ? 1 : buttons.length - 1)) % buttons.length]?.focus();
  };
  return <div ref={ref} className="thread-menu" role="menu" aria-label={t("threadActions").replace("{title}", thread.title || t("newChat"))} onKeyDown={onKeyDown}
    style={{ top: Math.min(menu.y, window.innerHeight - 180), left: Math.min(menu.x, window.innerWidth - 200) }}>
    {items.map((item) => <button key={item.key} type="button" role="menuitem" onClick={pick(item.run)}>{t(item.key)}</button>)}
    <button type="button" role="menuitem" data-danger="true" onClick={pick(() => rowState.setConfirming(thread.id))}>{t("threadDelete")}</button>
  </div>;
}

/** A project's menu (T3's project row menu): rename, change folder, show in Finder, take off the list. */
function ProjectMenu({ chat, menu, close, onRename, onRemove }: {
  chat: Chat; menu: Menu; close: (menu: Menu | null) => void; onRename: (id: string) => void; onRemove: (id: string) => void;
}) {
  const { t } = useLanguage();
  const ref = useRef<HTMLDivElement>(null);
  const project = chat.projects.find(({ id }) => id === menu.id);
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const onPointer = (event: PointerEvent) => { if (!ref.current?.contains(event.target as Node)) close(null); };
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); close(null); } };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => { window.removeEventListener("pointerdown", onPointer); window.removeEventListener("keydown", onKey); };
  }, [close]);
  if (!project) return null;
  const id = project.id;
  const items = [
    chat.renameProject && { key: "projectRename" as const, run: () => onRename(id) },
    chat.moveProject && { key: "projectMove" as const, run: () => void chat.moveProject!(id) },
    chat.revealProject && { key: "projectReveal" as const, run: () => void chat.revealProject!(id).catch(() => undefined) },
  ].filter((item) => item !== undefined);
  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const buttons = [...(ref.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(at + (event.key === "ArrowDown" ? 1 : buttons.length - 1)) % buttons.length]?.focus();
  };
  return <div ref={ref} className="thread-menu" role="menu" aria-label={t("projectActions").replace("{project}", project.title)} onKeyDown={onKeyDown}
    style={{ top: Math.min(menu.y, window.innerHeight - 180), left: Math.min(menu.x, window.innerWidth - 200) }}>
    {items.map((item) => <button key={item.key} type="button" role="menuitem" onClick={() => { close(null); item.run(); }}>{t(item.key)}</button>)}
    {chat.removeProject && <button type="button" role="menuitem" data-danger="true" onClick={() => { close(null); onRemove(id); }}>{t("projectRemove")}</button>}
  </div>;
}
