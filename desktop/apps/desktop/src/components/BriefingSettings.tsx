import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { pollWhileVisible } from "../data/visiblePolling";
import { Icon } from "./Icon";
import type { ApprovedSource, BriefingRun, WeatherLocation } from "../data/contract";
import { briefingKindKeys, briefingReasonText, briefingStatusKey, isHhMm, isValidTimezone, thisMacTimezone, useBriefings } from "../data/briefings";
import type { BriefingsApi } from "../data/briefings";
import type { StringKey } from "../strings/catalog";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";

type Section = { b: ReturnType<typeof useBriefings> };
type Translate = (key: StringKey) => string;

function coordsOf(location: WeatherLocation): string {
  return `${location.latitude.toFixed(2)}, ${location.longitude.toFixed(2)}`;
}

/** The draft timezone is typed by hand; rendering falls back to local time while it is invalid. */
function safeZone(zone: string): string | undefined {
  return isValidTimezone(zone) ? zone : undefined;
}

function reasonNote(run: BriefingRun, t: Translate): ReactNode {
  const reason = briefingReasonText(run, t);
  return reason ? <small className="briefing-run-reason">{reason}</small> : null;
}

/// The Briefings settings section: one draft of the daemon's settings, saved
/// against the revision it was loaded with. Consent is required before the
/// daily briefings can be switched on, and the section doubles as the run
/// history and the explicit "send now" / "clear history" controls.
export function BriefingSettings({ api }: { api: BriefingsApi }) {
  const b = useBriefings(api);
  if (!b.draft) {
    return <LoadError b={b} />;
  }
  return <>
    <EnableSection b={b} />
    <ScheduleSection b={b} />
    <PersonalSection b={b} />
    <WeatherSection b={b} />
    <SourcesSection b={b} />
    <SaveRow b={b} />
    <StatusSection b={b} />
    <AuditSection b={b} />
  </>;
}

function LoadError({ b }: Section) {
  const { t } = useLanguage();
  return <section className="swift-profile-section">
    {b.loadFailed ? <p role="alert">{t("briefingLoadError")}</p> : <p role="status">{t("loading")}</p>}
    {b.loadFailed && <div><button type="button" className="button" onClick={() => void b.reload()}>{t("tryAgain")}</button></div>}
  </section>;
}

function EnableSection({ b }: Section) {
  const { t } = useLanguage();
  const { draft, setDraft } = b;
  if (!draft) return null;
  return <section className="swift-profile-section">
    <label className="settings-toggle">
      <span>{t("briefingEnable")}</span>
      <input type="checkbox" role="switch" checked={draft.enabled} disabled={!draft.consentToModelProcessing || b.saving}
        onChange={(event) => setDraft({ ...draft, enabled: event.currentTarget.checked })} />
    </label>
    <label className="settings-toggle">
      <span>{t("briefingConsent")}</span>
      <input type="checkbox" checked={draft.consentToModelProcessing} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, consentToModelProcessing: event.currentTarget.checked,
          enabled: event.currentTarget.checked ? draft.enabled : false })} />
    </label>
  </section>;
}

const TIME_FIELDS = [
  { key: "morningTime", label: "briefingMorningTime" },
  { key: "quietStart", label: "briefingQuietStart" },
  { key: "quietEnd", label: "briefingQuietEnd" },
] as const;

function ScheduleSection({ b }: Section) {
  const { t } = useLanguage();
  const { draft, setDraft } = b;
  if (!draft) return null;
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingSchedule")}</h3>
    {TIME_FIELDS.map(({ key, label }) => <label key={key} className="settings-toggle briefing-field">
      <span>{t(label)}</span>
      <input type="time" aria-label={t(label)} value={draft[key]} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, [key]: event.currentTarget.value })} />
    </label>)}
    <label className="settings-toggle briefing-field">
      <span>{t("briefingTimezone")}</span>
      <input type="text" className="briefing-zone" aria-label={t("briefingTimezone")} value={draft.timezone} spellCheck={false} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, timezone: event.currentTarget.value })} />
    </label>
    {!isValidTimezone(draft.timezone) && <p className="settings-note" role="alert">{t("briefingInvalidTimezone")}</p>}
    <div><button type="button" className="button" disabled={b.saving}
      onClick={() => setDraft({ ...draft, timezone: thisMacTimezone() })}>{t("briefingUseMacTimezone")}</button></div>
  </section>;
}

