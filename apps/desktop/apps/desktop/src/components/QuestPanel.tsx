import { useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { ChatAsk, ChatProvider, DesktopData } from "../data/contract";
import { MeetingHandoffContext } from "../data/meetingHandoff";
import { hasMemory, isOverdue, isOwnersPromise, openOwnerPromises } from "../data/memory";
import type { MemoryPromise } from "../data/memory";
import { isChatTurnInProgress, type useChat } from "../data/useChat";
import { useMemoryIndex } from "../data/useMemoryIndex";
import { pollWhileVisible } from "../data/visiblePolling";
import { useLanguage } from "../strings/language";
import { locale, type StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
import { SwiftGlyph } from "./SwiftGlyph";
import "../styles/quest-panel.css";

const USAGE_LABELS: ReadonlyMap<string, StringKey> = new Map([
  ["Session", "questUsageSession"],
  ["Weekly", "questUsageWeekly"],
  ["Monthly", "questUsageMonthly"],
  ["Monthly credit limit", "questUsageMonthlyCredits"],
]);
const STORAGE_KEY = "arcaQuestPanel";
/** How long a checked promise can be unchecked before it is written: the ledger never reopens a closed one. */
const CHECK_MS = 4000;

function readOpen() {
  try { return localStorage.getItem(STORAGE_KEY) !== "closed"; } catch { return true; }
}

function runningThreads({ threads, detail, selectedId, busy }: ReturnType<typeof useChat>) {
  const listed = Array.isArray(threads) ? threads : [];
  const selected = detail ?? listed.find(thread => thread.id === selectedId);
  const workers = listed.filter(thread => thread.id !== selectedId && isChatTurnInProgress(thread));
  if (selected && (busy || isChatTurnInProgress(selected))) workers.unshift(selected);
  return workers;
}

/** Beside the chat: the promises still open, what Arca took on, the chats at work and what is left of each AI plan. */
export function QuestPanel({ data, chat, onOpenChat, onOpenPromise }: {
  data: DesktopData;
  chat: ReturnType<typeof useChat>;
  onOpenChat: (id: string) => void;
  onOpenPromise: (id: string) => void;
}) {
  const { lang, t } = useLanguage();
  const [open, setOpen] = useState(readOpen);
  const memory = open && hasMemory(data) ? data : null;
  const { index, failed: memoryFailed } = useMemoryIndex(memory);
  const ownerName = useContext(MeetingHandoffContext)?.ownerName ?? null;
  // Other people's promises pile up in the index, and a streaming reply renders this panel over and over.
  const promises = useMemo(() => index ? openOwnerPromises(index, new Date(), ownerName) : [], [index, ownerName]);
  const [providers, setProviders] = useState<ChatProvider[]>([]);
  const [asks, setAsks] = useState<ChatAsk[]>([]);
  const { loadThreads } = chat;
  useEffect(() => {
    if (!open) return;
    return pollWhileVisible(() => { void loadThreads(); }, 10000, false);
  }, [open, loadThreads]);
  // What the person asked Arca in chat and is still open, a due date first.
  useEffect(() => {
    const read = data.listOpenAsks;
    if (!open || !read) return;
    let current = true;
    const stop = pollWhileVisible(() => {
      void read().then(rows => { if (current) setAsks(rows); }, () => { if (current) console.warn("Arca Quests could not read the open asks."); });
    }, 10000);
    return () => { current = false; stop(); };
  }, [data, open]);
  useEffect(() => {
    const list = data.listChatProviders;
    if (!open || !list) return;
    let current = true;
    let latest = 0;
    const load = async () => {
      const request = ++latest;
      try {
        const items = await list({ background: true });
        if (current && request === latest) setProviders(items);
      } catch {
        if (current && request === latest) setProviders([]);
      }
    };
    const refresh = () => { void load(); };
    const stop = pollWhileVisible(refresh, 60000);
    window.addEventListener("focus", refresh);
    window.addEventListener("arca:providers-changed", refresh);
    return () => {
      current = false;
      stop();
      window.removeEventListener("focus", refresh);
      window.removeEventListener("arca:providers-changed", refresh);
    };
  }, [data, open]);
  function toggle() {
    const next = !open;
    setOpen(next);
    try { localStorage.setItem(STORAGE_KEY, next ? "open" : "closed"); } catch { /* per-viewer convenience only */ }
  }
  const threads = runningThreads(chat);
  const now = new Date();
  const count = promises.length;
  const newHere = index && !index.entries.length && !index.promises.length && !index.decisions.length && !index.memoryCount;
  const usage = providers.filter(provider => provider.authStatus === "authenticated").flatMap(provider => {
    const windows = provider.usageWindows?.filter(window => !window.resetsAt || Date.parse(window.resetsAt) > now.getTime());
    return windows?.length ? [{ provider, windows }] : [];
  });
  const percent = new Intl.NumberFormat(locale[lang], { style: "percent", maximumFractionDigits: 1 });
  if (!open) {
    return <section className="quest-panel" data-open="false" aria-label={t("quests")}>
      <button type="button" className="quest-toggle" onClick={toggle} aria-expanded="false" aria-label={t("questShow")} title={t("questShow")}>
        <Icon name="sidebarRight" />{count + asks.length > 0 && <span className="quest-count">{count + asks.length}</span>}
      </button>
    </section>;
  }
  return (
    <section className="quest-panel" data-open="true" aria-label={t("quests")}>
      <header className="quest-header">
        <h2>{t("quests")}</h2>
        <button type="button" className="icon-button subtle" onClick={toggle} aria-expanded="true" aria-label={t("questHide")} title={t("questHide")}><Icon name="sidebarRight" /></button>
      </header>
      <QuestSection title={t("questToday")} count={count}>
        {count > 0 && <QuestItems limit={5}>{promises.map(promise => <PromiseItem key={promise.id} promise={promise} overdue={isOverdue(promise, now)}
          mine={index !== null && isOwnersPromise(index, promise, ownerName)} complete={data.completePromise} onOpen={() => onOpenPromise(promise.id)} />)}</QuestItems>}
        {!memory || memoryFailed ? <p className="quest-note">{t("memoryUnavailable")}</p>
          : !index ? <p className="quest-note" role="status">{t("loading")}</p>
            : count === 0 && <p className="quest-note">{t(newHere ? "questTodayNew" : "questTodayEmpty")}</p>}
      </QuestSection>
      {asks.length > 0 && <QuestSection title={t("questAsks")} count={asks.length}>
        <QuestItems limit={6}>{asks.map(ask => <li key={ask.id}>
          <button type="button" className="quest-item" onClick={() => onOpenChat(ask.threadId)}>
            <span className="quest-check"><SwiftGlyph name={ask.overdue ? "alert" : "checklist"} /></span>
            <span className="quest-item-text"><span className="quest-item-title">{ask.action}</span>
              <span className="quest-item-meta" data-overdue={ask.overdue || undefined}>{t(ask.overdue ? "memoryOverdue" : "questAsksMeta")}</span></span>
          </button>
        </li>)}</QuestItems>
      </QuestSection>}
      {/* A failed list says so in the sidebar; this panel only never claims that nothing runs. */}
      <QuestSection title={t("questWorkers")} count={threads.length}>
        {threads.length > 0 ? <ul className="quest-items">
          {threads.map((thread) => <li key={thread.id}><button type="button" className="quest-item" onClick={() => onOpenChat(thread.id)}>
            <span className="quest-live" aria-hidden="true" />
            <span className="quest-item-text"><span className="quest-item-title">{thread.title || t("newChat")}</span>
              <span className="quest-item-meta">{t("threadRunning")}</span></span>
          </button></li>)}
        </ul> : chat.threads !== "error" && <p className="quest-note">{t(chat.threads ? "questWorkersEmpty" : "loading")}</p>}
      </QuestSection>
      {usage.length > 0 && <QuestSection title={t("questUsage")} count={null}>
        <ul className="quest-items">{usage.map(({ provider, windows }) => <li className="quest-usage-provider" key={provider.id}>
          <h4>{provider.name}</h4>
          <dl>{windows.map(window => {
            const label = USAGE_LABELS.get(window.label);
            return <div key={window.id}>
            <dt>{label ? t(label) : window.label}</dt>
            <dd>{t("questUsageRemaining").replace("{percent}", percent.format((100 - window.usedPercent) / 100))}</dd>
            </div>;
          })}</dl>
        </li>)}</ul>
      </QuestSection>}
    </section>
  );
}

/** One promise: a check on the left closes it, the rest of the row opens its page. */
function PromiseItem({ promise, overdue, mine, complete, onOpen }: {
  promise: MemoryPromise; overdue: boolean; mine: boolean; complete: DesktopData["completePromise"]; onOpen: () => void;
}) {
  const { t } = useLanguage();
  const [checked, setChecked] = useState(false);
  const [failed, setFailed] = useState(false);
  const pending = useRef(false);
  useEffect(() => {
    if (!checked || !complete) return;
    const write = () => {
      if (!pending.current) return;
      pending.current = false;
      complete(promise.id).catch(() => { setChecked(false); setFailed(true); });
    };
    const timer = setTimeout(write, CHECK_MS);
    // Leaving the panel writes a waiting check now rather than dropping it.
    return () => { clearTimeout(timer); write(); };
  }, [checked, complete, promise.id]);
  const glyph = <SwiftGlyph name={checked ? "done" : overdue ? "alert" : "checklist"} />;
  return <li className="quest-promise" data-checked={checked || undefined}>
    {complete ? <button type="button" className="quest-check" aria-pressed={checked} aria-label={t("todoCheck").replace("{title}", promise.action)}
      title={t("todoCheck").replace("{title}", promise.action)}
      onClick={() => { pending.current = !checked; setFailed(false); setChecked(!checked); }}>{glyph}</button>
      : <span className="quest-check">{glyph}</span>}
    <button type="button" className="quest-item" onClick={onOpen}>
      <span className="quest-item-text"><span className="quest-item-title">{promise.action}</span>
        <span className="quest-item-meta" data-overdue={failed || overdue || undefined} role={failed ? "alert" : undefined}>
          {t(failed ? "todoFailed" : overdue ? "memoryOverdue" : mine ? "memoryIOwe" : "memoryOwedToMe")}
        </span></span>
    </button>
  </li>;
}

function QuestSection({ title, count, children }: { title: string; count: number | null; children: ReactNode }) {
  return (
    <section className="quest-section">
      <div className="quest-section-header">
        <h3>{title}</h3>
        {count !== null && count > 0 && <span className="quest-count">{count}</span>}
      </div>
      {children}
    </section>
  );
}

/** The first `limit` rows, and the rest on request. */
function QuestItems({ limit, children }: { limit: number; children: ReactNode[] }) {
  const { t } = useLanguage();
  const [all, setAll] = useState(false);
  return <>
    <ul className="quest-items">{all ? children : children.slice(0, limit)}</ul>
    {!all && children.length > limit && <button type="button" className="text-button" onClick={() => setAll(true)}>{t("memoryShowMore")}</button>}
  </>;
}
