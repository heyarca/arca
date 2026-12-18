import { useState } from "react";
import { formatBytes, type AdminData, type CleanupKeep, type EngineSettings, type StorageInfo, type StorageRules } from "../../data/admin";
import type { LocalMeetings, RecordingAudioCleanup, RecordingAudioStorage } from "../../data/localMeetings";
import { useLoad } from "../../data/useLoad";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import { Select, SelectItem } from "../Select";
import "../../styles/settings-admin.css";

const DOT = " · ";

const KEEP: { id: CleanupKeep; label: "saKeepAny" | "saKeepUncommitted" | "saKeepTracked" }[] = [
  { id: "any-local-files", label: "saKeepAny" }, { id: "uncommitted-changes", label: "saKeepUncommitted" }, { id: "tracked-changes", label: "saKeepTracked" },
];
const AGES = [null, 7, 14, 30, 90] as const;
const AUDIO_AGES = [0, 7, 30, 90] as const;

/** Recording audio on this profile: how much there is, what the saved rule can reclaim. */
function Recordings({ meetings }: { meetings: LocalMeetings }) {
  const { t, lang } = useLanguage();
  const audio = useLoad<RecordingAudioStorage>(meetings.audioStorage ? () => meetings.audioStorage!() : undefined);
  const retention = useLoad<number>(meetings.audioRetention ? () => meetings.audioRetention!() : undefined);
  const [savedDays, setSavedDays] = useState<number>();
  const [confirming, setConfirming] = useState(false);
  const [running, setRunning] = useState(false);
  const [failed, setFailed] = useState(false);
  const [last, setLast] = useState<RecordingAudioCleanup & { at: string }>();
  const days = savedDays ?? retention.value;
  const canClean = !running && !audio.failed && (days ?? 0) > 0
    && Boolean(meetings.cleanAudio) && (audio.value?.eligibleMeetings ?? 0) > 0;
  const changeAge = async (next: number) => {
    setConfirming(false);
    setRunning(true);
    setFailed(false);
    try {
      setSavedDays(await meetings.setAudioRetention!(next));
      await audio.reload();
    } catch { setFailed(true); } finally { setRunning(false); }
  };
  const clean = async () => {
    if (!canClean) return;
    setRunning(true); setFailed(false);
    try {
      const result = await meetings.cleanAudio!();
      setLast({ ...result, at: new Date().toISOString() });
      await audio.reload();
      setConfirming(false);
    } catch { setFailed(true); } finally { setRunning(false); }
  };
  const eligible = audio.value?.entries.filter(entry => entry.eligible) ?? [];
  const rowTitle = (entry: { title: string | null }) => entry.title?.trim() || t("saRecUntitled");
  return <section className="sa-section" aria-label={t("saRecordings")}>
    <h3>{t("saRecordings")}</h3>
    <p className="sa-note">{t("saRecNote")}</p>
    <div className="sa-grid">
      <div className="sa-stat"><b>{audio.value ? formatBytes(audio.value.audioBytes) : "—"}</b><span>{t("saRecAudio")}</span></div>
      <div className="sa-stat"><b>{audio.value ? formatBytes(audio.value.eligibleBytes) : "—"}</b><span>{t("saRecEligible")}</span></div>
    </div>
    <div className="sa-row"><span>{t("saRecAge")}</span>
      <Select aria-label={t("saRecAge")} selectedKey={days === undefined ? null : String(days)} placeholder={t("loading")}
        isDisabled={running || !meetings.setAudioRetention || days === undefined || !audio.value}
        onSelectionChange={key => void changeAge(Number(key))}>
        {AUDIO_AGES.map(age => <SelectItem key={age} id={String(age)}>{age === 0 ? t("saRecKeepForever") : t("saAfterDays").replace("{days}", String(age))}</SelectItem>)}
      </Select></div>
    <details>
      <summary>{t("saRecPreview")}</summary>
      {audio.value && eligible.length === 0 ? <p className="sa-note">{t("saRecEmpty")}</p> : <ul className="sa-list">
        {eligible.map(entry => <li key={entry.id}><div>{rowTitle(entry)}<small>{[dateAndTime(new Date(entry.createdAt).toISOString(), lang), formatBytes(entry.bytes)].join(DOT)}</small></div></li>)}
      </ul>}
    </details>
    {confirming ? <div className="sa-actions">
      <button type="button" className="button danger" disabled={!canClean} onClick={() => void clean()}>{t("saRecCleanupConfirm")}</button>
      <button type="button" className="button" disabled={running} onClick={() => setConfirming(false)}>{t("cancel")}</button>
    </div> : <div className="sa-actions"><button type="button" className="button" disabled={!canClean} onClick={() => setConfirming(true)}>{t("saRecCleanupRun")}</button></div>}
    {last && <p className="sa-note" role="status">{t("saRecResult").replace("{time}", dateAndTime(last.at, lang)).replace("{removed}", String(last.removed)).replace("{failed}", String(last.failed))}</p>}
    {(failed || audio.failed || retention.failed) && <p className="sa-error" role="alert">{t(failed ? "saActionFailed" : "loadError")}</p>}
  </section>;
}

/** Disk the app uses and when old worktrees, browser files and logs are removed. */
export function StoragePage({ admin, meetings }: { admin: AdminData; meetings?: LocalMeetings }) {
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
    <div className="sa-row"><span>{label}</span>
      <Select aria-label={label} selectedKey={String(rules?.[key] ?? "")} isDisabled={!rules} onSelectionChange={next => void change({ [key]: next ? Number(next) : null })}>
        {AGES.map(days => <SelectItem key={String(days)} id={String(days ?? "")}>{days === null ? t("saNever") : t("saAfterDays").replace("{days}", String(days))}</SelectItem>)}
      </Select></div>;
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
    {meetings && <Recordings meetings={meetings} />}
    <section className="sa-section" aria-label={t("saRules")}>
      <h3>{t("saRules")}</h3>
      <p className="sa-note">{t("saRulesNote")}</p>
      {age(t("saWorktreeAge"), "worktreeAfterDays")}
      {age(t("saBrowserAge"), "browserArtifactsAfterDays")}
      {age(t("saLogsAge"), "logsAfterDays")}
      <div className="sa-row"><span>{t("saKeepWhen")}</span>
        <Select aria-label={t("saKeepWhen")} selectedKey={rules?.worktreeKeepWhen ?? "uncommitted-changes"} isDisabled={!rules} onSelectionChange={key => void change({ worktreeKeepWhen: key as CleanupKeep })}>
          {KEEP.map(k => <SelectItem key={k.id} id={k.id}>{t(k.label)}</SelectItem>)}</Select></div>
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