function PersonalSection({ b }: Section) {
  const { t } = useLanguage();
  const { draft, setDraft } = b;
  if (!draft) return null;
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingPersonal")}</h3>
    <label className="settings-toggle briefing-field">
      <span>{t("briefingDisplayName")}</span>
      <input type="text" aria-label={t("briefingDisplayName")} value={draft.displayName} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, displayName: event.currentTarget.value })} />
    </label>
    <label className="settings-toggle briefing-field">
      <span>{t("briefingInterests")}</span>
      <input type="text" aria-label={t("briefingInterests")} value={draft.interests} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, interests: event.currentTarget.value })} />
    </label>
    <label className="swift-profile-picker">
      <span>{t("briefingLanguage")}</span>
      <span className="swift-profile-picker-control">
        <select value={draft.language} disabled={b.saving}
          onChange={(event) => { const value = event.currentTarget.value; if (value === "en" || value === "ko") setDraft({ ...draft, language: value }); }}>
          <option value="en" lang="en">{t("languageEnglish")}</option>
          <option value="ko" lang="ko">{t("languageKorean")}</option>
        </select>
        <span className="swift-profile-picker-arrow" aria-hidden="true"><Icon name="chevron" /></span>
      </span>
    </label>
    <label className="settings-toggle">
      <span>{t("briefingNudges")}</span>
      <input type="checkbox" role="switch" checked={draft.deadlineNudges} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, deadlineNudges: event.currentTarget.checked })} />
    </label>
    <label className="settings-toggle">
      <span>{t("briefingNotifications")}</span>
      <input type="checkbox" role="switch" checked={draft.notifications} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, notifications: event.currentTarget.checked })} />
    </label>
  </section>;
}

function WeatherSection({ b }: Section) {
  const { t } = useLanguage();
  const { draft, setDraft, locations } = b;
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<WeatherLocation[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!draft) return null;
  // The lookup runs only when the person asks for it; nothing guesses a place.
  const search = async () => {
    const q = query.trim();
    if (!q) return;
    setBusy(true);
    setFailed(false);
    try { setResults(await locations(q)); }
    catch { setFailed(true); }
    finally { setBusy(false); }
  };
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingWeather")}</h3>
    {draft.weather
      ? <div className="settings-row briefing-weather-row">
        <span>{draft.weather.name}</span>
        <span className="settings-row-action">{coordsOf(draft.weather)}</span>
        <button type="button" className="text-button" disabled={b.saving}
          onClick={() => { setDraft({ ...draft, weather: null }); setResults(null); }}>{t("briefingWeatherRemove")}</button>
      </div>
      : <>
        <label className="settings-toggle briefing-field">
          <span>{t("briefingWeatherSearch")}</span>
          <input type="text" aria-label={t("briefingWeatherSearch")} value={query} disabled={b.saving}
            onChange={(event) => setQuery(event.currentTarget.value)}
            onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void search(); } }} />
        </label>
        <div><button type="button" className="button" disabled={busy || !query.trim()}
          onClick={() => void search()}>{t("briefingWeatherLookup")}</button></div>
        {results !== null && <ul className="briefing-results" aria-label={t("briefingWeatherResults")}>
          {results.length === 0 && <li>{t("briefingWeatherNone")}</li>}
          {results.map((hit) => <li key={`${hit.name}:${hit.latitude}:${hit.longitude}`}>
            <button type="button" className="button" disabled={b.saving}
              onClick={() => { setDraft({ ...draft, weather: hit }); setResults(null); setQuery(""); }}>
              <span>{hit.name}</span><span className="briefing-result-detail">{coordsOf(hit)}</span>
            </button>
          </li>)}
        </ul>}
        {failed && <p role="alert">{t("briefingLoadError")}</p>}
      </>}
    <p className="settings-note">{t("briefingWeatherPrivacy")}</p>
  </section>;
}

