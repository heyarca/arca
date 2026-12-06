import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import type { ChatAsk, ChatProvider, DesktopData } from "../data/contract";
import { nativeHarnessData } from "../data/harness";
import type { HarnessData, RunListItem, RunState } from "../data/harness";
import { hasMemory, isOverdue, openOwnerPromises } from "../data/memory";
import { samples } from "../data/samples";
import { isChatTurnInProgress, type useChat } from "../data/useChat";
import { useMemoryIndex } from "../data/useMemoryIndex";
import { pollWhileVisible } from "../data/visiblePolling";
import { useLanguage } from "../strings/language";
import { locale, type StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
import { runStateKey } from "./runs/labels";
import { Sample } from "./Sample";
import { SwiftGlyph } from "./SwiftGlyph";
import "../styles/quest-panel.css";

const NEEDS_YOU: readonly RunState[] = ["awaitingApproval", "needsReconciliation", "failed"];
const WORKING: readonly RunState[] = ["accepted", "queued", "running"];
const USAGE_LABELS: ReadonlyMap<string, StringKey> = new Map([
  ["Session", "questUsageSession"],
  ["Weekly", "questUsageWeekly"],
  ["Monthly", "questUsageMonthly"],
  ["Monthly credit limit", "questUsageMonthlyCredits"],
]);
const STORAGE_KEY = "arcaQuestPanel";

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

export function QuestPanel({ data, harness = nativeHarnessData, chat, onOpenActions, onOpenChat, onOpenPromise }: {
  data: DesktopData;
  harness?: Pick<HarnessData, "listRuns">;
  chat: ReturnType<typeof useChat>;
  onOpenActions: () => void;
  onOpenChat: (id: string) => void;
  onOpenPromise: (id: string) => void;
}) {
  const { lang, t } = useLanguage();
  const [open, setOpen] = useState(readOpen);
  const memory = open && hasMemory(data) ? data : null;
  const { index, failed: memoryFailed } = useMemoryIndex(memory);
  const [providers, setProviders] = useState<ChatProvider[]>([]);
  const [runs, setRuns] = useState<RunListItem[] | "error" | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [asks, setAsks] = useState<ChatAsk[]>([]);
  const { loadThreads } = chat;
  useEffect(() => {
    if (!open) return;
    return pollWhileVisible(() => { void loadThreads(); }, 10000, false);
  }, [open, loadThreads]);
  useEffect(() => {
    if (!open) return;
    let current = true;
    let reading = false;
    const load = async () => {
      if (reading) return;
      reading = true;
      try {
        const items = await harness.listRuns();
        if (current) setRuns(items);
      } catch {
        if (current) {
          console.warn("Arca Quests could not read the run list.");
          setRuns(previous => previous ?? "error");
        }
      } finally { reading = false; }
    };
    const stop = pollWhileVisible(() => { void load(); }, 10000);
    return () => { current = false; stop(); };
  }, [open, harness, attempt]);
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
  const list = Array.isArray(runs) ? runs : [];
  const needsYou = list.filter(({ run }) => NEEDS_YOU.includes(run.state));
  const workers = list.filter(({ run }) => WORKING.includes(run.state));
  const threads = runningThreads(chat);
  const now = new Date();
  const promises = index ? openOwnerPromises(index, now) : [];
  const count = promises.length + needsYou.length;
  const visiblePromises = promises.slice(0, needsYou.length ? 4 : 5);
  const visibleRuns = needsYou.slice(0, 5 - visiblePromises.length);
  const showSample = !memory || (index && !index.entries.length && !index.promises.length
    && !index.decisions.length && !index.memoryCount);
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
      <QuestSection title={t("questToday")} count={count}
        action={<button type="button" className="text-button" onClick={onOpenActions}>{t("questAll")}</button>}>
        {count > 0 && <ul className="quest-items">
          {visiblePromises.map(promise => {
            const overdue = isOverdue(promise, now);
            return <li key={promise.id}>
              <button type="button" className="quest-item" onClick={() => onOpenPromise(promise.id)}>
                <span className="quest-check"><SwiftGlyph name={overdue ? "alert" : "checklist"} /></span>
                <span className="quest-item-text"><span className="quest-item-title">{promise.action}</span>
                  <span className="quest-item-meta" data-overdue={overdue || undefined}>
                    {t(overdue ? "memoryOverdue" : promise.promisorId === index?.ownerId ? "memoryIOwe" : "memoryOwedToMe")}
                  </span></span>
              </button>
            </li>;
          })}
          {visibleRuns.map(({ run, title }) => <li key={run.runId}>
            <button type="button" className="quest-item" onClick={onOpenActions}>
              <span className="quest-check" aria-hidden="true"><SwiftGlyph name={run.state === "failed" ? "alert" : "mail"} /></span>
              <span className="quest-item-text"><span className="quest-item-title">{title || t(runStateKey[run.state])}</span>
                <span className="quest-item-meta">{t(runStateKey[run.state])}</span></span>
            </button>
          </li>)}
        </ul>}
        {count === 0 && showSample && Array.isArray(runs) && <Sample hint={t("questSampleHint")} label={t("questToday")}>
          <div className="quest-item">
            <span className="quest-check"><SwiftGlyph name="checklist" /></span>
            <span className="quest-item-text"><span className="quest-item-title">{samples(lang).day.promise}</span>
              <span className="quest-item-meta">{t("memoryIOwe")}</span></span>
          </div>
        </Sample>}
        {count === 0 && !showSample && Array.isArray(runs) && index && <p className="quest-note">{t("questTodayEmpty")}</p>}
        {count === 0 && (runs === null || (memory && !index && !memoryFailed)) && <p className="quest-note" role="status">{t("loading")}</p>}
        {memoryFailed && <p className="quest-note">{t("memoryUnavailable")}</p>}
        {runs === "error" && <button type="button" className="text-button" onClick={() => setAttempt(n => n + 1)}>{t("tryAgain")}</button>}
      </QuestSection>
      {asks.length > 0 && <QuestSection title={t("questAsks")} count={asks.length}>
        <ul className="quest-items">{asks.slice(0, 6).map(ask => <li key={ask.id}>
          <button type="button" className="quest-item" onClick={() => onOpenChat(ask.threadId)}>
            <span className="quest-check"><SwiftGlyph name={ask.overdue ? "alert" : "checklist"} /></span>
            <span className="quest-item-text"><span className="quest-item-title">{ask.action}</span>
              <span className="quest-item-meta" data-overdue={ask.overdue || undefined}>{t(ask.overdue ? "memoryOverdue" : "questAsksMeta")}</span></span>
          </button>
        </li>)}</ul>
      </QuestSection>}
      <QuestSection title={t("questWorkers")} count={workers.length + threads.length}>
        {workers.length + threads.length === 0 ? runs === "error" ? null : <p className="quest-note">{runs === null ? t("loading") : t("questWorkersEmpty")}</p>
          : <ul className="quest-items">
            {threads.map((thread) => <li key={thread.id}><button type="button" className="quest-item" onClick={() => onOpenChat(thread.id)}>
              <span className="quest-live" aria-hidden="true" />
              <span className="quest-item-text"><span className="quest-item-title">{thread.title || t("newChat")}</span>
                <span className="quest-item-meta">{t("threadRunning")}</span></span>
            </button></li>)}
            {workers.map(({ run, title }) => <li key={run.runId}><button type="button" className="quest-item" onClick={onOpenActions}>
              <span className="quest-live" aria-hidden="true" data-state={run.state} />
              <span className="quest-item-text"><span className="quest-item-title">{title || t(runStateKey[run.state])}</span>
                <span className="quest-item-meta">{t(runStateKey[run.state])}</span></span>
            </button></li>)}
          </ul>}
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

function QuestSection({ title, count, action, children }: { title: string; count: number | null; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="quest-section">
      <div className="quest-section-header">
        <h3>{title}</h3>
        {count !== null && count > 0 && <span className="quest-count">{count}</span>}
        {action}
      </div>
      {children}
    </section>
  );
}
