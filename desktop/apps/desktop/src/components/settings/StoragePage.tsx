import { useState } from "react";
import { formatBytes, type AdminData, type CleanupKeep, type EngineSettings, type StorageInfo, type StorageRules } from "../../data/admin";
import { useLoad } from "../../data/useLoad";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import "../../styles/settings-admin.css";

const DOT = " · ";

const KEEP: { id: CleanupKeep; label: "saKeepAny" | "saKeepUncommitted" | "saKeepTracked" }[] = [
  { id: "any-local-files", label: "saKeepAny" }, { id: "uncommitted-changes", label: "saKeepUncommitted" }, { id: "tracked-changes", label: "saKeepTracked" },
];
const AGES = [null, 7, 14, 30, 90] as const;

/** Disk the app uses and when old worktrees, browser files and logs are removed. */
export function StoragePage({ admin }: { admin: AdminData }) {
  const { t, lang } = useLanguage();
  const info = useLoad<StorageInfo>(() => admin.storage());
  const settings = useLoad<EngineSettings>(() => admin.settings());
  const [confirming, setConfirming] = useState(false);
  const [running, setRunning] = useState(false);
  const [failed, setFailed] = useState(false);
  const rules = settings.value?.storageCleanup;
  const change = async (patch: Partial<StorageRules>) => {
    setFailed(false);
    try { settings.setValue(await admin.updateSettings({ storageCleanup: patch })); } catch { setFailed(true); }
  };
  const age = (label: string, key: "worktreeAfterDays" | "browserArtifactsAfterDays" | "logsAfterDays") =>
    <label className="sa-row"><span>{label}</span>
      <select aria-label={label} value={String(rules?.[key] ?? "")} disabled={!rules} onChange={event => void change({ [key]: event.currentTarget.value ? Number(event.currentTarget.value) : null })}>
        {AGES.map(days => <option key={String(days)} value={days ?? ""}>{days === null ? t("saNever") : t("saAfterDays").replace("{days}", String(days))}</option>)}
      </select></label>;
  const last = info.value?.lastCleanup;
  return <>
    <section className="sa-section" aria-label={t("saDisk")}>
      <h3>{t("saDisk")}</h3>
      <div className="sa-grid">
        <div className="sa-stat"><b>{info.value ? formatBytes(info.value.databaseBytes) : "—"}</b><span>{t("saDatabase")}</span></div>
        <div className="sa-stat"><b>{last ? formatBytes(last.bytesFreed) : "—"}</b><span>{t("saFreedLast")}</span></div>
      </div>
      {info.failed && !info.value && <p className="sa-error" role="alert">{t("loadError")}</p>}
    </section>
    <section className="sa-section" aria-label={t("saRules")}>
      <h3>{t("saRules")}</h3>
      <p className="sa-note">{t("saRulesNote")}</p>
      {age(t("saWorktreeAge"), "worktreeAfterDays")}
      {age(t("saBrowserAge"), "browserArtifactsAfterDays")}
      {age(t("saLogsAge"), "logsAfterDays")}
      <label className="sa-row"><span>{t("saKeepWhen")}</span>
        <select aria-label={t("saKeepWhen")} value={rules?.worktreeKeepWhen ?? "uncommitted-changes"} disabled={!rules} onChange={event => void change({ worktreeKeepWhen: event.currentTarget.value as CleanupKeep })}>
          {KEEP.map(k => <option key={k.id} value={k.id}>{t(k.label)}</option>)}</select></label>
      <label className="sa-row"><span>{t("saOnMerge")}</span><input type="checkbox" role="switch" aria-label={t("saOnMerge")} checked={rules?.worktreeOnMerge ?? false} disabled={!rules} onChange={event => void change({ worktreeOnMerge: event.currentTarget.checked })} /></label>
      <label className="sa-row"><span>{t("saOnDelete")}</span><input type="checkbox" role="switch" aria-label={t("saOnDelete")} checked={rules?.worktreeOnDelete ?? false} disabled={!rules} onChange={event => void change({ worktreeOnDelete: event.currentTarget.checked })} /></label>
      {failed && <p className="sa-error" role="alert">{t("saSaveFailed")}</p>}
    </section>
    <section className="sa-section" aria-label={t("saCleanup")}>
      <h3>{t("saCleanup")}</h3>
      <p className="sa-note">{t("saCleanupNote")}</p>
      {confirming ? <div className="sa-actions">
        <button type="button" className="button danger" disabled={running} onClick={async () => {
          setRunning(true); setFailed(false);
          try { await admin.runCleanup(); await info.reload(); setConfirming(false); } catch { setFailed(true); } finally { setRunning(false); }
        }}>{t("saCleanupConfirm")}</button>
        <button type="button" className="button" disabled={running} onClick={() => setConfirming(false)}>{t("cancel")}</button>
      </div> : <div className="sa-actions"><button type="button" className="button" onClick={() => setConfirming(true)}>{t("saCleanupRun")}</button></div>}
      {last && <>
        <p className="sa-note" role="status">{t("saLastCleanup").replace("{time}", dateAndTime(last.finishedAt, lang)).replace("{removed}", String(last.counts.removed)).replace("{kept}", String(last.counts.kept)).replace("{failed}", String(last.counts.failed))}</p>
        {last.entries.length > 0 && <details><summary>{t("saDetails")}</summary>
          <ul className="sa-list">{last.entries.map((e, i) => <li key={i}><div>{e.threadTitle ?? e.path ?? e.kind}<small>{[t(e.outcome === "removed" ? "saRemoved" : e.outcome === "kept" ? "saKept" : "saFailedItem"), e.reason].join(DOT)}</small></div></li>)}</ul></details>}
      </>}
    </section>
  </>;
}
