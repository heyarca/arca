import { useEffect, useId, useRef, useState } from "react";
import type { CloudMemoryData, CloudRead, CloudStatus, MemoryExport } from "../data/cloudMemory";
import type { LocalMeetings } from "../data/localMeetings";
import { requestSettingsSection } from "../data/settingsNav";
import { pollWhileVisible } from "../data/visiblePolling";
import { locale, type Language, type Translate } from "../strings/catalog";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import "../styles/cloud-memory.css";

const changed = "arca:cloud-memory-changed";
const receipt = (account: string) => "arcaCloudMemoryAnswered:" + account;
function answered(account: string) {
  try { return localStorage.getItem(receipt(account)) === "1"; } catch { return true; }
}
function remember(account: string) {
  try { localStorage.setItem(receipt(account), "1"); } catch { /* Storage unavailable: suppress the offer. */ }
}

function wasUsed(status: CloudStatus) {
  return status.on || status.erasing || status.lastSync !== null || status.records > 0 ||
    status.reason === "otherMac" || status.reason === "off" || status.reason === "full";
}

// Settings can open over an existing Wiki or recording. Invalidate older reads on every change.
function useCloudStatus(api?: CloudMemoryData) {
  const [status, setStatus] = useState<CloudStatus>();
  const [failed, setFailed] = useState(false);
  const erasing = Boolean(status?.erasing);
  useEffect(() => {
    if (!api) return;
    let revision = 0;
    const refresh = () => {
      const read = ++revision;
      void api.status().then(next => {
        if (read === revision) { setStatus(next); setFailed(false); }
      }, () => { if (read === revision) setFailed(true); });
    };
    const stop = pollWhileVisible(refresh, erasing ? 3000 : 30000);
    window.addEventListener(changed, refresh);
    return () => { revision++; stop(); window.removeEventListener(changed, refresh); };
  }, [api, erasing]);
  return { status, failed, setStatus };
}
function refresh() { window.dispatchEvent(new Event(changed)); }

export function CloudOffer({ api, account }: { api: CloudMemoryData; account: string }) {
  const [hidden, setHidden] = useState(() => answered(account));
  const [failed, setFailed] = useState(false);
  const { status } = useCloudStatus(hidden ? undefined : api);
  const { t } = useLanguage();
  const used = status && (wasUsed(status) || answered(account));
  useEffect(() => { if (used) { remember(account); setHidden(true); } }, [used, account]);
  if (failed) return <p role="status" className="memory-notes-connect">{t("cloudMemory.offerFailed")}</p>;
  if (hidden || used || !status || status.reason) return null;
  function answer(enable: boolean) {
    remember(account);
    setHidden(true);
    if (enable) void api.enable().catch(() => setFailed(true)).finally(refresh);
  }
  return <section className="memory-notes-connect cloud-offer" aria-label={t("cloudMemory.ask")}>
    <div className="memory-notes-text"><h2>{t("cloudMemory.ask")}</h2><p>{t("cloudMemory.intro")}</p></div>
    <div className="memory-notes-actions">
      <button type="button" className="button primary" onClick={() => answer(true)}>{t("cloudMemory.enable")}</button>
      <button type="button" className="button" onClick={() => answer(false)}>{t("cloudMemory.keep")}</button>
    </div>
  </section>;
}

function updated(last: number | null, lang: Language, t: Translate) {
  if (last === null) return t("cloudMemory.first");
  const minutes = Math.floor((Date.now() - last) / 60000);
  if (minutes < 1) return t("cloudMemory.justNow");
  const [value, unit] = minutes < 60 ? [minutes, "minute"] as const
    : minutes < 1440 ? [Math.floor(minutes / 60), "hour"] as const : [Math.floor(minutes / 1440), "day"] as const;
  return t("cloudMemory.updated").replace("{time}", new Intl.RelativeTimeFormat(locale[lang]).format(-value, unit));
}

function ReadHistory({ api }: { api: CloudMemoryData }) {
  const { t, lang } = useLanguage();
  const [rows, setRows] = useState<CloudRead[] | null>();
  useEffect(() => {
    const controller = new AbortController();
    void api.reads(controller.signal).then(({ reads }) => setRows(reads), () => setRows(null));
    return () => controller.abort();
  }, [api]);
  return <>
    <p>{t("cloudMemory.privacy")}</p>
    {!rows?.length ? <p role="status">{t(rows === undefined ? "loading" : rows === null ? "loadError" : "cloudMemory.empty")}</p>
      : <table className="sa-table"><thead><tr>
        {(["at", "who", "why", "count"] as const).map(key => <th scope="col" key={key}>{t(`cloudMemory.${key}`)}</th>)}
      </tr></thead><tbody>
        {rows.map(({ at, who, why, count }, i) => <tr key={i}>
          <td>{dateAndTime(at, lang)}</td><td>{t(`cloudMemory.${who}`)}</td>
          <td>{t(`cloudMemory.${why}`)}</td><td>{count.toLocaleString(locale[lang])}</td>
        </tr>)}
      </tbody></table>}
  </>;
}

