import { SnapshotInsights } from "../components/SnapshotInsights";
import { LocalInsights } from "./LocalMeetings";
import { useMemo } from "react";
import { Sample } from "../components/Sample";
import type { BrainPerson, ChatThread, DesktopData, PromiseCounts } from "../data/contract";
import type { HarnessData, RunListItem } from "../data/harness";
import { localDateOffset, localWeekStart, useLocalToday, type MeetingRow } from "../data/localMeetings";
import { hasMemory } from "../data/memory";
import { samples } from "../data/samples";
import { useSource } from "../data/useSource";
import type { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import type { MemoryViewData } from "./local/Memory";
import "../styles/insights.css";

// Insights, the life control room: who you met, where you worked, what moved forward, and what
// Arca connected. Every number is read from this Mac (chat threads, recordings, the local brain,
// the run list); a source that is missing stays out. A panel whose source has nothing yet shows a
// tagged, inert sample of what it will hold; real rows replace the sample entirely.

export function Insights({ data, memory, chat, harness }: {
  data: DesktopData; memory?: MemoryViewData | null; chat: ReturnType<typeof useChat>; harness?: HarnessData;
}) {
  const { lang, t } = useLanguage();
  const today = useLocalToday();
  const people = useSource<BrainPerson[]>(data.brainPeople, "people");
  const promises = useSource<PromiseCounts>(data.promiseCounts, "promises");
  // The local Brain is the source of the Memories count wherever it exists.
  const readIndex = useMemo(() => hasMemory(data) ? () => data.memoryIndex() : undefined, [data]);
  const brain = useSource(readIndex, "memory");
  const readMeetings = useMemo(() => data.localMeetings ? () => data.localMeetings!.list().then((index) => index.meetings) : undefined, [data]);
  const readRuns = useMemo(() => harness ? () => harness.listRuns() : undefined, [harness]);
  const meetings = useSource<MeetingRow[]>(readMeetings, "recordings");
  const runs = useSource<RunListItem[]>(readRuns, "tasks");
  const threads = Array.isArray(chat.threads) ? chat.threads : null;
  const weekStart = localWeekStart(today).getTime();
  const tomorrow = localDateOffset(today, 1).getTime();
  const recent = (iso: string | number) => {
    const time = new Date(iso).getTime();
    return time >= weekStart && time < tomorrow;
  };
  const format = (value: number | null) => value === null ? "—" : new Intl.NumberFormat(lang).format(value);

  const nodes = memory?.nodes ?? [];
  const labels = new Map(nodes.map((node) => [node.id, node.label]));
  const insights = [
    ...nodes.filter((node) => node.kind === "insight").map((node) => ({ id: node.id, text: node.text?.trim() || node.label, at: node.createdAt, link: null as string | null })),
    ...(memory?.edges ?? []).filter((edge) => edge.isInsight && edge.insightText?.trim()).map((edge) => ({
      id: `edge:${edge.id}`, text: edge.insightText!.trim(), at: null as string | null,
      link: [labels.get(edge.a), labels.get(edge.b)].filter(Boolean).join(" ↔ ") || null,
    })),
  ];
  const weeklyThreads = threads?.filter(thread => recent(thread.updatedAt));
  const stats = [
    { label: t("insightsStatChatsWeek"), value: weeklyThreads?.length ?? null },
    { label: t("insightsStatRecordingsWeek"), value: meetings ? meetings.filter((row) => recent(row.createdAt)).length : null },
    { label: t("insightsStatPeople"), value: people ? people.length : null },
    { label: t("insightsStatMemories"), value: brain ? brain.memoryCount ?? brain.decisions.length + brain.promises.length : memory ? nodes.length : null },
  ];
  const places = weeklyThreads ? workPlaces(weeklyThreads, chat.projects, t("projectScratch")) : [];
  const met = (people ?? []).slice(0, 6);
  const done = promises ? promises.done : 0;
  const promiseTotal = promises ? done + promises.open + promises.snoozed + promises.broken : 0;
  const asksKept = promises?.asks?.kept ?? 0;
  const asksTotal = asksKept + (promises?.asks?.missed ?? 0);
  const finished = runs ? runs.filter(({ run }) => run.state === "succeeded").length : 0;
  const taskTotal = runs?.length ?? 0;
  // A sample only once its sources have answered, so real rows never flash a preview first.
  const example = samples(lang);
  const sampleWho = people !== undefined && met.length === 0;
  const samplePlaces = threads !== null && places.length === 0;
  const sampleProgress = promises !== undefined && runs !== undefined && promiseTotal === 0 && taskTotal === 0 && asksTotal === 0;
  const sampleConnections = insights.length === 0;
  return (
    <div className="insights">
      <header className="insights-header"><h1>{t("insights")}</h1></header>
      <dl className="insights-stats">
        {stats.map(({ label, value }) => <div key={label} className="insights-stat">
          <dt>{label}</dt><dd>{format(value)}</dd>
        </div>)}
      </dl>
      <div className="insights-grid">
        {met.length > 0 && <section className="insights-panel" aria-label={t("insightsWhoMet")}>
          <h2>{t("insightsWhoMet")}</h2>
          <ul className="insights-rows">{met.map((person) => <li key={person.id}>
            <span className="insights-avatar" aria-hidden="true">{person.name.slice(0, 1).toUpperCase()}</span>
            <span className="insights-row-name">{person.name}</span>
            {person.openPromises > 0 && <span className="insights-row-meta">{t("connectOpenPromises").replace("{count}", format(person.openPromises))}</span>}
          </li>)}</ul>
        </section>}
        {places.length > 0 && <section className="insights-panel" aria-label={t("insightsWhereWorked")}>
          <h2>{t("insightsWhereWorked")}</h2>
          <ul className="insights-rows">{places.map((place) => <li key={place.title}>
            <span className="insights-row-name">{place.title}</span>
            <span className="insights-bar" aria-hidden="true"><span style={{ width: `${Math.round(place.count / places[0]!.count * 100)}%` }} /></span>
            <span className="insights-row-meta">{t("insightsChatsCount").replace("{count}", format(place.count))}</span>
          </li>)}</ul>
        </section>}
        {(promiseTotal > 0 || taskTotal > 0 || asksTotal > 0) && <section className="insights-panel" aria-label={t("insightsProgress")}>
          <h2>{t("insightsProgress")}</h2>
          {promiseTotal > 0 && <Progress label={t("insightsPromisesKept")} value={done} total={promiseTotal} format={format} />}
          {asksTotal > 0 && <Progress label={t("insightsAsksKept")} value={asksKept} total={asksTotal} format={format} />}
          {taskTotal > 0 && <Progress label={t("insightsTasksDone")} value={finished} total={taskTotal} format={format} />}
        </section>}
        {sampleWho && <section className="insights-panel">
          <h2>{t("insightsWhoMet")}</h2>
          <Sample hint={t("insightsSampleWho")} label={t("insightsWhoMet")}>
            <ul className="insights-rows">{example.met.map((person) => <li key={person.name}>
              <span className="insights-avatar" aria-hidden="true">{person.name.slice(0, 1)}</span>
              <span className="insights-row-name">{person.name}</span>
              {person.promises > 0 && <span className="insights-row-meta">{t("connectOpenPromises").replace("{count}", format(person.promises))}</span>}
            </li>)}</ul>
          </Sample>
        </section>}
        {samplePlaces && <section className="insights-panel">
          <h2>{t("insightsWhereWorked")}</h2>
          <Sample hint={t("insightsSampleWhere")} label={t("insightsWhereWorked")}>
            <ul className="insights-rows">{example.places.map((place) => <li key={place.name}>
              <span className="insights-row-name">{place.name}</span>
              <span className="insights-bar" aria-hidden="true"><span style={{ width: `${Math.round(place.count / example.places[0]!.count * 100)}%` }} /></span>
              <span className="insights-row-meta">{t("insightsChatsCount").replace("{count}", format(place.count))}</span>
            </li>)}</ul>
          </Sample>
        </section>}
        {sampleProgress && <section className="insights-panel">
          <h2>{t("insightsProgress")}</h2>
          <Sample hint={t("insightsSampleProgress")} label={t("insightsProgress")}>
            <div className="insights-sample-progress">
              <Progress label={t("insightsPromisesKept")} value={4} total={6} format={format} />
              <Progress label={t("insightsTasksDone")} value={7} total={9} format={format} />
            </div>
          </Sample>
        </section>}
      </div>
      {data.snapshots && <SnapshotInsights api={data.snapshots} projectNames={chat.projects.map(project => project.title)} />}
      {data.localMeetings && <LocalInsights api={data.localMeetings} />}
      {insights.length > 0 ? <section className="insights-list" aria-label={t("insightsConnections")}>
        <h2>{t("insightsConnections")}</h2>
        <ul>{insights.map((insight) => <li key={insight.id} className="insights-card">
          <p>{insight.text}</p>
          {(insight.link || insight.at) && <span className="insights-meta">{insight.link ?? dateAndTime(insight.at!, lang)}</span>}
        </li>)}</ul>
      </section> : sampleConnections && <section className="insights-list insights-list--sample">
        <h2>{t("insightsConnections")}</h2>
        <Sample hint={t("insightsSampleConnections")} label={t("insightsConnections")}>
          <ul>{example.insights.map((text) => <li key={text} className="insights-card"><p>{text}</p></li>)}</ul>
        </Sample>
      </section>}
    </div>
  );
}

function Progress({ label, value, total, format }: { label: string; value: number; total: number; format: (value: number) => string }) {
  const { t } = useLanguage();
  return <div className="insights-progress">
    <div className="insights-progress-head"><span>{label}</span><span>{t("insightsOfTotal").replace("{value}", format(value)).replace("{total}", format(total))}</span></div>
    <span className="insights-bar" role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={total} aria-valuenow={value}>
      <span style={{ width: `${Math.round(value / total * 100)}%` }} /></span>
  </div>;
}

/** Chats of the last week by project folder, busiest first. */
function workPlaces(threads: ChatThread[], projects: { id: string; title: string }[], scratch: string) {
  const names = new Map(projects.map(({ id, title }) => [id, title]));
  const counts = new Map<string, number>();
  for (const thread of threads) {
    const title = (thread.projectId && names.get(thread.projectId)) || scratch;
    counts.set(title, (counts.get(title) ?? 0) + 1);
  }
  return [...counts].map(([title, count]) => ({ title, count })).sort((a, b) => b.count - a.count).slice(0, 6);
}
