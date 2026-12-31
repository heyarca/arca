import { useState } from "react";
import type { DesktopData } from "../../data/contract";
import type { EngineSettings, UpdateStatus } from "../../data/admin";
import type { LocalMeetings, NoteLength } from "../../data/localMeetings";
import { useLoad } from "../../data/useLoad";
import { dateAndTime } from "../../strings/format";
import { useLanguage } from "../../strings/language";
import { DiagnosticsPanel } from "./DiagnosticsPanel";
import { SeasonalSection } from "./SeasonalSection";
import "../../styles/settings-admin.css";

/** A switch row that saves on change and puts the old value back when saving fails. */
function Switch({ label, note, value, disabled, onSave }: { label: string; note?: string; value: boolean | undefined; disabled?: boolean; onSave: (next: boolean) => Promise<unknown> }) {
  const { t } = useLanguage();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  return <>
    <label className="sa-row">
      <span>{label}{note && <small>{note}</small>}</span>
      <input type="checkbox" role="switch" aria-label={label} checked={value ?? false} disabled={busy || disabled || value === undefined}
        onChange={async event => {
          const next = event.currentTarget.checked;
          setBusy(true); setFailed(false);
          try { await onSave(next); } catch { setFailed(true); } finally { setBusy(false); }
        }} />
    </label>
    {failed && <p className="sa-error" role="alert">{t("saSaveFailed")}</p>}
  </>;
}

const LENGTHS: { id: NoteLength; label: "saNoteBrief" | "saNoteStandard" | "saNoteDetailed" }[] = [
  { id: "brief", label: "saNoteBrief" }, { id: "standard", label: "saNoteStandard" }, { id: "detailed", label: "saNoteDetailed" },
];

/** How notes are written: the length, and the owner's own wish. A failed save leaves the saved value on screen. */
function MeetingNotes({ api }: { api: LocalMeetings }) {
  const { t } = useLanguage();
  const saved = useLoad<{ length: NoteLength; style: string }>(() => api.noteStyle!());
  const [draft, setDraft] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const current = saved.value;
  const text = draft ?? current?.style ?? "";
  const change = async (run: () => Promise<void>) => {
    setBusy(true); setFailed(false);
    try { await run(); } catch { setFailed(true); setDraft(undefined); } finally { setBusy(false); }
  };
  return <section className="sa-section" aria-label={t("saNotes")}>
    <h3>{t("saNotes")}</h3>
    <div className="sa-row"><span>{t("saNoteLength")}</span>
      <div className="sa-seg" role="group" aria-label={t("saNoteLength")}>{LENGTHS.map(({ id, label }) =>
        <button key={id} type="button" aria-pressed={current?.length === id} disabled={busy || !current}
          onClick={() => change(async () => { saved.setValue({ ...current!, length: await api.setNoteLength!(id) }); })}>{t(label)}</button>)}</div></div>
    <label className="sa-field">{t("saNoteStyle")}
      <textarea rows={3} maxLength={500} value={text} placeholder={t("saNoteStyleHint")} disabled={busy || !current}
        onChange={event => setDraft(event.currentTarget.value)} /></label>
    <p className="sa-note">{t("saNoteStyleNote")}</p>
    <div className="sa-actions"><button type="button" className="button" disabled={busy || !current || text.trim() === current.style}
      onClick={() => change(async () => { saved.setValue({ ...current!, style: await api.setNoteStyle!(text) }); setDraft(undefined); })}>{t("saSave")}</button></div>
    {(failed || saved.failed) && <p className="sa-error" role="alert">{t(failed ? "saSaveFailed" : "loadError")}</p>}
  </section>;
}