type Prompt = "question" | "moveQuestion" | "reads" | "export";
export function CloudSettings({ api, account }: { api: CloudMemoryData; account: string }) {
  const { t, lang } = useLanguage();
  const { status, failed, setStatus } = useCloudStatus(api);
  const [prompt, setPrompt] = useState<Prompt>();
  const reason = status?.reason;
  const active = status?.on && !status.erasing;
  // What is on the server can be read and deleted from here whoever put it there, also while this is off.
  const canManage = Boolean(status) && !failed && !status?.erasing && reason !== "signedOut";
  const canMove = canManage && reason === "otherMac";
  const hasCopy = active || canMove || reason === "full";
  // A question is about the copy it was asked about. It closes when another Mac took over or this was turned off.
  const subject = `${Boolean(active)} ${canMove}`;
  const [asked, setAsked] = useState("");
  const promptAllowed = canManage && asked === subject;
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<"failed" | "saved">();
  const title = useId();
  const heading = useRef<HTMLHeadingElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const pending = useRef<AbortController>(null);
  useEffect(() => () => pending.current?.abort(), []);
  useEffect(() => {
    if (status && wasUsed(status)) remember(account);
  }, [status, account]);
  useEffect(() => {
    if (prompt) {
      dialog.current?.showModal();
      dialog.current?.querySelector("button")?.focus();
    }
  }, [prompt]);
  function dismiss() {
    dialog.current?.close();
    setPrompt(undefined);
  }
  function open(kind: Prompt, button: HTMLButtonElement) {
    opener.current = button;
    setNotice(undefined);
    setAsked(subject);
    setPrompt(kind);
  }
  async function change(action: "enable" | "takeover" | "copy" | "everything" | MemoryExport["format"]) {
    if (busy || (prompt && !promptAllowed)) return;
    const controller = new AbortController();
    pending.current = controller;
    setBusy(true);
    setNotice(undefined);
    const exporting = action === "md" || action === "json";
    try {
      if (exporting) {
        if (await api.export(action, controller.signal) === "saved") setNotice("saved");
      } else {
        remember(account);
        const result = action === "enable" || action === "takeover"
          ? await api.enable(action === "takeover") : await api.disable(action === "everything");
        setStatus({ records: 0, waiting: 0, lastSync: null, erasing: false, reason: null, ...result });
      }
    } catch { setNotice("failed"); }
    finally {
      if (!controller.signal.aborted) {
        setBusy(false);
        if (prompt) dismiss();
        if (!exporting) { if (!prompt) heading.current?.focus(); refresh(); }
      }
    }
  }
  useEffect(() => {
    if (!prompt && opener.current) {
      if (opener.current.isConnected) opener.current.focus();
      else heading.current?.focus();
      opener.current = null;
    }
  }, [prompt]);
  useEffect(() => {
    if (prompt && !busy && !promptAllowed) dismiss();
  }, [prompt, busy, promptAllowed]);
  return <section className="sa-section" aria-label={t("cloudMemory.title")}>
    <h3 ref={heading} tabIndex={-1}>{t("cloudMemory.title")}</h3>
    <div className="cloud-status" role="status">
      {status?.erasing ? <p className="settings-note">{t("cloudMemory.erasing")}</p>
        : active ? <div className="sa-row"><span>{t("cloudMemory.on")}
          <small>{t(status.records === 1 ? "cloudMemory.one" : "cloudMemory.records").replace("{n}", status.records.toLocaleString(locale[lang]))}
            {t("actionsUi.separator")}{updated(status.lastSync, lang, t)}</small>
          {status.waiting > 0 && <small>{t("cloudMemory.waiting").replace("{n}", status.waiting.toLocaleString(locale[lang]))}</small>}
        </span></div>
          : !status ? !failed && t("loading") : !reason && <p className="settings-note">{t("cloudMemory.intro")}</p>}
      {reason && (!status.erasing || reason === "signedOut") && <p className="settings-note">
        {t(reason === "signedOut" ? "cloudMemory.relink" : reason === "offline" && !active ? "cloudMemory.offlineOff" : `cloudMemory.${reason}`)}
      </p>}
      {failed && <p className="settings-note">{t("loadError")}</p>}
      {notice && !(notice === "failed" && reason) && <p className="settings-note">{t(`cloudMemory.${notice}`)}</p>}
    </div>
    <div className="sa-actions cloud-actions">
      {failed ? <button className="button" type="button" onClick={refresh}>{t("tryAgain")}</button>
        : reason === "signedOut" ? <button type="button" className="button" onClick={() => requestSettingsSection("account")}>{t("cloudMemory.account")}</button>
          : canMove ? <button type="button" className="button" disabled={busy} onClick={e => open("moveQuestion", e.currentTarget)}>{t("cloudMemory.takeover")}</button>
            : canManage && !hasCopy && <button type="button" className="button primary" disabled={busy} onClick={() => void change("enable")}>{t("cloudMemory.enable")}</button>}
    </div>
    {canManage && !hasCopy && <p className="settings-note">{t("cloudMemory.phoneKept")}</p>}
    {canManage && <div className="sa-actions cloud-actions">
      {(["export", "reads"] as const).map(kind => <button key={kind} type="button" className="button" disabled={busy}
        onClick={e => open(kind, e.currentTarget)}>{t(`cloudMemory.${kind}`)}</button>)}
      <button type="button" className="button" disabled={busy} onClick={e => open("question", e.currentTarget)}>{t(active ? "cloudMemory.disable" : "cloudMemory.clear")}</button>
    </div>}
    {prompt && <dialog ref={dialog} aria-labelledby={title} className="dialog dialog-form cloud-dialog"
      onKeyDown={event => { if (event.key === "Escape") event.stopPropagation(); }}
      onCancel={event => { event.preventDefault(); if (!busy) dismiss(); }}>
      <div className="sa-row"><h3 id={title}>{t(`cloudMemory.${prompt}`)}</h3>
        <button className="text-button" type="button" disabled={busy} onClick={dismiss}>{t(prompt === "reads" ? "closeSheet" : "cancel")}</button></div>
      {prompt === "reads" ? <ReadHistory api={api} />
        : prompt === "export" ? <div className="sa-actions">{(["md", "json"] as const).map(format =>
          <button className="button" type="button" key={format} disabled={busy} onClick={() => void change(format)}>{t(`cloudMemory.${format}`)}</button>)}</div>
          : prompt === "moveQuestion" ? <>
            <p>{t("cloudMemory.moveHelp")}</p>
            <button className="button" type="button" disabled={busy} onClick={() => void change("takeover")}>{t("cloudMemory.takeover")}</button>
          </> : (hasCopy ? ["copy", "everything"] as const : ["everything"] as const).map(kind => <div className="cloud-choice" key={kind}>
            <button className="button danger" type="button" aria-describedby={title + kind} disabled={busy}
              onClick={() => void change(kind)}>{t(`cloudMemory.${kind}`)}</button>
            <p id={title + kind}>{t(`cloudMemory.${kind}Help`)}</p>
          </div>)}
    </dialog>}
  </section>;
}

