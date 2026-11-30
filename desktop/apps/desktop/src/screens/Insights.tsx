import { LocalInsights } from "./LocalMeetings";
import { useEffect, useState } from "react";
import { ArcaPet } from "../components/ArcaPet";
import type { DesktopData } from "../data/contract";
import type { useChat } from "../data/useChat";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import type { MemoryViewData } from "./local/Memory";
import "../styles/insights.css";

// Insights: what Arca has connected, from the device memory graph (insight memories and the
// insight links between memories) with three real counts on top. No source means a dash, and no
// insights means the empty state; nothing is estimated.
export function Insights({ data, memory, chat }: {
  data: DesktopData; memory?: MemoryViewData | null; chat: ReturnType<typeof useChat>;
}) {
  const { lang, t } = useLanguage();
  const [people, setPeople] = useState<number | null>(null);
  useEffect(() => {
    let current = true;
    void Promise.resolve().then(() => data.peoplePage(null, 0)).then(
      (page) => { if (current) setPeople(page.nextOffset == null ? page.people.length : null); },
      () => { if (current) setPeople(null); },
    );
    return () => { current = false; };
  }, [data]);
  const nodes = memory?.nodes ?? [];
  const labels = new Map(nodes.map((node) => [node.id, node.label]));
  const insights = [
    ...nodes.filter((node) => node.kind === "insight").map((node) => ({ id: node.id, text: node.text?.trim() || node.label, at: node.createdAt, link: null as string | null })),
    ...(memory?.edges ?? []).filter((edge) => edge.isInsight && edge.insightText?.trim()).map((edge) => ({
      id: `edge:${edge.id}`, text: edge.insightText!.trim(), at: null as string | null,
      link: [labels.get(edge.a), labels.get(edge.b)].filter(Boolean).join(" ↔ ") || null,
    })),
  ];
  const stats = [
    { label: t("insightsStatChats"), value: Array.isArray(chat.threads) ? chat.threads.length : null },
    { label: t("insightsStatMemories"), value: memory ? nodes.length : null },
    { label: t("insightsStatPeople"), value: people },
  ];
  return (
    <div className="insights">
      <header className="insights-header"><h1>{t("insights")}</h1></header>
      <dl className="insights-stats">
        {stats.map(({ label, value }) => <div key={label} className="insights-stat">
          <dt>{label}</dt><dd>{value === null ? "—" : new Intl.NumberFormat(lang).format(value)}</dd>
        </div>)}
      </dl>
      {data.localMeetings && <LocalInsights api={data.localMeetings} />}
      {data.localMeetings && insights.length === 0 ? null : !memory ? <div className="insights-empty"><ArcaPet size="empty" /><h2>{t("insightsUnavailable")}</h2></div>
        : insights.length === 0 ? <div className="insights-empty"><ArcaPet size="empty" /><h2>{t("insightsEmpty")}</h2><p>{t("insightsEmptyDetail")}</p></div>
          : <section className="insights-list" aria-label={t("insightsConnections")}>
            <h2>{t("insightsConnections")}</h2>
            <ul>{insights.map((insight) => <li key={insight.id} className="insights-card">
              <p>{insight.text}</p>
              {(insight.link || insight.at) && <span className="insights-meta">{insight.link ?? dateAndTime(insight.at!, lang)}</span>}
            </li>)}</ul>
          </section>}
    </div>
  );
}
