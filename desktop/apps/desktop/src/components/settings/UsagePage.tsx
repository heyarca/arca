import { useEffect, useState } from "react";
import { formatCost, formatTokens, usageBy, usageTotals, usageWindow, type AdminData, type Usage, type UsagePeriod } from "../../data/admin";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const PERIODS: { id: UsagePeriod; label: "saDay" | "saWeek" | "saMonth" | "saQuarter" }[] = [
  { id: "day", label: "saDay" }, { id: "week", label: "saWeek" }, { id: "month", label: "saMonth" }, { id: "quarter", label: "saQuarter" },
];
type Mode = "cost" | "tokens";

/** What the agents used in this period: cost and tokens by model, read from the CLIs' own session files. */
export function UsagePage({ admin }: { admin: AdminData }) {
  const { t } = useLanguage();
  const [period, setPeriod] = useState<UsagePeriod>("week");
  const [mode, setMode] = useState<Mode>("cost");
  const [usage, setUsage] = useState<Usage>();
  const [failed, setFailed] = useState(false);
  const [reload, setReload] = useState(0);
  useEffect(() => {
    let current = true;
    const { since, until } = usageWindow(period);
    setUsage(undefined); setFailed(false);
    admin.usage(since, until, Intl.DateTimeFormat().resolvedOptions().timeZone).then(
      next => { if (current) setUsage(next); }, () => { if (current) setFailed(true); });
    return () => { current = false; };
  }, [admin, period, reload]);
  const rows = usage?.buckets ?? [];
  const total = usageTotals(rows);
  const models = usageBy(rows, "model");
  const days = usageBy(rows, "day");
  const top = Math.max(1, ...models.map(m => mode === "cost" ? m.costUsd : m.inputTokens + m.outputTokens));
  const value = (x: { costUsd: number; inputTokens: number; outputTokens: number }) => mode === "cost" ? formatCost(x.costUsd) : formatTokens(x.inputTokens + x.outputTokens);
  const missing = usage?.sources.every(s => s.status === "missing");
  return <section className="sa-section" aria-label={t("saUsage")}>
    <div className="sa-row">
      <div className="sa-seg" role="group" aria-label={t("saPeriod")}>{PERIODS.map(p => <button key={p.id} type="button" aria-pressed={period === p.id} onClick={() => setPeriod(p.id)}>{t(p.label)}</button>)}</div>
      <div className="sa-seg" role="group" aria-label={t("saShow")}>
        <button type="button" aria-pressed={mode === "cost"} onClick={() => setMode("cost")}>{t("saCost")}</button>
        <button type="button" aria-pressed={mode === "tokens"} onClick={() => setMode("tokens")}>{t("saTokens")}</button>
      </div>
    </div>
    {failed && <p className="sa-error" role="alert">{t("saUsageFailed")} <button type="button" className="button" onClick={() => setReload(n => n + 1)}>{t("tryAgain")}</button></p>}
    {!usage && !failed && <p className="sa-note" role="status">{t("loading")}</p>}
    {usage && <>
      <div className="sa-grid">
        <div className="sa-stat"><b>{formatCost(total.costUsd)}</b><span>{t("saCost")}</span></div>
        <div className="sa-stat"><b>{formatTokens(total.inputTokens)}</b><span>{t("saInput").replace("{cached}", formatTokens(total.cachedTokens))}</span></div>
        <div className="sa-stat"><b>{formatTokens(total.outputTokens)}</b><span>{t("saOutput")}</span></div>
      </div>
      {missing && <p className="sa-note">{t("saUsageNone")}</p>}
      {total.unpriced && <p className="sa-note">{t("saUnpriced")}</p>}
      {models.length > 0 && <ul className="sa-list" aria-label={t("saByModel")}>{models.map(m => {
        const share = (mode === "cost" ? m.costUsd : m.inputTokens + m.outputTokens) / top;
        return <li key={m.key}><div>{m.key}<div className="sa-bar" aria-hidden="true"><i style={{ width: `${Math.max(2, Math.round(share * 100))}%` }} /></div></div><span>{value(m)}</span></li>;
      })}</ul>}
      {days.length > 1 && <details><summary>{t("saByDay")}</summary>
        <table className="sa-table"><tbody>{days.map(d => <tr key={d.key}><td>{d.key}</td><td className="num">{value(d)}</td></tr>)}</tbody></table></details>}
      <div className="sa-actions"><button type="button" className="button" onClick={() => void admin.refreshPrices().then(() => setReload(n => n + 1), () => setFailed(true))}>{t("saRefreshPrices")}</button></div>
      {usage.pricing === "unavailable" && <p className="sa-note">{t("saPricesOffline")}</p>}
    </>}
  </section>;
}
