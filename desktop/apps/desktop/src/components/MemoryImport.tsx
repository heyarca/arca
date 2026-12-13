import { useCallback, useEffect, useRef, useState } from "react";
import { formatBytes } from "../data/admin";
import type { DesktopData } from "../data/contract";
import { IMPORT_SOURCES, isRunning } from "../data/memoryImport";
import type { ImportedDocument, ImportSourceId, ImportStatus, MemoryImportData, SourceScan } from "../data/memoryImport";
import { pollWhileVisible } from "../data/visiblePolling";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import "../styles/memory-import.css";

const NAME: Record<ImportSourceId, StringKey> = {
  obsidian: "miObsidian", drive: "miDrive", notes: "miNotes", agents: "miAgents", slack: "miSlack",
};
const POLL_MS = 1000;
const fill = (text: string, values: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (_, k: string) => String(values[k] ?? ""));

/** Whether a scanned source can be ticked: something to read, or a permission macOS will ask for. */
const pickable = (s: SourceScan | undefined) => s?.state === "ready" || s?.state === "ask";

/**
 * "Bring in my memory": every source found on this Mac with a count, ticked by default, then one
 * Import button with progress. Reading goes on in the background and can be stopped and resumed.
 */
export function MemoryImportPanel({ api, openLink }: { api: MemoryImportData; openLink: (url: string) => Promise<void> }) {
  const { t } = useLanguage();
  const [scans, setScans] = useState<Partial<Record<ImportSourceId, SourceScan>>>({});
  const [picked, setPicked] = useState<Set<ImportSourceId>>(new Set());
  const [status, setStatus] = useState<ImportStatus | null>(null);
  const [again, setAgain] = useState(false);
  const [failed, setFailed] = useState<StringKey | null>(null);
  const [waiting, setWaiting] = useState(false);
  const seen = useRef(new Set<ImportSourceId>());
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  const scan = useCallback((id: ImportSourceId, ask = false) => {
    api.scan(id, ask).then(result => {
      if (!alive.current) return;
      setScans(current => ({ ...current, [id]: result }));
      // Ticked the first time it becomes importable (Slack once it is connected), then the person decides.
      if (pickable(result) && !seen.current.has(id)) {
        seen.current.add(id);
        setPicked(current => new Set(current).add(id));
      }
    }, () => {
      if (alive.current) setScans(current => ({ ...current, [id]: { id, state: "unavailable", count: null, bytes: null, labels: [], truncated: false, cloudOnly: 0 } }));
    });
  }, [api]);
  const scanAll = useCallback(() => IMPORT_SOURCES.forEach(id => scan(id)), [scan]);
  useEffect(() => { scanAll(); }, [scanAll]);

  const refresh = useCallback(() => {
    api.status().then(next => { if (alive.current) setStatus(next); }, () => undefined);
  }, [api]);
  useEffect(() => { refresh(); }, [refresh]);
  const running = isRunning(status);
  useEffect(() => (running ? pollWhileVisible(refresh, POLL_MS, false) : undefined), [running, refresh]);
  // Coming back from the browser after connecting Slack: look again.
  useEffect(() => {
    if (!waiting) return;
    const recheck = () => { scan("slack"); };
    window.addEventListener("focus", recheck);
    return () => window.removeEventListener("focus", recheck);
  }, [waiting, scan]);
  const slack = scans.slack?.state;
  useEffect(() => { if (slack === "ready") setWaiting(false); }, [slack]);

  const begin = async (sources?: ImportSourceId[]) => {
    setFailed(null); setAgain(false);
    try { setStatus(await api.start(sources)); } catch { setFailed("miStartFailed"); }
  };
  const connectSlack = async () => {
    setFailed(null);
    try { await openLink(await api.slackConnectUrl()); setWaiting(true); } catch { setFailed("miSlackFailed"); }
  };
  const stop = async () => { try { setStatus(await api.cancel()); } catch { setFailed("miStartFailed"); } };

  const finished = status?.state === "done" || status?.state === "canceled" || status?.state === "paused";
  if ((running || finished) && !again && status) {
    return <Progress status={status} onStop={() => void stop()} onContinue={() => void begin()} onAgain={() => { setAgain(true); scanAll(); }} failed={failed} />;
  }

  const chosen = IMPORT_SOURCES.filter(id => picked.has(id) && pickable(scans[id]));
  const looking = IMPORT_SOURCES.some(id => !scans[id]);
  const toggle = (id: ImportSourceId) => setPicked(current => { const next = new Set(current); if (!next.delete(id)) next.add(id); return next; });
  const detail = (s: SourceScan): string => {
    const size = s.bytes ? formatBytes(s.bytes) : "";
    switch (s.state) {
      case "ready": return s.id === "slack" ? t("miSlackReady") : s.id === "notes"
        ? fill(t("miNoteCount"), { count: s.count ?? 0 })
        : [fill(t("miFileCount"), { count: s.count ?? 0 }), size, s.labels.slice(0, 3).join(", ")].filter(Boolean).join(" · ");
      case "ask": return t("miAsk");
      case "denied": return t("miDenied");
      case "connect": return t("miSlackConnect");
      case "empty": return t("miEmpty");
      default: return s.id === "slack" ? t("miSlackNone") : t("miUnavailable");
    }
  };
  return <section className="mi" aria-label={t("miTitle")}>
    <ul className="mi-list">{IMPORT_SOURCES.map(id => {
      const s = scans[id];
      const ok = pickable(s);
      return <li key={id} className="mi-row" data-quiet={!ok || undefined}>
        <label>
          <input type="checkbox" checked={ok && picked.has(id)} disabled={!ok} onChange={() => toggle(id)} />
          <span className="mi-text">
            <span className="mi-name">{t(NAME[id])}</span>
            <span className="mi-detail">{s ? detail(s) : t("miFinding")}</span>
            {s && s.cloudOnly > 0 && <span className="mi-detail">{fill(t("miCloudOnly"), { count: s.cloudOnly })}</span>}
            {s?.truncated && <span className="mi-detail">{t("miTruncated")}</span>}
          </span>
        </label>
        {id === "slack" && (s?.state === "connect" || waiting) && <span className="mi-side">
          {waiting ? <button type="button" className="text-button" onClick={() => scan("slack")}>{t("miCheckAgain")}</button>
            : <button type="button" className="text-button" onClick={() => void connectSlack()}>{t("miConnectSlack")}</button>}
        </span>}
        {id === "notes" && s?.state === "denied" && <span className="mi-side">
          <button type="button" className="text-button" onClick={() => scan("notes", true)}>{t("miTryAgain")}</button>
        </span>}
      </li>;
    })}</ul>
    {waiting && <p className="mi-note" role="status">{t("miSlackWaiting")}</p>}
    <p className="mi-note">{t("miPrivacy")}</p>
    {failed && <p className="mi-error" role="alert">{t(failed)}</p>}
    <div className="mi-actions">
      <button type="button" className="mi-primary" disabled={chosen.length === 0 || looking} onClick={() => void begin(chosen)}>{t("miImport")}</button>
      {looking && <span className="mi-note" role="status">{t("miFinding")}</span>}
    </div>
  </section>;
}

