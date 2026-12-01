import { useEffect, useState } from "react";
import type { SnapshotData, SnapshotStatus } from "../data/snapshots";
import { useLanguage } from "../strings/language";
import "../styles/screen-snapshots.css";

export function useSnapshotStatus(api?: SnapshotData) {
  const [status, setStatus] = useState<SnapshotStatus | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    if (!api) return;
    let current = 0;
    const load = () => {
      const id = ++current;
      void api.status().then(value => {
        if (id === current) { setStatus(value); setError(false); }
      }, () => { if (id === current) setError(true); });
    };
    const unsubscribe = api.onChange(load);
    load();
    return () => { current++; unsubscribe(); };
  }, [api]);
  return { status, error };
}

export function ScreenSnapshotSettings({ api }: { api: SnapshotData }) {
  const { lang, t } = useLanguage();
  const { status, error } = useSnapshotStatus(api);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [draft, setDraft] = useState<string>();
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [asked, setAsked] = useState(false);
  const action = async (run: () => Promise<unknown>) => {
    setBusy(true);
    setFailed(false);
    try { await run(); } catch { setFailed(true); } finally { setBusy(false); }
  };

  if (!status) return <p className="settings-note" role="status">{t(error ? "snapshots.error" : "snapshots.loading")}</p>;
  const on = status.mode === "on";
  const off = status.mode === "off";
  const requiresPermission = status.permission === "required" && (!off || asked);
  const size = new Intl.NumberFormat(lang, { style: "unit", unit: status.bytes < 1024 ? "byte" : "kilobyte", maximumFractionDigits: 1 })
    .format(status.bytes < 1024 ? status.bytes : status.bytes / 1024);

  return <>
    {off ? <section className="swift-profile-section snapshot-section" aria-label={t("snapshots.permissionTitle")}>
      <h3>{t("snapshots.permissionTitle")}</h3>
      <p className="settings-note">{t("snapshots.capture")}</p>
      <p className="settings-note">{t("snapshots.local")}</p>
      <p className="settings-note">{t("snapshots.defaults")}</p>
      <div className="snapshot-actions">
        <button type="button" className="button primary" disabled={busy} onClick={() => void action(async () => {
          const next = await api.enable();
          setAsked(next.permission === "required");
        })}>{t("snapshots.enable")}</button>
      </div>
    </section> : <section className="swift-profile-section snapshot-section">
      <h3>{t(on ? "snapshots.on" : "snapshots.paused")}</h3>
      <p className="settings-note">{t("snapshots.local")}</p>
      <div className="snapshot-actions">
        <button type="button" className="button" disabled={busy || (!on && requiresPermission)}
          onClick={() => void action(() => api.setMode(on ? "paused" : "on"))}>{t(on ? "snapshots.pause" : "snapshots.resume")}</button>
        <button type="button" className="button" disabled={busy} onClick={() => void action(async () => {
          await api.setMode("off");
          setAsked(false);
        })}>{t("snapshots.disable")}</button>
      </div>
    </section>}
    {requiresPermission && <section className="swift-profile-section snapshot-section">
      <p role="status" className="settings-note">{t("snapshots.permissionRequired")}</p>
      <div className="snapshot-actions"><button type="button" className="button" disabled={busy}
        onClick={() => void action(() => api.openPermissionSettings())}>{t("snapshots.systemSettings")}</button></div>
    </section>}
    <section className="swift-profile-section snapshot-section">
      <label htmlFor="snapshot-excludes">{t("snapshots.exclude")}</label>
      {!off && <p className="settings-note">{t("snapshots.defaults")}</p>}
      <p className="settings-note" id="snapshot-exclude-help">{t("snapshots.excludeHelp")}</p>
      <textarea id="snapshot-excludes" aria-describedby="snapshot-exclude-help" rows={3} value={draft ?? status.excludes.join("\n")}
        onChange={event => setDraft(event.currentTarget.value)} />
      <div className="snapshot-actions"><button type="button" className="button" disabled={busy || draft === undefined}
        onClick={() => {
          if (draft === undefined) return;
          void action(async () => {
            await api.setExcludes(draft.split("\n").map(line => line.trim()).filter(Boolean));
            setDraft(undefined);
          });
        }}>{t("snapshots.save")}</button></div>
    </section>
    <section className="swift-profile-section snapshot-section">
      <h3>{t("snapshots.storage").replace("{size}", size)}</h3>
      <p className="settings-note">{t("snapshots.retention")}</p>
      {confirmDelete && <p className="settings-note" role="status">{t("snapshots.deleteConfirm")}</p>}
      <div className="snapshot-actions">
        <button type="button" className="button" disabled={busy || status.bytes === 0} onClick={() => {
          if (!confirmDelete) { setConfirmDelete(true); return; }
          void action(async () => { await api.deleteAll(); setConfirmDelete(false); });
        }}>{t(confirmDelete ? "snapshots.deleteConfirmButton" : "snapshots.delete")}</button>
        {confirmDelete && <button type="button" className="button" disabled={busy}
          onClick={() => setConfirmDelete(false)}>{t("cancel")}</button>}
      </div>
    </section>
    {(error || failed) && <p role="alert">{t("snapshots.error")}</p>}
  </>;
}
