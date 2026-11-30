import { useEffect, useRef, useState } from "react";
import type { ChatThread } from "../data/contract";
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
  pinned?: unknown; isMain?: unknown; kind?: unknown; role?: unknown; device?: unknown;
};

const text = (value: unknown): string | null => {
  if (typeof value === "string") return value.trim() || null;
  if (value && typeof value === "object") {
    const named = (value as { name?: unknown; title?: unknown; label?: unknown });
    return text(named.name ?? named.title ?? named.label);
  }
  return null;
};

const MAIN_TITLES = ["메인 관제", "main control", "main control tower"];

/** The main control thread: flagged by the engine, or titled that way. */
export function isMainThread(thread: ChatThread) {
  const extra = thread as ChatThread & ThreadExtras;
  if (extra.isMain === true || extra.pinned === true || text(extra.kind) === "main" || text(extra.role) === "main") return true;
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

/** List order: the main control thread pinned first, then the rest as the store returns them. */
export function threadOrder(threads: ChatThreadList): string[] {
  if (!Array.isArray(threads)) return [];
  const main = threads.filter(isMainThread);
  return [...main, ...threads.filter((thread) => !main.includes(thread))].map(({ id }) => id);
}

// A small, stable glyph per project, like T3 Code's sidebar rows: the first letter on a tint drawn
// from the speaker palette, so no new colors enter the system.
function projectTint(name: string) {
  let hash = 0;
  for (const char of name) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  return `var(--speaker-${hash % 8})`;
}

function relative(iso: string, lang: string) {
  const ms = Date.now() - new Date(iso).getTime();
  if (!Number.isFinite(ms)) return null;
  const format = new Intl.RelativeTimeFormat(lang, { numeric: "auto", style: "narrow" });
  const minutes = Math.round(ms / 60000);
  if (minutes < 60) return format.format(-Math.max(minutes, 0), "minute");
  const hours = Math.round(minutes / 60);
  if (hours < 24) return format.format(-hours, "hour");
  return format.format(-Math.round(hours / 24), "day");
}

export function ThreadList({ chat, active, onOpen }: {
  chat: ReturnType<typeof useChat>; active: boolean; onOpen: (id: string | null) => void;
}) {
  const { lang, t } = useLanguage();
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const searchInput = useRef<HTMLInputElement>(null);
  useEffect(() => { if (searching) searchInput.current?.focus(); }, [searching]);
  const threads = Array.isArray(chat.threads) ? chat.threads : [];
  const order = threadOrder(chat.threads);
  const byId = new Map(threads.map((thread) => [thread.id, thread]));
  const projectTitles = new Map(chat.projects.map((project) => [project.id, project.title]));
  const needle = query.trim().toLocaleLowerCase(lang);
  const rows = order.map((id) => byId.get(id)!).filter((thread) => {
    if (!needle) return true;
    const extra = thread as ChatThread & ThreadExtras;
    const projectTitle = thread.projectId ? projectTitles.get(thread.projectId) : undefined;
    return [thread.title || t("newChat"), projectTitle ?? text(extra.project) ?? text(extra.projectName) ?? ""].some((value) => value.toLocaleLowerCase(lang).includes(needle));
  });
  return (
    <section className="thread-list" aria-label={t("recentChats")}>
      <header className="thread-list-header">
        <h2>{t("chats")}</h2>
        <button type="button" className="icon-button subtle" aria-label={t(searching ? "closeSearch" : "searchChats")} title={t(searching ? "closeSearch" : "searchChats")}
          onClick={() => { setSearching(!searching); setQuery(""); }}><Icon name={searching ? "close" : "search"} /></button>
        <button type="button" className="icon-button subtle" aria-label={t("newChat")} title={`${t("newChat")} ${t("newChatShortcut")}`}
          onClick={() => { setQuery(""); onOpen(null); }}><Icon name="plus" /></button>
      </header>
      <div className="project-head">
        <h3>{t("projects")}</h3>
        <button type="button" className="icon-button subtle" aria-label={t(chat.addProject ? "addProject" : "addProjectUnavailable")}
          title={t(chat.addProject ? "addProject" : "addProjectUnavailable")} disabled={!chat.addProject}
          onClick={() => { void chat.addProject?.().then((p) => { if (p) onOpen(null); }); }}><Icon name="plus" /></button>
      </div>
      {searching && <input ref={searchInput} type="search" className="thread-search" aria-label={t("searchChatsPlaceholder")}
        placeholder={t("searchChatsPlaceholder")} value={query} onChange={(event) => setQuery(event.target.value)} />}
      {chat.threads === null ? <p className="thread-note" role="status">{t("loading")}</p>
        : chat.threads === "error" ? <div className="thread-note" role="alert"><p>{t("loadError")}</p>
          <button className="button" type="button" onClick={chat.reloadThreads}>{t("tryAgain")}</button></div>
          : rows.length === 0 && chat.projects.length === 0 ? <p className="thread-note">{t(query ? "noChatMatches" : "emptyChats")}</p>
            : <ThreadGroups chat={chat} rows={rows} order={order} active={active} onOpen={onOpen} lang={lang} />}
    </section>
  );
}

type GroupProps = { chat: ReturnType<typeof useChat>; rows: ChatThread[]; order: string[]; active: boolean; onOpen: (id: string | null) => void; lang: string };

/// Threads under their project folders (T3's sidebar), Scratch chats last.
function ThreadGroups({ chat, rows, order, active, onOpen, lang }: GroupProps) {
  const { t } = useLanguage();
  const known = new Set(chat.projects.map(({ id }) => id));
  const groups = [
    ...chat.projects.map((p) => ({ id: p.id as string | null, title: p.title, path: p.workspaceRoot, rows: rows.filter((r) => r.projectId === p.id) })),
    { id: null, title: t("projectScratch"), path: "", rows: rows.filter((r) => !r.projectId || !known.has(r.projectId)) },
  ];
  return <div className="thread-groups">{groups.map((g) => {
    const chosen = chat.target.projectId === g.id;
    return <section key={g.id ?? "scratch"} className="thread-group" aria-label={g.title}>
      <div className="thread-group-head" data-current={chosen || undefined}>
        <span className="thread-group-title" title={g.path || undefined}>{g.title}</span>
        <button type="button" className="icon-button subtle" aria-label={t("newChatInProject").replace("{project}", g.title)}
          title={t("newChatInProject").replace("{project}", g.title)} onClick={() => { chat.newChatIn(g.id); onOpen(null); }}><Icon name="plus" /></button>
      </div>
      {g.rows.length > 0 && <ol className="thread-rows">{g.rows.map((thread) => <ThreadRow key={thread.id} thread={thread} chat={chat} order={order} active={active} onOpen={onOpen} lang={lang} grouped={g.id !== null} />)}</ol>}
    </section>;
  })}</div>;
}

function ThreadRow({ thread, chat, order, active, onOpen, lang, grouped }: { thread: ChatThread; chat: ReturnType<typeof useChat>; order: string[]; active: boolean; onOpen: (id: string | null) => void; lang: string; grouped: boolean }) {
  const { t } = useLanguage();
  const extra = thread as ChatThread & ThreadExtras;
  const main = isMainThread(thread);
  const project = grouped ? null : text(extra.project) ?? text(extra.projectName) ?? projectLabel(text(extra.projectId));
  const running = isRunning(thread);
  const index = order.indexOf(thread.id);
  const title = main && !thread.title.trim() ? t("mainControl") : thread.title || t("newChat");
  const when = relative(text(extra.lastActivity) ?? thread.updatedAt, lang);
  const meta = [running ? t("threadRunning") : null, text(extra.device) ?? t("threadOnMac"),
    text(extra.model) ?? text(extra.provider), running ? null : when].filter(Boolean).join(" · ");
  return <li>
    <button type="button" className="thread-row" aria-current={active && chat.selectedId === thread.id ? "true" : undefined}
      aria-label={title} onClick={() => onOpen(thread.id)} data-main={main || undefined} data-running={running || undefined}>
      <span className="thread-avatar" aria-hidden="true" style={project && !main ? { background: projectTint(project) } : undefined}>
        {main || !project ? <ArcaPet size="nav" /> : project.slice(0, 1).toUpperCase()}
        {running && <span className="thread-live" />}
      </span>
      <span className="thread-stack">
        <span className="thread-project">{main ? <><Icon name="pin" />{t("pinnedThread")}</> : project ?? t("product")}</span>
        <span className="thread-title">{title}</span>
        <span className="thread-meta">{meta}</span>
      </span>
      {index < 9 && <kbd className="thread-kbd" aria-hidden="true">{t("threadShortcut").replace("{n}", String(index + 1))}</kbd>}
    </button>
  </li>;
}
