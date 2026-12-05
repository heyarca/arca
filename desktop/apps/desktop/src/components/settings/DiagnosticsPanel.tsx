import { useState } from "react";
import { formatBytes, type AdminData, type Diagnostics } from "../../data/admin";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const TIMES = " × ";

/** Is the app healthy: the Mac's load, what the engine runs, and the engine's own failure counts. Read when opened. */
export function DiagnosticsPanel({ admin }: { admin: AdminData }) {
  const { t } = useLanguage();
  const [report, setReport] = useState<Diagnostics>();
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  async function read() {
    setBusy(true); setFailed(false);
    try { setReport(await admin.diagnostics()); } catch { setFailed(true); } finally { setBusy(false); }
  }
  const cpu = report?.host.cpuUtilization;
  const usedMemory = report ? report.host.totalMemoryBytes - report.host.availableMemoryBytes : 0;
  return <section className="sa-section" aria-label={t("saDiagnostics")}>
    <h3>{t("saDiagnostics")}</h3>
    <p className="sa-note">{t("saDiagnosticsNote")}</p>
    <div className="sa-actions"><button type="button" className="button" disabled={busy} onClick={() => void read()}>{t(report ? "saRefresh" : "saRunDiagnostics")}</button></div>
    {failed && <p className="sa-error" role="alert">{t("saDiagnosticsFailed")}</p>}
    {report && <>
      <div className="sa-grid">
        <div className="sa-stat"><b>{cpu == null ? "—" : `${Math.round(cpu * 100)}%`}</b><span>{t("saCpu").replace("{count}", String(report.host.cpuCount))}</span></div>
        <div className="sa-stat"><b>{formatBytes(usedMemory)}</b><span>{t("saMemory").replace("{total}", formatBytes(report.host.totalMemoryBytes))}</span></div>
        <div className="sa-stat"><b>{report.processes.count}</b><span>{t("saProcesses").replace("{memory}", formatBytes(report.processes.totalRssBytes))}</span></div>
        <div className="sa-stat"><b>{report.trace.failureCount}</b><span>{t("saFailures").replace("{count}", String(report.trace.recordCount))}</span></div>
      </div>
      {report.trace.failures.length > 0 && <details><summary>{t("saRecentFailures")}</summary>
        <ul className="sa-list">{report.trace.failures.map((f, i) => <li key={i}><div>{f.name}{TIMES}{f.count}<small>{f.cause.split("\n")[0]}</small></div></li>)}</ul></details>}
      {report.trace.warnings.length > 0 && <details><summary>{t("saWarnings")}</summary>
        <ul className="sa-list">{report.trace.warnings.map((w, i) => <li key={i}><div>{w.level}<small>{w.message}</small></div></li>)}</ul></details>}
      {report.processes.top.length > 0 && <details><summary>{t("saHeaviest")}</summary>
        <table className="sa-table"><tbody>{report.processes.top.map(p => <tr key={p.pid}><td>{p.command}</td><td className="num">{formatBytes(p.rssBytes)}</td><td className="num">{`${p.cpuPercent.toFixed(0)}%`}</td></tr>)}</tbody></table></details>}
    </>}
  </section>;
}
