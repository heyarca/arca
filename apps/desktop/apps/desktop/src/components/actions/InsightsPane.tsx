import { useMemo, useState } from "react";
import type { ReactNode } from "react";
import { locale } from "../../strings/catalog";
import { useLanguage } from "../../strings/language";
import { BRIEFING_THREAD_ID } from "../../data/briefings";
import type { RecapDoc, RecapKind } from "../../data/actionsApi";
import type { ActionsSources } from "../../data/useActionsData";
import { fallbackKey, fillCount } from "../../data/recaps";
import { samples } from "../../data/samples";
import { useCountUp } from "../../data/motion";
import { addDays, dayDate, ledger, localDay, streaks, topCounts, weekDelta, weekStart, type Delta } from "../../data/todos";
import type { MemoryViewData } from "../../screens/local/Memory";
import { SnapshotInsights } from "../SnapshotInsights";
import { Sample } from "../Sample";
import { Icon } from "../Icon";
import "../../styles/insights.css";
import type { DesktopData } from "../../data/contract";

export function Count({ value }: { value: number }) {
  const { lang } = useLanguage();
  return <>{new Intl.NumberFormat(locale[lang]).format(useCountUp(value, true))}</>;
}

export function rangeText(doc: Pick<RecapDoc, "kind" | "start" | "end">, lang: "ko" | "en"): string {
  const f = (day: string, opts: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale[lang], opts).format(dayDate(day));
  if (doc.kind === "month") return f(doc.start, { year: "numeric", month: "long" });
  if (doc.kind === "day") return f(doc.start, { month: "long", day: "numeric", weekday: "short" });
  return `${f(doc.start, { month: "short", day: "numeric" })} – ${f(doc.end, { month: "short", day: "numeric" })}`;
}