export function DeviceOnly({ cloud, save, id, initial }: {
  cloud?: CloudMemoryData; save: NonNullable<LocalMeetings["deviceOnly"]>; id: string; initial: boolean;
}) {
  const { t } = useLanguage();
  const { status } = useCloudStatus(cloud);
  const [on, setOn] = useState(initial);
  useEffect(() => setOn(initial), [initial]);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!busy) return;
    const timer = setTimeout(() => setSlow(true), 1500);
    return () => { clearTimeout(timer); setSlow(false); };
  }, [busy]);
  const help = useId();
  // Also before cloud memory is on: a recording can be left out before anything is sent.
  if (!on && !busy && (!status || status.reason === "signedOut")) return null;
  return <div className="auto-exclusion">
    <label className="sa-row"><span>{t("cloudMemory.deviceOnly")}<small id={help}>{t("cloudMemory.deviceHelp")}</small></span>
      <input role="switch" type="checkbox" aria-label={t("cloudMemory.deviceOnly")} aria-describedby={help}
        checked={on} disabled={busy} onChange={async event => {
          const next = event.currentTarget.checked;
          setBusy(true); setFailed(false); setOn(next);
          try {
            if ((await save(id, next)).deviceOnly !== next) throw new Error();
          } catch { setOn(on); setFailed(true); }
          finally { setBusy(false); }
        }} />
    </label>
    <div role="status">{slow && <small>{t("cloudMemory.deviceSaving")}</small>}{failed && <small>{t("cloudMemory.deviceFailed")}</small>}</div>
  </div>;
}