function SourcesSection({ b }: Section) {
  const { t } = useLanguage();
  const { draft, setDraft } = b;
  const [label, setLabel] = useState("");
  const [url, setUrl] = useState("");
  const [kind, setKind] = useState<ApprovedSource["kind"]>("page");
  if (!draft) return null;
  const valid = label.trim() !== "" && /^https:\/\/[^\s/]+\.[^\s/]+/.test(url.trim());
  const add = () => {
    if (!valid) return;
    setDraft({ ...draft, sources: [...draft.sources, { id: crypto.randomUUID(), label: label.trim(), url: url.trim(), kind }] });
    setLabel("");
    setUrl("");
    setKind("page");
  };
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingApprovedSources")}</h3>
    <ul className="briefing-results" aria-label={t("briefingApprovedSources")}>
      {draft.sources.map((source) => <li key={source.id} className="briefing-source-row">
        <span>{source.label}</span>
        <span>{t(source.kind === "feed" ? "briefingSourceFeed" : "briefingSourcePage")}</span>
        <span className="briefing-result-detail">{source.url}</span>
        <button type="button" className="text-button" disabled={b.saving} aria-label={t("briefingSourceRemove")}
          onClick={() => setDraft({ ...draft, sources: draft.sources.filter((item) => item.id !== source.id) })}>{t("briefingSourceRemove")}</button>
      </li>)}
    </ul>
    <label className="settings-toggle briefing-field">
      <span>{t("briefingSourceLabel")}</span>
      <input type="text" aria-label={t("briefingSourceLabel")} value={label} disabled={b.saving}
        onChange={(event) => setLabel(event.currentTarget.value)} />
    </label>
    <label className="settings-toggle briefing-field">
      <span>{t("briefingSourceUrl")}</span>
      <input type="text" aria-label={t("briefingSourceUrl")} value={url} spellCheck={false} disabled={b.saving}
        onChange={(event) => setUrl(event.currentTarget.value)} />
    </label>
    <label className="swift-profile-picker">
      <span>{t("briefingSourceKind")}</span>
      <span className="swift-profile-picker-control">
        <select value={kind} disabled={b.saving}
          onChange={(event) => { const value = event.currentTarget.value; if (value === "feed" || value === "page") setKind(value); }}>
          <option value="page">{t("briefingSourcePage")}</option>
          <option value="feed">{t("briefingSourceFeed")}</option>
        </select>
        <span className="swift-profile-picker-arrow" aria-hidden="true"><Icon name="chevron" /></span>
      </span>
    </label>
    <div><button type="button" className="button" disabled={!valid || b.saving} onClick={add}>{t("briefingSourceAdd")}</button></div>
    <p className="settings-note">{t("briefingSourcePrivacy")}</p>
  </section>;
}

function SaveRow({ b }: Section) {
  const { t } = useLanguage();
  const { draft } = b;
  if (!draft) return null;
  const valid = isHhMm(draft.morningTime) && isHhMm(draft.quietStart) && isHhMm(draft.quietEnd) && isValidTimezone(draft.timezone);
  const dirty = b.state !== null && JSON.stringify(b.state.settings) !== JSON.stringify(draft);
  return <section className="swift-profile-section">
    <div className="briefing-save-row">
      <button type="button" className="button" disabled={!valid || !dirty || b.saving}
        onClick={() => void b.save(draft)}>{t("briefingSave")}</button>
      {!valid && <p className="settings-note" role="alert">{t("briefingInvalidTime")}</p>}
    </div>
    {b.conflict && <p className="settings-note" role="alert">{t("briefingConflict")}</p>}
    {b.saveFailed && <p className="settings-note" role="alert">{t("briefingSaveError")}</p>}
  </section>;
}

const RUN_TERMINAL = ["delivered", "suppressed", "failed"];

