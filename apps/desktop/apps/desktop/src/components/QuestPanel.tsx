import { useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { ChatAsk, ChatProvider, DesktopData } from "../data/contract";
import { MeetingHandoffContext } from "../data/meetingHandoff";
import { hasMemory, isOverdue, isOwnersPromise, openOwnerPromises } from "../data/memory";
import type { MemoryPromise } from "../data/memory";
import { useMemoryIndex } from "../data/useMemoryIndex";
import { pollWhileVisible } from "../data/visiblePolling";
import { useLanguage } from "../strings/language";
import { locale, type StringKey } from "../strings/catalog";
import { Icon } from "./Icon";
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
  try { return localStorage.getItem(STORAGE_KEY) === "open"; } catch { return false; }
}

/** Beside the chat, opened from its corner: the promises still open, what Arca took on, and what is left of each AI plan. */
export function QuestPanel({ data, onOpenChat, onOpenPromise, onOpenRecording }: {
  data: DesktopData;
  onOpenChat: (id: string) => void;
  onOpenPromise: (id: string) => void;
  onOpenRecording: (id: string) => void;
}) {
  const { lang, t } = useLanguage();
  const [open, setOpen] = useState(readOpen);
  const memory = open && hasMemory(data) ? data : null;
  const { index, failed: memoryFailed } = useMemoryIndex(memory);
  const ownerName = useContext(MeetingHandoffContext)?.ownerName ?? null;
  // A promise becomes overdue without a change to the index, so the order follows the clock too.
  const [minute, setMinute] = useState(() => Date.now());
  useEffect(() => open ? pollWhileVisible(() => setMinute(Date.now()), 60_000) : undefined, [open]);
  // Other people's promises pile up in the index, and a streaming reply renders this panel over and over.
  const promises = useMemo(() => index ? openOwnerPromises(index, new Date(minute), ownerName) : [], [index, ownerName, minute]);
  const unclearRecordings = useMemo(() => {
    const groups = new Map<string, { id: string; title: string | null; count: number }>();
    for (const p of index?.promises ?? []) {
      const id = p.source?.meetingId;
      if (!id || !p.unclearWhose || (p.status !== "open" && p.status !== "snoozed")) continue;
      const group = groups.get(id) ?? { id, title: p.source?.title ?? null, count: 0 };
      group.count++;
      groups.set(id, group);
    }
    return [...groups.values()];
  }, [index]);
  const [providers, setProviders] = useState<ChatProvider[]>([]);
  const [asks, setAsks] = useState<ChatAsk[]>([]);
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
  const now = new Date(minute);
  const newHere = index && !index.entries.length && !index.promises.length && !index.decisions.length && !index.memoryCount;
  const usage = providers.filter(provider => provider.authStatus === "authenticated").flatMap(provider => {
    const windows = provider.usageWindows?.filter(window => !window.resetsAt || Date.parse(window.resetsAt) > now.getTime());
    return windows?.length ? [{ provider, windows }] : [];
  });
  const percent = new Intl.NumberFormat(locale[lang], { style: "percent", maximumFractionDigits: 1 });
  if (!open) return <button type="button" className="icon-button subtle quest-toggle" onClick={toggle} aria-expanded="false"
    aria-label={t("questShow")} title={t("questShow")}><Icon name="sidebarRight" /></button>;
  return (
    <section className="quest-panel" aria-label={t("quests")}>
      <header className="quest-header">
        <h2>{t("quests")}</h2>
        <button type="button" className="icon-button subtle" onClick={toggle} aria-expanded="true" aria-label={t("questHide")} title={t("questHide")}><Icon name="sidebarRight" /></button>
      </header>
      <QuestSection title={t("questToday")}>
        {promises.length > 0 && <QuestItems limit={5}>{promises.map(promise => <PromiseItem key={promise.id} promise={promise} overdue={isOverdue(promise, now)}
          mine={index !== null && isOwnersPromise(index, promise, ownerName)} complete={data.completePromise} onOpen={() => onOpenPromise(promise.id)} />)}</QuestItems>}
        {!memory || memoryFailed ? <p className="quest-note">{t("memoryUnavailable")}</p>
          : !index ? <p className="quest-note" role="status">{t("loading")}</p>
            : promises.length === 0 && <p className="quest-note">{t(newHere ? "questTodayNew" : "questTodayEmpty")}</p>}
      </QuestSection>
      {unclearRecordings.length > 0 && <QuestSection title={t("questOwnership")}>
        <QuestItems limit={6}>{unclearRecordings.map(row => <li key={row.id}>
          <button type="button" className="quest-item" onClick={() => onOpenRecording(row.id)}>
            <span className="quest-item-title">{row.title || t("meetingUntitled")}</span>
            <span className="quest-item-meta">{t("questOwnershipCount").replace("{count}", String(row.count))}</span>
          </button>
        </li>)}</QuestItems>
      </QuestSection>}
      {asks.length > 0 && <QuestSection title={t("questAsks")}>
        <QuestItems limit={6}>{asks.map(ask => <li key={ask.id}>
          <button type="button" className="quest-item" onClick={() => onOpenChat(ask.threadId)}>
            <span className="quest-item-title">{ask.action}</span>
            {ask.overdue && <span className="quest-item-meta" data-overdue="">{t("memoryOverdue")}</span>}
          </button>
        </li>)}</QuestItems>
      </QuestSection>}
      {usage.length > 0 && <QuestSection title={t("questUsage")}>
        {usage.map(({ provider, windows }) => <dl className="quest-usage" key={provider.id} aria-label={provider.name}>
          {windows.map((window, i) => {
            const label = USAGE_LABELS.get(window.label);
            return <div key={window.id}>
              <dt>{i === 0 && <b>{provider.name}</b>}{label ? t(label) : window.label}</dt>
              <dd>{t("questUsageRemaining").replace("{percent}", percent.format((100 - window.usedPercent) / 100))}</dd>
            </div>;
          })}
        </dl>)}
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
  return <li className="quest-promise" data-checked={checked || undefined}>
    {complete ? <button type="button" className="quest-check" aria-pressed={checked} aria-label={t("todoCheck").replace("{title}", promise.action)}
      title={t("todoCheck").replace("{title}", promise.action)}
      onClick={() => { pending.current = !checked; setFailed(false); setChecked(!checked); }}><span>{checked && <Icon name="check" />}</span></button>
      : <span className="quest-check"><span /></span>}
    <button type="button" className="quest-item" onClick={onOpen}>
      <span className="quest-item-title">{promise.action}</span>
      <span className="quest-item-meta" data-overdue={failed || overdue || undefined} role={failed ? "alert" : undefined}>
        {t(failed ? "todoFailed" : overdue ? "memoryOverdue" : mine ? "memoryIOwe" : "memoryOwedToMe")}
      </span>
    </button>
  </li>;
}

function QuestSection({ title, children }: { title: string; children: ReactNode }) {
  return <section className="quest-section"><h3>{title}</h3>{children}</section>;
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