export function GeneralSettings({ data }: { data: DesktopData }) {
  const { t, lang } = useLanguage();
  const admin = data.admin;
  const system = data.system;
  const settings = useLoad<EngineSettings>(admin ? () => admin.settings() : undefined);
  const login = useLoad<boolean>(system ? () => system.loginItem() : undefined);
  const notch = useLoad<boolean>(system?.notch ? () => system.notch!.enabled() : undefined);
  const askMeetings = useLoad<boolean>(system?.notch?.meetingPrompt ? () => system.notch!.meetingPrompt!() : undefined);
  const updates = useLoad<UpdateStatus>(system ? () => system.updates.status() : undefined);
  const captain = data.captainSettings;
  const worktrees = useLoad<{ worktreeWhenBusy: boolean }>(captain ? () => captain.read() : undefined);
  const [checking, setChecking] = useState(false);
  const [logFailed, setLogFailed] = useState(false);
  const save = async (patch: Partial<EngineSettings>) => { settings.setValue(await admin!.updateSettings(patch)); };
  const up = updates.value;
  const upToDate = up?.state === "latest";
  return <>
    {admin && <section className="sa-section" aria-label={t("saWork")}>
      <h3>{t("saWork")}</h3>
      <Switch label={t("saContinue")} note={t("saContinueNote")} value={settings.value?.continueThreadsAfterServerUpdate}
        onSave={next => save({ continueThreadsAfterServerUpdate: next })} />
      <Switch label={t("saAwake")} note={t("saAwakeNote")} value={settings.value?.keepAwakeWhileAgentsWork}
        onSave={next => save({ keepAwakeWhileAgentsWork: next })} />
      {settings.value && "askFollowUp" in settings.value && <Switch label={t("saAskFollowUp")} note={t("saAskFollowUpNote")} value={settings.value.askFollowUp}
        onSave={next => save({ askFollowUp: next })} />}
      {settings.failed && !settings.value && <p className="sa-error" role="alert">{t("loadError")}</p>}
    </section>}
    {data.localMeetings?.noteStyle && <MeetingNotes api={data.localMeetings} />}
    {captain && <section className="sa-section" aria-label={t("mapTitle")}>
      <h3>{t("mapTitle")}</h3>
      <Switch label={t("saWorktreeWhenBusy")} note={t("saWorktreeWhenBusyNote")} value={worktrees.value?.worktreeWhenBusy}
        onSave={async next => { worktrees.setValue(await captain.save(next)); }} />
    </section>}
    {system && <section className="sa-section" aria-label={t("saApp")}>
      <h3>{t("saApp")}</h3>
      <Switch label={t("saLoginItem")} note={t("saLoginItemNote")} value={login.value}
        onSave={async next => { login.setValue(await system.setLoginItem(next)); }} />
      {system.notch && <Switch label={t("saNotch")} note={t("saNotchNote")} value={notch.value}
        onSave={async next => { notch.setValue(await system.notch!.setEnabled(next)); }} />}
      {system.notch?.setMeetingPrompt && notch.value !== false && <Switch label={t("saNotchMeetings")} note={t("saNotchMeetingsNote")}
        value={askMeetings.value} onSave={async next => { askMeetings.setValue(await system.notch!.setMeetingPrompt!(next)); }} />}
      {up && <>
        <div className="sa-row"><span>{t("saVersion")}<small>{up.version}{up.checkedAt ? ` · ${t("saCheckedAt").replace("{time}", dateAndTime(new Date(up.checkedAt).toISOString(), lang))}` : ""}</small></span>
          <button type="button" className="button" disabled={checking || !up.feed} onClick={async () => {
            setChecking(true);
            try { updates.setValue(await system.updates.check()); } finally { setChecking(false); }
          }}>{t(checking || up.state === "checking" ? "saChecking" : "saCheckNow")}</button></div>
        {up.state === "downloaded" && <p className="sa-note" role="status">{t("saUpdateReady")}</p>}
        {upToDate && <p className="sa-note" role="status">{t("saUpToDate")}</p>}
        {up.state === "error" && <p className="sa-error" role="alert">{t("saUpdateError")}</p>}
        {!up.feed && <p className="sa-note">{t("saNoFeed")}</p>}
        <Switch label={t("saAutoUpdate")} value={up.auto} disabled={!up.feed} onSave={async next => { updates.setValue(await system.updates.setAuto(next)); }} />
      </>}
    </section>}
    <SeasonalSection />
    {system && <section className="sa-section" aria-label={t("saSupport")}>
      <h3>{t("saSupport")}</h3>
      <p className="sa-note">{t("saLogsNote")}</p>
      <div className="sa-actions"><button type="button" className="button" onClick={() => { setLogFailed(false); void system.openLogs().catch(() => setLogFailed(true)); }}>{t("saOpenLogs")}</button></div>
      {logFailed && <p className="sa-error" role="alert">{t("saLogsFailed")}</p>}
    </section>}
    {admin && <DiagnosticsPanel admin={admin} />}
  </>;
}