function Progress({ status, onStop, onContinue, onAgain, failed }: {
  status: ImportStatus; onStop: () => void; onContinue: () => void; onAgain: () => void; failed: StringKey | null;
}) {
  const { t } = useLanguage();
  const running = isRunning(status);
  const handled = status.indexed + status.skipped + status.unreadable;
  const readTotal = status.extracted + status.remaining;
  const percent = status.state === "indexing" && status.total > 0 ? handled / status.total
    : status.state === "extracting" && readTotal > 0 ? status.extracted / readTotal : status.state === "scanning" ? 0 : 1;
  const line = status.state === "scanning" ? t("miScanning")
    : status.state === "indexing" ? fill(t("miIndexing"), { done: handled, total: status.total })
      : status.state === "extracting" ? fill(t("miExtracting"), { done: status.extracted, all: readTotal })
        : status.state === "canceled" ? fill(t("miCanceled"), { count: status.indexed + status.skipped })
          : status.state === "paused" ? t(status.error === "ai" ? "miPausedAi" : "miPaused")
            : fill(t("miDone"), { count: status.indexed + status.skipped });
  return <section className="mi" aria-label={t("miTitle")}>
    <p className="mi-line" role="status">{line}</p>
    <div className="mi-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent * 100)} aria-label={t("miTitle")}><i style={{ width: `${Math.round(percent * 100)}%` }} /></div>
    {status.state === "done" && status.remaining > 0 && <p className="mi-note">{fill(t("miRest"), { count: status.remaining })}</p>}
    {status.notices.map(n => <p key={n.source + n.reason} className="mi-note" role="status">{fill(t(n.reason === "denied" ? "miNoticeDenied" : "miNoticeUnavailable"), { name: t(NAME[n.source]) })}</p>)}
    {failed && <p className="mi-error" role="alert">{t(failed)}</p>}
    <div className="mi-actions">
      {running && <button type="button" className="text-button" onClick={onStop}>{t("miStop")}</button>}
      {!running && status.remaining > 0 && <button type="button" className="mi-primary" onClick={onContinue}>{fill(t("miContinue"), { count: status.remaining })}</button>}
      {!running && <button type="button" className="text-button" onClick={onAgain}>{t("miAgain")}</button>}
    </div>
  </section>;
}

