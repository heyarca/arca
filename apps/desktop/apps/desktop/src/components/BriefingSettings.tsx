import { useEffect, useId, useState } from "react";
import type { ReactNode } from "react";
import { pollWhileVisible } from "../data/visiblePolling";
import { SearchField } from "./SearchField";
import { Select, SelectItem } from "./Select";
import type { ApprovedSource, ArcaEvent, WeatherLocation } from "../data/contract";
import { EVENT_KEYS, eventReason, isHhMm, isValidTimezone, SILENT_KEYS, STATUS_KEYS, useBriefings } from "../data/briefings";
import type { BriefingsApi } from "../data/briefings";
import type { Translate } from "../strings/catalog";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";

type Section = { b: ReturnType<typeof useBriefings> };

function coordsOf(location: WeatherLocation): string {
  return `${location.latitude.toFixed(2)}, ${location.longitude.toFixed(2)}`;
}

function reasonNote(event: ArcaEvent, t: Translate): ReactNode {
  const reason = eventReason(event, t);
  return reason ? <small className="briefing-run-reason">{reason}</small> : null;
}

/// Settings for Arca writing first. The switch applies at once; the rest is one draft of the daemon's
/// settings, saved against the revision it was loaded with. Below it stands what Arca told lately,
/// "send now", and the way to empty the old Briefings chat.
export function BriefingSettings({ api }: { api: BriefingsApi }) {
  const b = useBriefings(api);
  if (!b.draft) {
    return <LoadError b={b} />;
  }
  return <>
    <SwitchSection b={b} />
    <ScheduleSection b={b} />
    <PersonalSection b={b} />
    <WeatherSection b={b} />
    <SourcesSection b={b} />
    <SaveRow b={b} />
    <StatusSection b={b} />
    <OldChatSection b={b} />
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

/** The one switch, with what Arca reads and sends for it, and why it cannot write now if it cannot. */
function SwitchSection({ b }: Section) {
  const { t } = useLanguage();
  const note = useId();
  const { state } = b;
  if (!state) return null;
  return <section className="swift-profile-section">
    <label className="settings-toggle">
      <span>{t("briefingEnable")}</span>
      <input type="checkbox" role="switch" checked={state.settings.enabled} disabled={b.saving} aria-describedby={note}
        onChange={(event) => void b.saveNow({ enabled: event.currentTarget.checked })} />
    </label>
    <p className="settings-note" id={note}>{t("briefingReads")}</p>
    <p className="settings-note">{t("briefingAlways")}</p>
    {state.silent && <p className="settings-note briefing-silent" role="status">{t(SILENT_KEYS[state.silent])}</p>}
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
      <input type="text" className="briefing-zone" aria-label={t("briefingTimezone")} value={draft.timezone} placeholder={b.state?.settings.timezone ? undefined : b.state?.zone} spellCheck={false} disabled={b.saving}
        onChange={(event) => setDraft({ ...draft, timezone: event.currentTarget.value })} />
    </label>
    {!isValidTimezone(draft.timezone) && <p className="settings-note" role="alert">{t("briefingInvalidTimezone")}</p>}
    {draft.timezone && <div><button type="button" className="button" disabled={b.saving}
      onClick={() => setDraft({ ...draft, timezone: "" })}>{t("briefingUseMacTimezone")}</button></div>}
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
    <Select className="swift-profile-picker" label={t("briefingLanguage")} selectedKey={draft.language ?? "auto"} isDisabled={b.saving}
      onSelectionChange={(key) => setDraft({ ...draft, language: key === "en" || key === "ko" ? key : null })}>
      <SelectItem id="auto">{t("briefingLanguageAuto")}</SelectItem>
      <SelectItem id="en" lang="en">{t("languageEnglish")}</SelectItem>
      <SelectItem id="ko" lang="ko">{t("languageKorean")}</SelectItem>
    </Select>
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
  const locationId = useId();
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
        <div className="briefing-weather-search">
          <label htmlFor={locationId}>{t("briefingWeatherSearch")}</label>
          <SearchField id={locationId} value={query} disabled={b.saving}
            onChange={(event) => setQuery(event.currentTarget.value)}
            onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void search(); } }} />
        </div>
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
    <Select className="swift-profile-picker" label={t("briefingSourceKind")} selectedKey={kind} isDisabled={b.saving}
      onSelectionChange={(key) => { if (key === "feed" || key === "page") setKind(key); }}>
      <SelectItem id="page">{t("briefingSourcePage")}</SelectItem>
      <SelectItem id="feed">{t("briefingSourceFeed")}</SelectItem>
    </Select>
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