export function InsightsPane({ data, sources, now, memory, projects, recaps, onPlay }: {
  data: DesktopData; sources: ActionsSources; now: Date; memory?: MemoryViewData | null;
  projects: { id: string; title: string }[];
  recaps: { enabled: boolean; docs: RecapDoc[]; seen: Set<string> };
  onPlay: (doc: RecapDoc) => void;
}) {
  const { lang, t } = useLanguage();
  const [recapKind, setRecapKind] = useState<RecapKind>("day");
  // Docs are newest first, so the first of a kind is its latest.
  const latest = recaps.docs.find((d) => d.kind === recapKind);
  const example = samples(lang);
  const { index, meetings, threads, kept, activityDays } = sources;
  const today = localDay(now);

  const view = useMemo(() => {
    const chatTimes = (threads ?? []).filter((th) => th.id !== BRIEFING_THREAD_ID).map((th) => ({ at: Date.parse(th.updatedAt), project: th.projectTitle ?? projects.find((p) => p.id === th.projectId)?.title ?? null }));
    const meetingTimes = (meetings ?? []).map((m) => m.createdAt);
    const keptRows = kept ?? [];
    const made = [...(index?.promises ?? []).flatMap((p) => p.source ? [p.source.occurredAt] : []), ...keptRows.flatMap((k) => k.source ? [k.source.occurredAt] : [])];
    const delta = weekDelta({ now, meetings: meetingTimes, chats: chatTimes.map((c) => c.at), kept: keptRows, made });
    const start = dayDate(weekStart(today)).getTime();
    const thisWeek = chatTimes.filter((c) => c.at >= start);
    const focus = topCounts([...thisWeek.map((c) => c.project), ...(meetings ?? []).filter((m) => m.createdAt >= start).flatMap((m) => m.projects ?? [])], 5);
    const days = new Set<string>([...(activityDays ?? []), ...meetingTimes.map((t0) => localDay(new Date(t0))), ...keptRows.map((k) => localDay(new Date(k.closedAt)))]);
    return { delta, focus, days, streak: streaks(days, today), rows: index ? ledger(index, now) : [] };
  }, [threads, meetings, kept, index, activityDays, projects, now, today]);

  const nodes = memory?.nodes ?? [];
  const labels = new Map(nodes.map((node) => [node.id, node.label]));
  const connections: { id: string; text: string; link?: string }[] = [
    ...nodes.filter((node) => node.kind === "insight").map((node) => ({ id: node.id, text: node.text?.trim() || node.label })),
    ...(memory?.edges ?? []).filter((edge) => edge.isInsight && edge.insightText?.trim()).map((edge) => ({
      id: `edge:${edge.id}`, text: edge.insightText!.trim(), link: [labels.get(edge.a), labels.get(edge.b)].filter(Boolean).join(" ↔ "),
    })),
  ];

  const answered = threads !== undefined && meetings !== undefined && index !== undefined;
  const hasWeek = Object.values(view.delta).some((d) => d.now + d.before > 0);
  const tiles: { key: string; label: string; delta: Delta }[] = [
    { key: "meetings", label: t("deltaMeetings"), delta: view.delta.meetings }, { key: "chats", label: t("deltaChats"), delta: view.delta.chats },
    { key: "kept", label: t("deltaKept"), delta: view.delta.kept }, { key: "made", label: t("deltaMade"), delta: view.delta.made },
  ];
  const lastSeven = Array.from({ length: 7 }, (_, i) => addDays(today, i - 6));
  const focusMax = view.focus[0]?.count ?? 1;
  const weekday = new Intl.DateTimeFormat(locale[lang], { weekday: "narrow" });

  return (
    <div className="insights-pane">
      <header className="actions-head"><h2>{t("actionsInsightsTitle")}</h2></header>

      {recaps.enabled && <Panel title={t("recapsTitle")} className="recap-panel">
        <div className="recap-toggle" role="tablist" aria-label={t("recapsTitle")}>
          {RECAP_KINDS.map(({ kind, key }) => <button key={kind} type="button" role="tab" id={`recap-tab-${kind}`} aria-selected={recapKind === kind}
            aria-controls="recap-card" tabIndex={recapKind === kind ? 0 : -1} onClick={() => setRecapKind(kind)}
            onKeyDown={(event) => {
              const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
              if (!step) return;
              event.preventDefault();
              const next = RECAP_KINDS[(RECAP_KINDS.findIndex((k) => k.kind === kind) + step + RECAP_KINDS.length) % RECAP_KINDS.length]!.kind;
              setRecapKind(next);
              document.getElementById(`recap-tab-${next}`)?.focus();
            }}>{t(key)}</button>)}
        </div>
        <div id="recap-card" role="tabpanel" aria-labelledby={`recap-tab-${recapKind}`}>
          {latest ? <RecapCard doc={latest} unseen={!recaps.seen.has(latest.id)} onPlay={onPlay} />
            : <p className="todo-note">{t(recapKind === "day" ? "recapEmpty" : recapKind === "week" ? "recapEmptyWeek" : "recapEmptyMonth")}</p>}
        </div>
      </Panel>}

      {hasWeek && <Panel title={t("weekChanges")}>
        <dl className="delta-grid">
          {tiles.map(({ key, label, delta }) => {
            const diff = delta.now - delta.before;
            return <div key={key} className="delta-tile">
              <dt>{label}</dt>
              <dd><span className="delta-number"><Count value={delta.now} /></span>
                <span className="delta-diff" data-dir={diff > 0 ? "up" : diff < 0 ? "down" : "same"}>{diff > 0 ? `+${diff}` : diff < 0 ? `−${-diff}` : "="}</span></dd>
              <dd className="delta-before">{t("deltaLastWeek").replace("{count}", String(delta.before))}</dd>
            </div>;
          })}
        </dl>
      </Panel>}

      {view.rows.length > 0 ? <Panel title={t("ledgerTitle")}>
        <ul className="ledger">{view.rows.slice(0, 6).map((row) => <li key={row.id}>
          <span className="insights-avatar" aria-hidden="true">{row.name.slice(0, 1).toUpperCase()}</span>
          <span className="insights-row-name">{row.name}</span>
          <span className="ledger-counts">
            {row.iOwe > 0 && <span className="todo-chip" data-tone={row.overdue > 0 ? "late" : undefined}>{t("ledgerIOwe").replace("{count}", String(row.iOwe))}</span>}
            {row.owedToMe > 0 && <span className="todo-chip">{t("ledgerOwedToMe").replace("{count}", String(row.owedToMe))}</span>}
          </span>
        </li>)}</ul>
      </Panel> : index !== undefined && answered && <Panel title={t("ledgerTitle")} sample>
        <Sample hint={t("ledgerSample")} label={t("ledgerTitle")}>
          <ul className="ledger">{example.met.map((p) => <li key={p.name}><span className="insights-avatar" aria-hidden="true">{p.name.slice(0, 1)}</span>
            <span className="insights-row-name">{p.name}</span>
            <span className="ledger-counts">{p.promises > 0 && <span className="todo-chip">{t("ledgerIOwe").replace("{count}", String(p.promises))}</span>}</span></li>)}</ul>
        </Sample>
      </Panel>}

      {view.focus.length > 0 ? <Panel title={t("focusTitle")}>
        <ul className="insights-rows">{view.focus.map((place) => <li key={place.name}>
          <span className="insights-row-name">{place.name}</span>
          <span className="insights-bar" aria-hidden="true"><span style={{ width: `${Math.round(place.count / focusMax * 100)}%` }} /></span>
          <span className="insights-row-meta">{t("focusCount").replace("{count}", String(place.count))}</span>
        </li>)}</ul>
      </Panel> : answered && <Panel title={t("focusTitle")} sample>
        <Sample hint={t("focusSample")} label={t("focusTitle")}>
          <ul className="insights-rows">{example.places.map((place) => <li key={place.name}>
            <span className="insights-row-name">{place.name}</span>
            <span className="insights-bar" aria-hidden="true"><span style={{ width: `${Math.round(place.count / example.places[0]!.count * 100)}%` }} /></span>
            <span className="insights-row-meta">{t("focusCount").replace("{count}", String(place.count))}</span>
          </li>)}</ul>
        </Sample>
      </Panel>}

      {activityDays !== undefined && <Panel title={t("streakTitle")}>
        <div className="streak">
          <div className="streak-days" role="img" aria-label={t("streakHint")}>{lastSeven.map((day) => <span key={day} className="streak-day" data-on={view.days.has(day) || undefined} data-today={day === today || undefined}>
            <span className="streak-dot" /><span className="streak-letter">{weekday.format(dayDate(day))}</span></span>)}</div>
          <div className="streak-number">{view.streak.current > 0 ? <><strong><Count value={view.streak.current} /></strong><span>{t("streakDays").replace("{count}", "").trim()}</span></> : <span>{t("streakNone")}</span>}
            {view.streak.best > 0 && <span className="streak-best">{t("streakBest").replace("{count}", String(view.streak.best))}</span>}</div>
        </div>
      </Panel>}

      {data.snapshots && <SnapshotInsights api={data.snapshots} projectNames={projects.map((p) => p.title)} />}

      {connections.length > 0 && <Panel title={t("insightsConnections")}>
        <ul className="insights-conn">{connections.map((c) => <li key={c.id} className="insights-card"><p>{c.text}</p>{c.link && <span className="insights-meta">{c.link}</span>}</li>)}</ul>
      </Panel>}
    </div>
  );
}

