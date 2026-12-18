import { useState } from "react";
import type { AcpAgent, AdminData, SessionCandidate } from "../../data/admin";
import { reasonOf } from "../../data/useLoad";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import { SearchField } from "../SearchField";
import "../../styles/settings-admin.css";

const DOT = " · ";

const SOURCE: Record<string, string> = { claudeAgent: "Claude", codex: "Codex", pi: "Pi" };

/** Bring in what the person already did elsewhere: Claude, Codex and Pi sessions by folder, and agents from the ACP registry. */
export function ImportPage({ admin, onImported }: { admin: AdminData; onImported?: () => void }) {
  const { t, lang } = useLanguage();
  const [found, setFound] = useState<{ candidates: SessionCandidate[]; truncated: boolean }>();
  const [scanning, setScanning] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [done, setDone] = useState<string[]>([]);
  const [error, setError] = useState<string>();
  const [query, setQuery] = useState("");
  const [agents, setAgents] = useState<AcpAgent[]>();
  const [added, setAdded] = useState<string[]>([]);
  async function scan() {
    setScanning(true); setError(undefined);
    try { setFound(await admin.scanSessions()); } catch { setError(t("saScanFailed")); } finally { setScanning(false); }
  }
  return <>
    <section className="sa-section" aria-label={t("saImportSessions")}>
      <h3>{t("saImportSessions")}</h3>
      <p className="sa-note">{t("saImportNote")}</p>
      <div className="sa-actions"><button type="button" className="button" disabled={scanning} onClick={() => void scan()}>{t(scanning ? "saScanning" : found ? "saScanAgain" : "saScan")}</button></div>
      {found && found.candidates.length === 0 && <p className="sa-note" role="status">{t("saNothingToImport")}</p>}
      {found && found.candidates.length > 0 && <ul className="sa-list">{found.candidates.map(c => {
        const finished = c.alreadyImported || done.includes(c.path);
        return <li key={c.path}>
          <div>{c.title}<small>{[c.path, c.sources.map(s => SOURCE[s] ?? s).join(", "), t("saThreadCount").replace("{count}", String(c.threadCount)), ...(c.lastActiveAt ? [dateAndTime(c.lastActiveAt, lang)] : [])].join(DOT)}</small></div>
          <button type="button" className="button" disabled={finished || busy !== null} onClick={async () => {
            setBusy(c.path); setError(undefined);
            try { await admin.importSessions(c.path); setDone(list => [...list, c.path]); onImported?.(); } catch (e) { setError(reasonOf(e) ?? t("saImportFailed")); } finally { setBusy(null); }
          }}>{t(finished ? "saImported" : busy === c.path ? "saImporting" : "saImport")}</button></li>;
      })}</ul>}
      {found?.truncated && <p className="sa-note">{t("saScanTruncated")}</p>}
      {error && <p className="sa-error" role="alert">{error}</p>}
    </section>
    <section className="sa-section" aria-label={t("saAcp")}>
      <h3>{t("saAcp")}</h3>
      <p className="sa-note">{t("saAcpNote")}</p>
      <form className="sa-actions" onSubmit={async event => {
        event.preventDefault(); setError(undefined);
        try { setAgents(await admin.searchAcp(query.trim())); } catch { setError(t("saAcpFailed")); }
      }}>
        <SearchField wrapperClassName="sa-agent-search" aria-label={t("saAcpSearch")} placeholder={t("saAcpSearch")} value={query} maxLength={64} onChange={event => setQuery(event.currentTarget.value)} />
        <button type="submit" className="button">{t("saSearch")}</button>
      </form>
      {agents && agents.length === 0 && <p className="sa-note" role="status">{t("saAcpNone")}</p>}
      {agents && agents.length > 0 && <ul className="sa-list">{agents.map(a => <li key={a.id}>
        <div>{a.name}{a.version ? ` ${a.version}` : ""}<small>{a.description}</small></div>
        <button type="button" className="button" disabled={added.includes(a.id)} onClick={async () => {
          setError(undefined);
          try { await admin.addAcp(a.id); setAdded(list => [...list, a.id]); window.dispatchEvent(new Event("arca:providers-changed")); } catch (e) { setError(reasonOf(e) ?? t("saAcpFailed")); }
        }}>{t(added.includes(a.id) ? "saAdded" : "saAdd")}</button></li>)}</ul>}
    </section>
  </>;
}
