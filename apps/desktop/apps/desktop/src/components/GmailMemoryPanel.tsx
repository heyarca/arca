import { Select, SelectItem } from "./Select";
import type { ReactNode } from "react";
import { useEffect, useRef, useState } from "react";
import { requestSettingsSection } from "../data/settingsNav";
import type { GmailIssue, GmailMemoryData, GmailMessage, GmailPreview, GmailStatus, GmailSummary, SavedGmailRow } from "../data/gmailMemory";
import { locale } from "../strings/catalog";
import { useLanguage } from "../strings/language";

const issues = {
  disconnected: "gmailMemory.disconnected",
  mailboxAmbiguous: "gmailMemory.mailboxAmbiguous",
  readDenied: "gmailMemory.readDenied",
  unavailable: "gmailMemory.unavailable",
  scopeChanged: "gmailMemory.scopeChanged",
  previewExpired: "gmailMemory.previewExpired",
  selectionInvalid: "gmailMemory.selectionInvalid",
  analysisUnavailable: "gmailMemory.analysisUnavailable",
} as const;
function issueOf(error: unknown): GmailIssue {
  return typeof error === "object" && error !== null && "code" in error && typeof error.code === "string"
    && Object.hasOwn(issues, error.code) ? error.code as GmailIssue : "unavailable";
}
function Message({ message }: { message: GmailMessage }) {
  const { lang, t } = useLanguage();
  return <span className="gmail-excerpt">
    <strong>{message.subject || t("gmailMemory.noSubject")}</strong>
    <span>{message.sender || t("gmailMemory.noSender")}{t("actionsUi.separator")}{new Date(message.date).toLocaleString(locale[lang])}</span>
    {message.snippet && <span className="mi-snippet">{message.snippet}</span>}
  </span>;
}