const RECAP_KINDS = [
  { kind: "day", key: "recapKindDay" }, { kind: "week", key: "recapKindWeek" }, { kind: "month", key: "recapKindMonth" },
] as const;

/** One recap as a card: the period, the engine's one line, a way to watch it. */
function RecapCard({ doc, unseen, onPlay }: { doc: RecapDoc; unseen: boolean; onPlay: (doc: RecapDoc) => void }) {
  const { lang, t } = useLanguage();
  const title = t(doc.kind === "day" ? "recapTitleDay" : doc.kind === "week" ? "recapTitleWeek" : "recapTitleMonth").replace("{range}", rangeText(doc, lang));
  return <button type="button" className="recap-row recap-card" data-unseen={unseen || undefined} onClick={() => onPlay(doc)}>
    <span className="recap-row-text"><span className="recap-row-title">{title}</span>
      <span className="recap-row-line">{doc.line ?? fillCount(t(fallbackKey(doc)), doc)}</span></span>
    {unseen ? <span className="recap-new">{t("recapNew")}</span> : <Icon name="chevron" />}
  </button>;
}

/** A sample panel carries no region name of its own: the Sample inside it is the named region. */
function Panel({ title, className, sample, children }: { title: string; className?: string; sample?: boolean; children: ReactNode }) {
  return <section className={`insights-panel${className ? ` ${className}` : ""}`} aria-label={sample ? undefined : title}><h3>{title}</h3>{children}</section>;
}
