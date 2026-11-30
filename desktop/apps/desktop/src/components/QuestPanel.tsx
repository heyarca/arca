import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import type { ChatThread } from "../data/contract";
import { nativeHarnessData } from "../data/harness";
import type { HarnessData, RunListItem, RunState } from "../data/harness";
import type { useChat } from "../data/useChat";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
import { runStateKey } from "./runs/labels";
import { SwiftGlyph } from "./SwiftGlyph";
import "../styles/quest-panel.css";

// The quiet quest panel beside the chat: what needs you today (the old Actions tab), the workers
// Arca has running, and AI usage. Everything is read from real sources; a section without one
// says so instead of showing numbers.
const NEEDS_YOU: readonly RunState[] = ["awaitingApproval", "needsReconciliation", "failed"];
const WORKING: readonly RunState[] = ["accepted", "queued", "running"];
const STORAGE_KEY = "arcaQuestPanel";

function readOpen() {
  try { return localStorage.getItem(STORAGE_KEY) !== "closed"; } catch { return true; }
}

function runningThreads(threads: ReturnType<typeof useChat>["threads"]): ChatThread[] {
  if (!Array.isArray(threads)) return [];
  return threads.filter((thread) => {
    const status = (thread as ChatThread & { status?: unknown }).status;
    return typeof status === "string" && ["running", "working", "streaming", "busy", "starting"].includes(status.toLowerCase());
  });
}

export function QuestPanel({ harness = nativeHarnessData, chat, onOpenActions, onOpenChat }: {
  harness?: HarnessData; chat: ReturnType<typeof useChat>; onOpenActions: () => void; onOpenChat: (id: string) => void;
}) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(readOpen);
  const [runs, setRuns] = useState<RunListItem[] | "error" | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let current = true;
    let latest = 0;
    const load = () => {
      const request = ++latest;
      void Promise.resolve().then(() => harness.listRuns()).then(
        (items) => { if (current && request === latest) setRuns(items); },
        (error: unknown) => {
          console.warn("Arca quests: the run list could not be read", error);
          if (current && request === latest) setRuns("error");
        },
      );
    };
    load();
    window.addEventListener("focus", load);
    return () => { current = false; window.removeEventListener("focus", load); };
  }, [harness, attempt]);
  function toggle() {
    const next = !open;
    setOpen(next);
    try { localStorage.setItem(STORAGE_KEY, next ? "open" : "closed"); } catch { /* per-viewer convenience only */ }
  }
  const list = Array.isArray(runs) ? runs : [];
  const today = list.filter(({ run }) => NEEDS_YOU.includes(run.state));
  const workers = list.filter(({ run }) => WORKING.includes(run.state));
  const threads = runningThreads(chat.threads);
  const count = today.length;
  if (!open) {
    return <section className="quest-panel" data-open="false" aria-label={t("quests")}>
      <button type="button" className="quest-toggle" onClick={toggle} aria-expanded="false" aria-label={t("questShow")} title={t("questShow")}>
        <Icon name="sidebarRight" />{count > 0 && <span className="quest-count">{count}</span>}
      </button>
    </section>;
  }
  return (
    <section className="quest-panel" data-open="true" aria-label={t("quests")}>
      <header className="quest-header">
        <h2>{t("quests")}</h2>
        <button type="button" className="icon-button subtle" onClick={toggle} aria-expanded="true" aria-label={t("questHide")} title={t("questHide")}><Icon name="sidebarRight" /></button>
      </header>
      <QuestSection title={t("questToday")} count={!Array.isArray(runs) ? null : today.length}
        action={<button type="button" className="text-button" onClick={onOpenActions}>{t("questAll")}</button>}>
        {runs === "error" ? <button type="button" className="text-button" onClick={() => setAttempt(n => n + 1)}>{t("tryAgain")}</button>
          : runs === null ? <p className="quest-note" role="status">{t("loading")}</p>
            : today.length === 0 ? <p className="quest-note">{t("questTodayEmpty")}</p>
              : <ul className="quest-items">{today.map(({ run, title }) => <li key={run.runId}>
                <button type="button" className="quest-item" onClick={onOpenActions}>
                  <span className="quest-check" data-state={run.state} aria-hidden="true">{run.state === "failed" ? <SwiftGlyph name="alert" /> : <SwiftGlyph name="mail" />}</span>
                  <span className="quest-item-text"><span className="quest-item-title">{title || t(runStateKey[run.state])}</span>
                    <span className="quest-item-meta">{t(runStateKey[run.state])}</span></span>
                </button>
              </li>)}</ul>}
      </QuestSection>
      <QuestSection title={t("questWorkers")} count={!Array.isArray(runs) ? null : workers.length + threads.length}>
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
                <span className="quest-item-meta">{t(runStateKey[run.state] as StringKey)}</span></span>
            </button></li>)}
          </ul>}
      </QuestSection>
      <QuestSection title={t("questUsage")} count={null}>
        <p className="quest-note">{t("questUsageEmpty")}</p>
      </QuestSection>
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
