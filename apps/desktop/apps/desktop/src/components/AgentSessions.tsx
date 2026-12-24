import { useEffect, useRef, useState } from "react";
import type { UpdateStatus } from "../data/admin";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";
import "../styles/agent-sessions.css";

const SOURCES = ["codex", "claude", "prime", "pickle", "arca"] as const;
type Source = typeof SOURCES[number];
type Api = NonNullable<DesktopData["agentSessions"]>;
type Result = Awaited<ReturnType<Api["search"]>>[number];
const SOURCE_KEYS: Record<Source, "agentSessionsSourceCodex" | "agentSessionsSourceClaude" | "agentSessionsSourcePrime" | "agentSessionsSourcePickle" | "agentSessionsSourceArca"> = {
  codex: "agentSessionsSourceCodex", claude: "agentSessionsSourceClaude", prime: "agentSessionsSourcePrime", pickle: "agentSessionsSourcePickle", arca: "agentSessionsSourceArca",
};

function knownSources(sources: string[]) { return SOURCES.filter((source) => sources.includes(source)); }
function resultText(result: Result) {
  const where = result.date ? `${result.source} · ${result.date}` : result.source;
  return `> [Agent session reference: ${where}]\n> ${result.title.replace(/[\r\n]/g, " ")}\n> ${result.excerpt.replace(/\n/g, "\n> ")}`;
}

/** A local-only reader: results reach the composer only after the person presses Insert. */
export function AgentSessions({ api, onInsert, onClose, onCheckUpdates }: {
  api: Api;
  onInsert: (text: string) => void;
  onClose: () => void;
  onCheckUpdates?: () => Promise<UpdateStatus>;
}) {
  const { t } = useLanguage();
  const [version, setVersion] = useState<string | null>(null);
  const [available, setAvailable] = useState<Source[]>([]);
  const [selected, setSelected] = useState<Source[]>([]);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<Result[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [searching, setSearching] = useState(false);
  const [updating, setUpdating] = useState(false);
  const [error, setError] = useState<"load" | "configure" | "search" | "updates" | null>(null);
  const [saving, setSaving] = useState(false);
  const [update, setUpdate] = useState<UpdateStatus>();
  const panel = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = panel.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);

  useEffect(() => {
    let active = true;
    void api.status().then((status) => {
      if (!active) return;
      setVersion(status.version);
      setAvailable(knownSources(status.available));
      setSelected(knownSources(status.sources));
      setLoading(false);
    }, () => { if (active) { setError("load"); setLoading(false); } });
    return () => { active = false; };
  }, [api]);

  async function toggle(source: Source) {
    if (saving || searching) return;
    setSaving(true);
    const next = selected.includes(source) ? selected.filter((item) => item !== source) : [...selected, source];
    setError(null);
    try { await api.configure(next); setSelected(next); setResults(null); }
    catch { setError("configure"); }
    finally { setSaving(false); }
  }
  async function search() {
    if (saving || searching || selected.length === 0 || query.trim().length < 2) return;
    setSearching(true); setResults(null); setError(null);
    try { setResults(await api.search(query.trim())); }
    catch { setError("search"); }
    finally { setSearching(false); }
  }
  async function checkUpdates() {
    if (!onCheckUpdates || updating) return;
    setUpdating(true); setError(null);
    try { setUpdate(await onCheckUpdates()); }
    catch { setError("updates"); }
    finally { setUpdating(false); }
  }

  return <dialog ref={panel} className="dialog agent-sessions" aria-label={t("agentSessionsTitle")} onCancel={onClose}>
      <button type="button" className="icon-button subtle dialog-close" onClick={onClose} aria-label={t("closeSheet")} title={t("closeSheet")}><Icon name="close" /></button>
      <h2>{t("agentSessionsTitle")}</h2>
      <p>{t("agentSessionsPrivacy")}</p>
      <div className="agent-sessions-meta"><span>{t("agentSessionsReader").replace("{version}", version ?? "…")}</span>
        <span>{t("agentSessionsUpdates")}</span>
        {onCheckUpdates && <button className="text-button" type="button" disabled={updating} onClick={() => void checkUpdates()}>{t(updating ? "agentSessionsChecking" : "agentSessionsCheckUpdates")}</button>}
      </div>
      {update && <p role="status">{t(!update.feed ? "saNoFeed" : update.state === "latest" ? "saUpToDate" :
        update.state === "downloaded" ? "saUpdateReady" : update.state === "error" ? "saUpdateError" : "saChecking")}</p>}
      {loading ? <p role="status">{t("loading")}</p> : <>
        <fieldset className="agent-sessions-sources"><legend>{t("agentSessionsSources")}</legend>
          {SOURCES.map((source) => <label key={source}><input type="checkbox" checked={selected.includes(source)} disabled={saving || searching || !available.includes(source)} onChange={() => void toggle(source)} />{t(SOURCE_KEYS[source])}</label>)}
        </fieldset>
        {available.length === 0 && <p>{t("agentSessionsNoSources")}</p>}
        <div className="agent-sessions-search"><label>{t("agentSessionsQuery")}<input autoFocus type="search" maxLength={200} disabled={searching} value={query} onChange={(event) => { setResults(null); setQuery(event.target.value); }} onKeyDown={(event) => { if (!event.nativeEvent.isComposing && event.key === "Enter") void search(); }} /></label>
          <button className="button primary" type="button" disabled={saving || searching || selected.length === 0 || query.trim().length < 2} onClick={() => void search()}>{t(searching ? "agentSessionsSearching" : "agentSessionsSearch")}</button>
        </div>
        {selected.length === 0 && <p>{t("agentSessionsChooseSource")}</p>}
        {error && <p role="alert">{t(error === "configure" ? "agentSessionsConfigureError" : error === "search" ? "agentSessionsSearchError" : error === "updates" ? "agentSessionsUpdatesError" : "agentSessionsLoadError")}</p>}
        {results && <div className="agent-sessions-results" aria-label={t("agentSessionsResults")}>
          {results.length === 0 ? <p>{t("agentSessionsNoResults")}</p> : results.map((result, index) => <article key={`${result.source}:${result.date}:${index}`}>
            <header><b>{result.title}</b><span>{result.date ? `${result.source} · ${result.date}` : result.source}</span></header><p>{result.excerpt}</p>
            <button className="button" type="button" onClick={() => { onInsert(resultText(result)); onClose(); }}>{t("agentSessionsInsert")}</button>
          </article>)}
        </div>}
      </>}
  </dialog>;
}