function StatusSection({ b }: Section) {
  const { t, lang } = useLanguage();
  const { state, refreshState } = b;
  const [asked, setAsked] = useState<ArcaEvent | null>(null);
  const [asking, setAsking] = useState(false);
  const [askFailed, setAskFailed] = useState(false);
  const waitingFor = asked?.status === "waiting" ? asked.id : null;
  // A message the person asked for is followed while the window is visible until it is told or not.
  useEffect(() => {
    if (!waitingFor) return;
    return pollWhileVisible(() => {
      void refreshState().then((value) => {
        const found = value?.recent.find((item) => item.id === waitingFor);
        if (found) setAsked((current) => current?.id === found.id && JSON.stringify(current) !== JSON.stringify(found) ? found : current);
      });
    }, 2_000, false);
  }, [waitingFor, refreshState]);
  if (!state) return null;
  const sendNow = async () => {
    setAsking(true);
    setAskFailed(false);
    try { setAsked(await b.runNow()); }
    catch { setAskFailed(true); }
    finally { setAsking(false); }
  };
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingStatus")}</h3>
    <div className="settings-row briefing-weather-row">
      <span>{t("briefingNext")}</span>
      <span className="settings-row-action">{state.nextScheduledAt ? dateAndTime(state.nextScheduledAt, lang, state.zone) : "—"}</span>
    </div>
    <div className="briefing-save-row">
      <button type="button" className="button" disabled={asking || waitingFor !== null || state.silent !== null} onClick={() => void sendNow()}>{t("briefingSendNow")}</button>
    </div>
    {asked && <p role="status"><span>{t(EVENT_KEYS[asked.kind])}</span>{" "}<span>{t(STATUS_KEYS[asked.status])}</span>{reasonNote(asked, t)}</p>}
    {askFailed && <p role="alert">{t("briefingRunError")}</p>}
    <h3 className="swift-profile-section-header">{t("briefingRecent")}</h3>
    {state.recent.length === 0 ? <p className="settings-note">{t("briefingNoEvents")}</p>
      : <ul className="briefing-results" aria-label={t("briefingRecent")}>
        {state.recent.map((event) => <li key={event.id} className="briefing-run-row">
          <span>{t(EVENT_KEYS[event.kind])}</span>
          <span className="briefing-result-detail"><span>{t(STATUS_KEYS[event.status])}</span>{reasonNote(event, t)}</span>
          <time>{dateAndTime(event.settledAt ?? event.createdAt, lang, state.zone)}</time>
        </li>)}
      </ul>}
  </section>;
}

/** Arca writes in the main chat now. The old chat stays readable until the person empties it. */
function OldChatSection({ b }: Section) {
  const { t } = useLanguage();
  const [confirming, setConfirming] = useState(false);
  const [outcome, setOutcome] = useState<"cleared" | "failed" | null>(null);
  if (!b.state || (b.state.oldMessages === 0 && outcome === null)) return null;
  const clearNow = async () => {
    setConfirming(false);
    setOutcome(null);
    setOutcome(await b.clearHistory() ? "cleared" : "failed");
  };
  return <section className="swift-profile-section">
    <h3 className="swift-profile-section-header">{t("briefingOld")}</h3>
    <p className="settings-note">{t("briefingOldNote")}</p>
    {b.state.oldMessages > 0 && <div><button type="button" className="button danger" disabled={confirming} onClick={() => setConfirming(true)}>{t("briefingClear")}</button></div>}
    {outcome === "cleared" && <p role="status">{t("briefingCleared")}</p>}
    {outcome === "failed" && <p role="alert">{t("briefingClearError")}</p>}
    {confirming && <div className="briefing-confirm" role="alertdialog" aria-label={t("briefingClear")}>
      <p>{t("briefingClearConfirm")}</p>
      <div>
        <button type="button" className="button" onClick={() => setConfirming(false)}>{t("cancel")}</button>
        <button type="button" className="button danger" autoFocus onClick={() => void clearNow()}>{t("briefingClearConfirmButton")}</button>
      </div>
    </div>}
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