export function GmailMemoryPanel({ api, autoYes, connect, connectCard }: {
  api: GmailMemoryData; autoYes: boolean; connect?: () => Promise<void>;
  /** The shared connection card, in place of the plain button; `recheck` reads the mailbox again once it is connected. */
  connectCard?: (recheck: () => void) => ReactNode;
}) {
  const { t } = useLanguage();
  const [status, setStatus] = useState<GmailStatus>();
  const [scope, setScope] = useState("");
  const filter = status?.filters.find(option => option.id === scope) ?? status?.filters[0];
  const model = filter?.analysis;
  const [preview, setPreview] = useState<GmailPreview>();
  const [saved, setSaved] = useState<SavedGmailRow[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [summaries, setSummaries] = useState<GmailSummary[]>([]);
  const [issue, setIssue] = useState<GmailIssue>();
  const [busy, setBusy] = useState(true);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [notice, setNotice] = useState<"imported" | "removed" | "analyzed">();
  const generation = useRef(0);
  const ticket = useRef<string | undefined>(undefined);

  useEffect(() => {
    const current = ++generation.current;
    void api.status().then(result => {
      if (generation.current === current) { setStatus(result); setBusy(false); }
    }, error => {
      if (generation.current === current) { setIssue(issueOf(error)); setBusy(false); }
    });
    return () => {
      generation.current++;
      if (ticket.current) void api.cancel(ticket.current).catch(() => {});
      ticket.current = undefined;
    };
  }, [api]);

  async function perform<T>(request: () => Promise<T>, accept: (result: T) => void) {
    const current = generation.current;
    setBusy(true);
    setIssue(undefined);
    setNotice(undefined);
    try {
      const result = await request();
      if (generation.current === current) accept(result);
    } catch (error) {
      if (generation.current === current) setIssue(issueOf(error));
    } finally {
      if (generation.current === current) setBusy(false);
    }
  }
  function clearBatch() {
    setPreview(undefined);
    setSelected([]);
    setSaved([]);
    setSummaries([]);
    setNotice(undefined);
  }
  async function cancelPreview() {
    const id = ticket.current;
    ticket.current = undefined;
    clearBatch();
    if (id) await api.cancel(id);
  }
  function toggle(id: string) {
    setSelected(ids => ids.includes(id) ? ids.filter(other => other !== id) : [...ids, id]);
  }

  return <section className="sa-section gmail-memory" aria-label={t("gmailMemory.title")}>
    <h3>{t("gmailMemory.title")}</h3>
    <p className="settings-note">{t("gmailMemory.intro")}</p>
    {status?.mailbox && <p className="settings-note">{t("gmailMemory.mailbox")}{t("actionsUi.separator")}<strong>{status.mailbox}</strong></p>}
    {status?.issue && <p className="settings-note">{t(issues[status.issue])}</p>}
    {issue && <p role="alert">{t(issues[issue])}</p>}
    {notice && <p role="status">{t(`gmailMemory.${notice}`)}</p>}
    <div className="mi-actions">
      {filter && <>
        <Select label={t("gmailMemory.filter")} isDisabled={busy || Boolean(preview)} selectedKey={filter.id} onSelectionChange={key => {
          clearBatch();
          setScope(String(key));
        }}>
          {status?.filters.map(option => <SelectItem key={option.id} id={option.id}>{t(`gmailMemory.${option.filter}`)}</SelectItem>)}
        </Select>
        {!preview && <button className="button" type="button" disabled={busy} onClick={() => {
          clearBatch();
          const current = generation.current;
          void perform(async () => {
            const result = await api.preview(filter.id);
            if (generation.current !== current) void api.cancel(result.ticket).catch(() => {});
            return result;
          }, result => { ticket.current = result.ticket; setPreview(result); });
        }}>{t("gmailMemory.preview")}</button>}
      </>}
      {!preview && <button className="button" type="button" disabled={busy} onClick={() => {
        clearBatch();
        void perform(() => api.status(), setStatus);
      }}>{t("gmailMemory.checkAgain")}</button>}
      {!connectCard && connect && (status?.issue === "disconnected" || status?.issue === "readDenied" || issue === "readDenied") &&
        <button className="button" type="button" disabled={busy} onClick={() => void perform(connect, () => {})}>{t("gmailMemory.connect")}</button>}
      {filter && autoYes && <button className="button" type="button" onClick={() => requestSettingsSection("autoYes")}>{t("gmailMemory.autoYes")}</button>}
    </div>
    {connectCard && (status?.issue === "disconnected" || status?.issue === "readDenied" || issue === "readDenied") &&
      connectCard(() => void perform(() => api.status(), setStatus))}
    {preview && <div>
      {preview.rows.length ? <fieldset disabled={busy}>
        <legend>{t("gmailMemory.select")}</legend>
        {preview.rows.map(row => <label className="gmail-choice" key={row.id}>
          <input type="checkbox" checked={selected.includes(row.id)} onChange={() => toggle(row.id)} />
          <Message message={row.mail} />
        </label>)}
      </fieldset> : <p>{t("gmailMemory.empty")}</p>}
      <div className="mi-actions">
        {preview.rows.length > 0 && <button className="button" type="button" disabled={busy || !selected.length} onClick={() => {
          const ids = selected;
          const id = preview.ticket;
          // A confirmed preview is single-use. Any failure requires a fresh review.
          ticket.current = undefined;
          clearBatch();
          void perform(() => api.import(id, ids), result => {
            setSaved(result);
            setStatus(view => view && { ...view, hasImports: true });
            setNotice("imported");
          });
        }}>{t("gmailMemory.count").replace("{action}", t("gmailMemory.confirmImport")).replace("{count}", String(selected.length))}</button>}
        <button className="button" type="button" disabled={busy} onClick={() => void perform(cancelPreview, () => {})}>{t("gmailMemory.cancel")}</button>
      </div>
    </div>}
    {saved.length > 0 && <div>
      <p className="settings-note">{t("gmailMemory.analysisHelp")}</p>
      {filter && model ? <fieldset disabled={busy}>
        <legend>{t("gmailMemory.selectAnalysis")}</legend>
        <p>{model.destination}{t("actionsUi.separator")}{t(model.metered ? "gmailMemory.metered" : "gmailMemory.subscription")}</p>
        {saved.map(row => <label className="gmail-choice" key={row.id}>
          <input type="checkbox" checked={selected.includes(row.id)} onChange={() => toggle(row.id)} />
          <Message message={row.mail} />
          {summaries.find(summary => summary.id === row.id)?.summary}
        </label>)}
        <button className="button" type="button" disabled={!selected.length} onClick={() => {
          void perform(() => api.analyze(filter.id, model.id, selected), result => {
            setSummaries(result);
            setSelected([]);
            setNotice("analyzed");
          });
        }}>{t("gmailMemory.count").replace("{action}", t("gmailMemory.allowOnce")).replace("{count}", String(selected.length))}</button>
      </fieldset> : <p>{t("gmailMemory.noModel")}</p>}
    </div>}
    {status?.hasImports && <div>
      <button className="button" type="button" disabled={busy} onClick={() => setConfirmRemove(true)}>{t("gmailMemory.remove")}</button>
      {confirmRemove && <div role="group" aria-label={t("gmailMemory.remove")}>
        <p>{t("gmailMemory.removeHelp")}</p>
        <button className="button" type="button" disabled={busy} onClick={() => void perform(async () => {
          await cancelPreview();
          return api.remove();
        }, () => {
          setStatus(view => view && { ...view, hasImports: false });
          setConfirmRemove(false);
          setNotice("removed");
        })}>{t("gmailMemory.confirmRemove")}</button>
        <button className="button" type="button" disabled={busy} onClick={() => setConfirmRemove(false)}>{t("gmailMemory.cancel")}</button>
      </div>}
    </div>}
  </section>;
}