const DISMISSED = "arcaMemoryImportOffer";
function dismissed() { try { return localStorage.getItem(DISMISSED) === "1"; } catch { return false; } }

/** On the first screen, while Memory is still empty: one card that opens the import. */
export function MemoryImportOffer({ data, empty }: { data: DesktopData; empty?: boolean }) {
  const { t } = useLanguage();
  const api = data.memoryImport;
  const [open, setOpen] = useState(false);
  const [hidden, setHidden] = useState(dismissed);
  // Where the caller does not know, ask the Brain once: the offer is for a Memory that is still empty.
  const [known, setKnown] = useState<boolean | undefined>(undefined);
  useEffect(() => {
    if (empty !== undefined || hidden || !data.memoryIndex || !api) return;
    let alive = true;
    // Blank means no people yet and no import ever run: documents alone leave Memory looking empty.
    Promise.all([data.memoryIndex(), api.status()]).then(([index, last]) => { if (alive) setKnown(index.entries.length === 0 && last.state === "idle"); }, () => undefined);
    return () => { alive = false; };
  }, [data, api, empty, hidden]);
  const blank = empty ?? known;
  if (!api || hidden || (!blank && !open)) return null;
  const close = () => { try { localStorage.setItem(DISMISSED, "1"); } catch { /* asked again next launch */ } setHidden(true); };
  return <section className="mi-offer" aria-label={t("miTitle")}>
    <div className="mi-offer-head">
      <div><h2>{t("miTitle")}</h2><p>{t("miHint")}</p></div>
      {!open && <div className="mi-offer-actions">
        <button type="button" className="mi-primary" onClick={() => setOpen(true)}>{t("miFind")}</button>
        <button type="button" className="text-button" onClick={close}>{t("miNotNow")}</button>
      </div>}
    </div>
    {open && <MemoryImportPanel api={api} openLink={url => data.openMarkdownLink(url)} />}
  </section>;
}

/** Documents brought in from this Mac that mention the search, newest first. Plain rows: the file stays where it is. */
export function ImportedGroup({ rows }: { rows: ImportedDocument[] }) {
  const { t } = useLanguage();
  if (rows.length === 0) return null;
  return <section className="memory-group mi-docs">
    <h2>{t("miDocuments")}</h2>
    <ul>{rows.map(row => <li key={row.eventId} className="memory-row" title={row.path}>
      <span className="memory-row-text">
        <span className="memory-row-title">{row.title || (row.source === "gmail" ? t("gmailMemory.noSubject") : "")}</span>
        <span className="mi-snippet">{row.snippet}</span>
        <span className="memory-row-detail">{row.source === "gmail" ? `Gmail (${row.path})` : t(NAME[row.source])}</span>
      </span>
    </li>)}</ul>
  </section>;
}
