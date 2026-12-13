import { useEffect, useState } from "react";
import type { LocalMeetings, MeetingTransferDevices, PrivateTransferKind } from "../../data/localMeetings";
import { requestSettingsSection } from "../../data/settingsNav";
import { useLoad } from "../../data/useLoad";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const changed = "arca:auto-yes-changed";

export function TransferDevices({ api }: { api: LocalMeetings }) {
  const { t } = useLanguage();
  const transfer = api.deviceTransfer;
  const view = useLoad<MeetingTransferDevices>(transfer?.list);
  const [name, setName] = useState("");
  const [code, setCode] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [copied, setCopied] = useState(false);
  if (!transfer) return null;

  async function update(run: () => Promise<MeetingTransferDevices>) {
    setBusy(true); setFailed(false); setCopied(false);
    try {
      const result = await run();
      view.setValue(result);
      setCode(result.pairingCode);
      window.dispatchEvent(new Event(changed));
    } catch { setFailed(true); } finally { setBusy(false); }
  }

  return <section className="sa-section" aria-label={t("meetingDevicesTitle")}>
    <h3>{t("meetingDevicesTitle")}</h3>
    <p className="sa-note">{t("meetingDevicesNote")}</p>
    {view.value?.devices.map(device => <div className="sa-row" key={device.id}>
      <span>{device.label}{!device.available && <small>{t("meetingDevicesUnavailable")}</small>}</span>
      <button type="button" className="button" disabled={busy} onClick={() => { void update(() => transfer.revoke(device.id)); }}>
        {t("meetingDevicesRevoke")}
      </button>
    </div>)}
    {view.value?.canPair ? <label className="sa-row">
      <span>{t("meetingDevicesName")}</span>
      <input className="sa-input" value={name} maxLength={80} disabled={busy} onChange={event => setName(event.currentTarget.value)} />
    </label> : view.value && <p className="sa-note">{t("meetingDevicesLink")}</p>}
    <div className="sa-actions">
      {view.value?.canPair && <button type="button" className="button" disabled={busy || !name.trim()}
        onClick={() => { void update(() => transfer.start(name.trim())); }}>{t("meetingDevicesGenerate")}</button>}
      <button type="button" className="button" disabled={busy} onClick={() => { void update(transfer.list); }}>
        {t("meetingDevicesRefresh")}
      </button>
    </div>
    {code && <div>
      <p className="sa-note">{t("meetingDevicesPairInstructions")}</p>
      <div className="sa-row">
        <code style={{ overflowWrap: "anywhere", userSelect: "text" }}>{code}</code>
        <button type="button" className="button" onClick={() => {
          void navigator.clipboard.writeText(code).then(() => setCopied(true), () => setFailed(true));
        }}>{t(copied ? "meetingDevicesCopied" : "meetingDevicesCopy")}</button>
      </div>
    </div>}
    {(failed || (view.failed && !view.value)) && <p className="sa-error" role="alert">{t("meetingDevicesFailed")}</p>}
  </section>;
}

export function TransferOnce({ api, meetingId }: { api: LocalMeetings; meetingId: string }) {
  const { t } = useLanguage();
  const transfer = api.deviceTransfer;
  const [open, setOpen] = useState(false);
  const [view, setView] = useState<MeetingTransferDevices>();
  const [device, setDevice] = useState("");
  const [kind, setKind] = useState<PrivateTransferKind | "">("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<"queued" | "existing" | "failed">();
  useEffect(() => {
    let current = true;
    if (open && transfer) {
      void transfer.list().then(data => { if (current) setView(data); }, () => { if (current) setStatus("failed"); });
    }
    return () => { current = false; };
  }, [open, transfer]);
  if (!transfer) return null;
  const available = view?.devices.filter(row => row.available);
  const chosen = available?.find(row => row.id === device);

  return <section className="sa-section" aria-label={t("meetingDevicesOnceTitle")}>
    <button type="button" className="button" aria-expanded={open} onClick={() => setOpen(value => !value)}>
      {t("meetingDevicesOnceTitle")}
    </button>
    {open && <>
      {available?.length ? <>
        <label className="sa-row"><span>{t("meetingDevicesDestination")}</span>
          <select className="sa-input" value={device} disabled={busy} onChange={event => { setDevice(event.currentTarget.value); setStatus(undefined); }}>
            <option value="">{t("meetingDevicesChoose")}</option>
            {available.map(row => <option key={row.id} value={row.id}>{row.label}</option>)}
          </select>
        </label>
        <label className="sa-row"><span>{t("meetingDevicesData")}</span>
          <select className="sa-input" value={kind} disabled={busy} onChange={event => {
            const next = event.currentTarget.value;
            if (next === "" || next === "audioSync" || next === "draftSync") setKind(next);
            setStatus(undefined);
          }}>
            <option value="">{t("meetingDevicesChoose")}</option>
            <option value="audioSync">{t("meetingDevicesAudio")}</option>
            <option value="draftSync">{t("meetingDevicesDraft")}</option>
          </select>
        </label>
        <p className="sa-note">{t("meetingDevicesOnceNote")}</p>
        <button type="button" className="button" disabled={!chosen || !kind || busy || status === "queued"}
          onClick={async () => {
            if (!chosen || !kind) return;
            setBusy(true); setStatus(undefined);
            try {
              const reply = await transfer.allowOnce({ meeting: meetingId, kind, id: chosen.id });
              setStatus(reply.queued ? "queued" : "existing");
            } catch { setStatus("failed"); } finally { setBusy(false); }
          }}>{t("meetingDevicesAllowOnce")}</button>
      </> : view && <p className="sa-note">{t("meetingDevicesNone")}</p>}
      <button type="button" className="button" onClick={() => requestSettingsSection("autoYes")}>
        {t("meetingDevicesOpenAutoYes")}
      </button>
      {status === "failed" && <p className="sa-error" role="alert">{t("meetingDevicesOnceFailed")}</p>}
      {status && status !== "failed" && <p className="sa-note" role="status">{t(status === "queued" ? "meetingDevicesQueued" : "meetingDevicesExisting")}</p>}
    </>}
  </section>;
}