function StatusSection({ b }: Section) {
  const { t, lang } = useLanguage();
  const { draft, state, refreshState } = b;
  const [manual, setManual] = useState<BriefingRun | null>(null);
  const [running, setRunning] = useState(false);
  const [runFailed, setRunFailed] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [cleared, setCleared] = useState(false);
  const [clearFailed, setClearFailed] = useState(false);
  // A requested manual run is followed while the window is visible until it
  // settles; the run row and this line update without a page reload.
  useEffect(() => {
    if (!manual || RUN_TERMINAL.includes(manual.status)) return;
    const runId = manual.id;
    return pollWhileVisible(() => {
      void refreshState().then((value) => {
        const run = value?.recentRuns.find((item) => item.id === runId);
        if (run) setManual((current) => current?.id === run.id && current.status === run.status ? current : run);
      });
    }, 2_000, false);
  }, [manual?.id, manual?.status, refreshState]);
  if (!draft || !state) return null;
  const sendNow = async () => {
    setRunning(true);
    setRunFailed(false);
    try { setManual(await b.runNow()); }
    catch { setRunFailed(true); }
    finally { setRunning(false); }
  };
  const clearNow = async () => {
    setConfirming(false);
    setCleared(false);
    setClearFailed(false);
    if (await b.clearHistory()) setCleared(true); else setClearFailed(true);
  };
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingStatus")}</h3>
    <div className="settings-row briefing-weather-row">
      <span>{t("briefingNext")}</span>
      <span className="settings-row-action">{state.nextScheduledAt ? dateAndTime(state.nextScheduledAt, lang, safeZone(draft.timezone)) : "—"}</span>
    </div>
    <div className="briefing-save-row">
      <button type="button" className="button" disabled={running || !state.settings.enabled || !state.settings.consentToModelProcessing}
        onClick={() => void sendNow()}>{t("briefingSendNow")}</button>
      <button type="button" className="button danger" disabled={confirming} onClick={() => setConfirming(true)}>{t("briefingClear")}</button>
    </div>
    {manual && <p role="status"><span>{t(briefingKindKeys[manual.kind])}</span>{" "}<span>{t(briefingStatusKey(manual.status))}</span>{reasonNote(manual, t)}</p>}
    {runFailed && <p role="alert">{t("briefingRunError")}</p>}
    {cleared && <p role="status">{t("briefingCleared")}</p>}
    {clearFailed && <p role="alert">{t("briefingClearError")}</p>}
    {confirming && <div className="briefing-confirm" role="alertdialog" aria-label={t("briefingClear")}>
      <p>{t("briefingClearConfirm")}</p>
      <div>
        <button type="button" className="button" onClick={() => setConfirming(false)}>{t("cancel")}</button>
        <button type="button" className="button danger" autoFocus onClick={() => void clearNow()}>{t("briefingClearConfirmButton")}</button>
      </div>
    </div>}
    <h3 className="swift-profile-section-header">{t("briefingRecent")}</h3>
    {state.recentRuns.length === 0 ? <p className="settings-note">{t("briefingNoRuns")}</p>
      : <ul className="briefing-results" aria-label={t("briefingRecent")}>
        {state.recentRuns.map((run) => <li key={run.id} className="briefing-run-row">
          <span>{t(briefingKindKeys[run.kind])}</span>
          <span className="briefing-result-detail"><span>{t(briefingStatusKey(run.status))}</span>{reasonNote(run, t)}</span>
          <time>{dateAndTime(run.updatedAt, lang, safeZone(draft.timezone))}</time>
        </li>)}
      </ul>}
  </section>;
}

function AuditSection({ b }: Section) {
  const { t, lang } = useLanguage();
  const { state } = b;
  if (!state) return null;
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingHistory")}</h3>
    {state.settingsAudit.length === 0 ? <p className="settings-note">{t("briefingNoAudit")}</p>
      : <ul className="briefing-results" aria-label={t("briefingHistory")}>
        {state.settingsAudit.map((entry, index) => <li key={`${entry.revision}:${index}`} className="briefing-run-row">
          <time>{dateAndTime(entry.at, lang)}</time>
          <span>{t("briefingAuditRevision").replace("{n}", String(entry.revision))}</span>
          <span className="briefing-result-detail">{entry.fields.join(", ")}</span>
        </li>)}
      </ul>}
  </section>;
}
