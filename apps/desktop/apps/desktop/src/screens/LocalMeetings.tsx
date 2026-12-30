import { TransferOnce } from "../components/settings/TransferDevices";
import { RecordingExclusion } from "../components/settings/AutoYes";
import { useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import {
  type LocalDetail,
  type LocalMeeting,
  type LocalMeetings,
  type MeetingPhase,
  type MeetingRow,
  type SpeechModelStatus,
} from "../data/localMeetings";
import { MarkdownContent } from "../components/MarkdownContent";
import { MeetingSummary } from "../components/MeetingSummary";
import { requestSettingsSection } from "../data/settingsNav";
import { ProviderLogo } from "../components/ModelPicker";
import { agentMark, modelDisplay, modelShort } from "../data/modelNames";
import { MeetingDiagram } from "../components/MeetingDiagram";
import { MeetingSnapshots } from "../components/MeetingSnapshots";
import { RecordingAudioBar, useRecordingPlayback } from "../components/RecordingAudioBar";
import { Icon } from "../components/Icon";
import { Select, SelectItem } from "../components/Select";
import { recordingDays } from "../data/recordingDays";
import { dateAndTime, duration, modelProgress } from "../strings/format";
import { SpeakerLabel, useSpeakerControls } from "../components/MeetingSpeakers";
import { meetingPdfHtml } from "../data/meetingPdf";
import "../styles/meeting-diagram.css";

import type { DesktopData } from "../data/contract";
import type { MeetingGateway, MeetingGatewayUpdate, MeetingModel } from "../data/localMeetings";
import { billingOf, BILLING_KEYS } from "../components/ModelPicker";
import { baseName } from "../data/modelFilter";
import type { RecordingController, RecordingStatus } from "../data/recording";
import { LiveCaptureCard, LiveCaptureStage, activeCapture } from "./LiveCapture";
import { MeetingDraftEditor } from "../components/MeetingDraft";

import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/local-meetings.css";
import "../styles/settings-admin.css";
import { MeetingShareCard, SharePreferences, type MeetingPdf } from "./MeetingShare";
import { MeetingPromiseAction } from "../components/MeetingPromiseAction";
import { MeetingNoteCorrection } from "../components/MeetingNoteCorrection";
import { MeetingPeople } from "../components/MeetingPeopleEditor";
import { MeetingPromiseDue, effectiveDue, withEffectiveDues } from "../components/MeetingPromiseDue";
import { meetingActionFailureCopy, MeetingChatButton, useMeetingResummarize } from "../components/MeetingActions";
import { RecordingDetailTools, useRecordingRowTools } from "./RecordingTools";

const diagramCopy = {
  en: { title: "At a glance", draw: "Draw diagram", redraw: "Redraw", drawing: "Drawing…", footer: "Meeting notes written by Arca." },
  ko: { title: "한눈에 보기", draw: "그림 만들기", redraw: "다시 그리기", drawing: "그리는 중…", footer: "Arca가 정리한 회의록이에요." },
};
type NoteData = Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink" | "printPdf" | "shareText"> & Partial<Pick<DesktopData, "memoryIndex">>;

/** Scrolls to the part of the note a diagram node points at and marks it briefly. */
function showNoteRef(ref: string) {
  const target = [...document.querySelectorAll<HTMLElement>("[data-note-ref]")].find((node) => node.dataset.noteRef === ref);
  if (!target) return;
  const still = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  target.scrollIntoView({ block: "center", behavior: still ? "auto" : "smooth" });
  target.classList.add("meeting-note-flash");
  setTimeout(() => target.classList.remove("meeting-note-flash"), 1400);
}

const phases: Record<MeetingPhase, StringKey> = {
  queued: "meetingQueued",
  downloading: "meetingDownload",
  transcribing: "meetingTranscribing",
  transcriptReady: "meetingTranscriptReady",
  writing: "meetingWriting",
  saving: "meetingSaving",
  complete: "meetingComplete",
  failed: "meetingFailed",
};
/** The first step without notes opens the page of Settings that can solve it. */
const noteSteps = {
  connectAi: { label: "meetingNotesConnect", section: "providers" },
  chooseModel: { label: "meetingNotesChooseModel", section: "recording" },
} satisfies Record<string, { label: StringKey; section: string }>;
function openSettingsPage(section: string) {
  requestSettingsSection(section);
  window.dispatchEvent(new Event("arca:provider-settings"));
}
const stamp = (ms: number) =>
  Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");

function useRead<T>(read: () => Promise<T>, repeat: boolean, revision = 0, preserve = false) {
  // `revision` on the state is the one the shown value was read under.
  const [state, set] = useState<{ value?: T; error?: boolean; revision?: number }>({});
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function update() {
      try {
        const value = await read();
        if (active) set({ value, revision });
      } catch {
        if (active) set((previous) => ({ ...previous, error: true }));
      }
      if (active && repeat) timer = setTimeout(() => void update(), 1500);
    }
    if (!preserve) set({});
    void update();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [read, repeat, revision, preserve]);
  return state;
}
function meetingModelId({ provider, model }: MeetingModel) {
  return JSON.stringify([provider, model]);
}

function MeetingGatewaySetting({ read, save, onChange }: {
  read: NonNullable<LocalMeetings["gateway"]>;
  save: NonNullable<LocalMeetings["setGateway"]>;
  onChange(): void;
}) {
  const { t } = useLanguage();
  const originId = useId(), tokenId = useId(), helpId = useId();
  const settings = useRead(read, false);
  const [updated, setUpdated] = useState<MeetingGateway>();
  const current = updated ?? settings.value;
  const [origin, setOrigin] = useState<string>();
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const address = origin ?? (current?.custom ? current.origin ?? "" : "");

  async function submit(update: MeetingGatewayUpdate) {
    setBusy(true); setFailed(false);
    try {
      setUpdated(await save(update));
      setOrigin(undefined); setToken("");
      onChange();
    } catch { setFailed(true); } finally { setBusy(false); }
  }

  // Folded until a gateway is saved here or the saved one cannot be read.
  const shown = settings.error || (settings.value && (settings.value.custom || !settings.value.origin));
  return <section className="swift-profile-section">
    <details open={Boolean(shown)}>
      <summary>{t("aiAdvanced")}</summary>
      <form className="meeting-gateway-setting" onSubmit={e => {
        e.preventDefault();
        const trimmed = address.trim();
        void submit({ origin: trimmed || null, ...(token.trim() ? { token: token.trim() } : {}) });
      }}>
        <label htmlFor={originId}>{t("meetingGateway")}</label>
        <input id={originId} className="sa-input" type="url" inputMode="url" autoComplete="off" spellCheck={false} aria-describedby={helpId}
          placeholder={t("meetingGatewayThisMac")} value={address} disabled={busy || !current}
          onChange={e => setOrigin(e.currentTarget.value)} />
        <label htmlFor={tokenId}>{t("meetingGatewayToken")}</label>
        <input id={tokenId} className="sa-input" type="password" autoComplete="off" value={token} disabled={busy || !current}
          placeholder={current?.hasToken ? t("meetingGatewayTokenSaved") : t("meetingGatewayTokenNone")}
          onChange={e => setToken(e.currentTarget.value)} />
        <small id={helpId}>{t("meetingGatewayHelp")}</small>
        <div className="meeting-gateway-actions">
          <button className="button" type="submit" disabled={busy || !current}>{t("meetingGatewaySave")}</button>
          {current?.hasToken && <button className="button" type="button" disabled={busy}
            onClick={() => void submit({ origin: current.custom ? current.origin : null, token: "" })}>{t("meetingGatewayTokenRemove")}</button>}
          {current?.custom && <button className="button" type="button" disabled={busy}
            onClick={() => void submit({ origin: null })}>{t("meetingGatewayUseThisMac")}</button>}
        </div>
        {current && <small role={current.origin ? "status" : "alert"}>
          {current.origin ? t("meetingGatewayCurrent").replace("{origin}", current.origin) : t("meetingGatewayUnreadable")}
        </small>}
        {settings.error && <small role="alert">{t("meetingLoadError")}</small>}
        {failed && <small role="alert">{t("meetingGatewaySaveFailed")}</small>}
      </form>
    </details>
  </section>;
}
function MeetingModelSetting({ read, save, providers, gatewayRevision }: {
  read: NonNullable<LocalMeetings["model"]>;
  save: NonNullable<LocalMeetings["setModel"]>;
  providers: NonNullable<DesktopData["listChatProviders"]>;
  gatewayRevision: number;
}) {
  const { t } = useLanguage();
  const confirmId = useId(), privacyId = useId();
  // The Select's root; its trigger is the button inside.
  const select = useRef<HTMLDivElement>(null);
  const focusSelect = () => select.current?.querySelector("button")?.focus();
  const confirmation = useRef<HTMLDivElement>(null);
  const restoreSelectFocus = useRef(false);
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision(n => n + 1), []);
  // A gateway change can revoke the saved billing permission, so read both again.
  const settings = useRead(read, false, gatewayRevision);
  const catalog = useRead(providers, false, revision + gatewayRevision);
  useEffect(() => {
    window.addEventListener("focus", refresh);
    window.addEventListener("arca:providers-changed", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      window.removeEventListener("arca:providers-changed", refresh);
    };
  }, [refresh]);
  useEffect(() => {
    if (!catalog.value?.some(p => p.state === "checking")) return;
    const timer = setTimeout(refresh, 5000);
    return () => clearTimeout(timer);
  }, [catalog.value, refresh]);
  const [updated, setUpdated] = useState<MeetingModel | null>();
  useEffect(() => setUpdated(undefined), [gatewayRevision]);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const options = (catalog.value ?? []).filter(p => p.available && p.authStatus !== "unauthenticated").flatMap(p =>
    p.models.flatMap(m => {
      const gateway = p.meetingGateway === true && m.meetingGateway === true;
      const native = p.meetingSubscription ?? (p.meetingGateway === undefined && !p.customClaudeServer
        && p.authStatus === "authenticated" && p.subscription === true);
      const subscription = native && billingOf(p, m.name) === "subscription";
      if (!gateway && !subscription) return [];
      const choice: MeetingModel = { provider: p.id, model: m.id, ...(gateway ? { allowMetered: true } : {}) };
      return [{ choice, gateway, name: `${p.name}: ${baseName(m.name)}` }];
    }));
  type Option = (typeof options)[number];
  const [pending, setPending] = useState<Option>();
  useEffect(() => { if (pending) confirmation.current?.focus(); }, [pending]);
  const selected = updated === undefined ? settings.value : updated;
  const selectDisabled = busy || selected === undefined || !catalog.value;
  useEffect(() => {
    if (pending || selectDisabled || !restoreSelectFocus.current) return;
    restoreSelectFocus.current = false;
    const root = select.current;
    if (root && root.ownerDocument.activeElement === root.ownerDocument.body) focusSelect();
  }, [pending, selectDisabled]);
  const exact = selected && options.find(o => meetingModelId(o.choice) === meetingModelId(selected));
  const needsPermission = !!(exact && exact.choice.allowMetered && selected?.allowMetered !== true);
  const matchesSavedRoute = !!(exact && exact.choice.allowMetered === selected?.allowMetered);
  const pendingAvailable = pending && options.some(o => o.gateway && meetingModelId(o.choice) === meetingModelId(pending.choice));
  const optionLabel = (option: Option) => {
    const sameLabel = options.filter(o => o.name === option.name && o.gateway === option.gateway).length > 1;
    const billing = t(option.gateway ? "meetingModelGatewayBilling" : BILLING_KEYS.subscription);
    return `${option.name}${sameLabel ? ` [${option.choice.provider}/${option.choice.model}]` : ""} (${billing})`;
  };

  async function submit(choice: MeetingModel | null) {
    if (busy) return;
    restoreSelectFocus.current = choice?.allowMetered === true;
    setBusy(true); setFailed(false); setPending(undefined);
    try { setUpdated(await save(choice)); } catch { setFailed(true); } finally { setBusy(false); }
  }

  return <div className="meeting-model-setting">
    <Select ref={select} className="swift-profile-picker" label={t("meetingModel")} isDisabled={selectDisabled}
      selectedKey={selected === undefined ? "loading" : !selected ? "" : matchesSavedRoute ? meetingModelId(selected) : "saved"}
      onSelectionChange={key => {
        const option = options.find(o => meetingModelId(o.choice) === key);
        if (option?.choice.allowMetered) { setFailed(false); setPending(option); }
        else if (option) void submit(option.choice);
      }}>
      {selected === undefined ? <SelectItem id="loading">{t(settings.error ? "meetingLoadError" : "loading")}</SelectItem> : null}
      <SelectItem id="" isDisabled={!!selected}>{t("meetingModelDefault")}</SelectItem>
      {selected && !matchesSavedRoute ? <SelectItem id="saved" isDisabled>
        {`${exact?.name ?? `${selected.provider}: ${selected.model}`} (${t("aiAttention")})`}
      </SelectItem> : null}
      {options.map(o => <SelectItem key={meetingModelId(o.choice)} id={meetingModelId(o.choice)} textValue={optionLabel(o)}>{optionLabel(o)}</SelectItem>)}
    </Select>
    {selected && <div><button className="button" type="button" disabled={busy} onClick={() => void submit(null)}>
      {t(selected.allowMetered ? "meetingModelRevoke" : "meetingModelReset")}
    </button></div>}
    {selected && catalog.value && !matchesSavedRoute && <small role="status">{t(needsPermission ? "meetingModelPermissionNeeded" : "meetingModelUnavailable")}</small>}
    {pending && <div className="meeting-model-confirm" ref={confirmation} tabIndex={-1} role="group" aria-labelledby={confirmId} aria-describedby={privacyId}>
      <strong id={confirmId}>{t("meetingModelConfirmTitle").replace("{route}", optionLabel(pending))}</strong>
      <span id={privacyId}>{t("meetingModelConfirmPrivacy")}</span>
      {catalog.value && !pendingAvailable && <span role="status">{t("meetingModelUnavailable")}</span>}
      <div className="meeting-model-confirm-actions">
        <button className="button" type="button" onClick={() => { setPending(undefined); focusSelect(); }}>{t("cancel")}</button>
        <button className="button" type="button" disabled={busy || !pendingAvailable} onClick={() => {
          if (pendingAvailable) void submit(pending.choice);
        }}>{t("meetingModelAllowMetered")}</button>
      </div>
    </div>}
    {(settings.error || catalog.error) && <small role="alert">{t("meetingLoadError")}</small>}
    {failed && <small role="alert">{t("meetingModelSaveFailed")}</small>}
  </div>;
}
function MeetingLanguageSetting({ read, save }: {
  read: NonNullable<LocalMeetings["language"]>;
  save: NonNullable<LocalMeetings["setLanguage"]>;
}) {
  const { t, lang } = useLanguage();
  const { value, error } = useRead(read, false);
  const [updated, setUpdated] = useState<string | null>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const names = useMemo(() => new Intl.DisplayNames([lang], { type: "language" }), [lang]);
  const choice = updated === undefined ? value?.choice : updated;
  async function submit(next: string | null) {
    setBusy(true); setFailed(false);
    try { setUpdated(await save(next)); } catch { setFailed(true); } finally { setBusy(false); }
  }
  return <div className="meeting-model-setting">
    <Select className="swift-profile-picker" label={t("meetingLanguage")} isDisabled={busy || !value} selectedKey={!value ? "loading" : choice ?? ""}
      onSelectionChange={key => void submit(key ? String(key) : null)}>
      {!value ? <SelectItem id="loading">{t(error ? "meetingLoadError" : "loading")}</SelectItem> : null}
      <SelectItem id="">{t("meetingLanguageAuto")}</SelectItem>
      {(value?.languages ?? []).map(code => <SelectItem key={code} id={code}>{names.of(code) ?? code}</SelectItem>)}
    </Select>
    <small>{t("meetingLanguageHelp")}</small>
    {failed && <small role="alert">{t("meetingLanguageSaveFailed")}</small>}
  </div>;
}
function SpeechModelSetting({ read, pause }: {
  read: NonNullable<LocalMeetings["speechModel"]>;
  pause: NonNullable<LocalMeetings["pauseSpeechModel"]>;
}) {
  const { t, lang } = useLanguage();
  const [model, setModel] = useState<SpeechModelStatus>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (busy) return;
    let current = true;
    let timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      try {
        const value = await read();
        if (current) { setModel(value); setFailed(false); }
      } catch {
        if (current) setFailed(true);
      } finally {
        if (current) timer = setTimeout(() => void refresh(), 2000);
      }
    };
    void refresh();
    return () => { current = false; clearTimeout(timer); };
  }, [read, busy]);
  const change = async () => {
    if (!model) return;
    setBusy(true);
    setFailed(false);
    try { setModel(await pause(!model.paused)); }
    catch { setFailed(true); }
    finally { setBusy(false); }
  };
  if (!model?.total) return failed ? <small role="alert">{t("meetingLoadError")}</small> : null;
  const { ready } = model;
  return <div className="meeting-model-setting">
    <strong>{t("meetingSpeechModel")}</strong>
    <small>{modelProgress(model.downloaded, model.total, lang,
      t(model.downloading ? "meetingSpeechDownloading" : ready ? "meetingSpeechReady" : model.paused ? "meetingSpeechPaused" : "meetingSpeechWaiting"),
    )}</small>
    {!ready && <div><button type="button" className="button" disabled={busy} onClick={() => void change()}>
      {t(model.paused ? "recordResume" : "recordPause")}
    </button></div>}
    {failed && <small role="alert">{t("meetingLoadError")}</small>}
  </div>;
}

export function MeetingPreferences({ api, providers }: { api: LocalMeetings; providers?: DesktopData["listChatProviders"] }) {
  const { t } = useLanguage();
  const { value, error } = useRead(api.automatic, false);
  const [gatewayRevision, setGatewayRevision] = useState(0);
  const [updated, setUpdated] = useState<boolean>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  return <>
    <section className="swift-profile-section">
      <h3 className="swift-profile-section-header">{t("meetingNotes")}</h3>
      <label className="settings-toggle">
        <span>{t("meetingAuto")}</span>
        <input
          type="checkbox"
          role="switch"
          checked={updated ?? value ?? false}
          disabled={busy || value === undefined}
          onChange={async (e) => {
            const enabled = e.currentTarget.checked;
            setBusy(true);
            setFailed(false);
            try {
              setUpdated(await api.setAutomatic(enabled));
            } catch {
              setFailed(true);
            } finally {
              setBusy(false);
            }
          }}
        />
      </label>
      {(error || failed) && <p role="alert">{t("meetingLoadError")}</p>}
      {api.speechModel && api.pauseSpeechModel && <SpeechModelSetting read={api.speechModel} pause={api.pauseSpeechModel} />}
      {api.language && api.setLanguage && <MeetingLanguageSetting read={api.language} save={api.setLanguage} />}
      {api.model && api.setModel && providers && <MeetingModelSetting read={api.model} save={api.setModel} providers={providers} gatewayRevision={gatewayRevision} />}
      <p className="settings-note">{t("meetingPrivacy")}</p>
      {api.scribe && <div><button type="button" className="button" onClick={() => requestSettingsSection("autoYes")}>{t("meetingScribeManage")}</button></div>}
    </section>
    {api.share && <SharePreferences api={api.share} />}
    {api.gateway && api.setGateway && <MeetingGatewaySetting read={api.gateway} save={api.setGateway} onChange={() => setGatewayRevision(n => n + 1)} />}
  </>;
}
/** A recording made elsewhere: an icon in the list's header, with the file picker under it. */
export function ImportRecording({ api, onImported, onFailed }: { api: LocalMeetings; onImported: (id: string) => void; onFailed: (failed: boolean) => void }) {
  const { t } = useLanguage();
  const pick = async (input: HTMLInputElement) => {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    onFailed(false);
    try { onImported(await api.import(file)); } catch { onFailed(true); }
  };
  return <label className="swiftLib-round meeting-import" title={t("meetingImport")}>
    <span className="visually-hidden">{t("meetingImport")}</span><Icon name="import" />
    <input type="file" accept=".wav,audio/wav" onChange={(event) => void pick(event.currentTarget)} />
  </label>;
}

type RecordingPage = { kind: "recording"; id: string } | { kind: "live" } | { kind: "people" | "projects"; name: string };

export function LocalLibrary({
  api,
  chrome,
  query,
  data,
  initial = null,
  onOpenPerson,
  recording,
  recordingControl,
}: {
  api: LocalMeetings;
  data: NoteData;

  chrome: ReactNode;
  query: string;
  initial?: string | null;
  onOpenPerson?: (personId: string, meetingId: string) => void;
  /** The shell's one capture subscription; the live entry rides on it without a second poll. */
  recording?: RecordingStatus;
  recordingControl?: RecordingController;
}) {
  const { t, lang } = useLanguage();
  const readRows = useCallback(async () => api.library ? api.library() : (await api.list()).meetings, [api]);
  const { value, error } = useRead(readRows, true);
  const [history, navigate] = useState<RecordingPage[]>(initial ? [{ kind: "recording", id: initial }] : []);
  const [removed, setRemoved] = useState<ReadonlySet<string>>(() => new Set());
  const rows = (value ?? []).filter(row => !removed.has(row.id));
  const rowTools = useRecordingRowTools(api, data, (id) => {
    setRemoved(previous => new Set(previous).add(id));
    navigate(pages => pages.filter(page => page.kind !== "recording" || page.id !== id));
  });
  const needle = query.trim().toLocaleLowerCase();
  const [hits, setHits] = useState<{ needle: string; rows: MeetingRow[] }>();
  const [searchError, setSearchError] = useState("");
  useEffect(() => {
    if (!needle || !api.library) return;
    let active = true;
    const search = api.library;
    const timer = setTimeout(() => {
      search(needle).then((rows) => {
        if (active) { setHits({ needle, rows }); setSearchError(""); }
      }, () => { if (active) setSearchError(needle); });
    }, 180);
    return () => { active = false; clearTimeout(timer); };
  }, [api, needle, value]);
  const filtered = needle && hits?.needle === needle ? hits.rows.filter(row => !removed.has(row.id)) : rows.filter((r) =>
    [r.title || t("meetingUntitled"), r.tldr, ...(r.people ?? []), ...(r.projects ?? [])]
      .some((text) => text?.toLocaleLowerCase().includes(needle)),
  );
  const live = activeCapture(recording);
  // Once the capture stops, its live page becomes the meeting it recorded.
  const [liveSession, setLiveSession] = useState(live?.sessionId ?? null);
  if ((live?.sessionId ?? null) !== liveSession) {
    setLiveSession(live?.sessionId ?? null);
    const stopped = liveSession;
    if (!live && stopped) navigate(pages => pages.map(page => page.kind === "live" ? { kind: "recording", id: stopped } : page));
  }
  const page = history.at(-1) ?? (filtered[0] && { kind: "recording", id: filtered[0].id } satisfies RecordingPage);
  const id = page?.kind === "recording" ? page.id : undefined;
  const open = (next: RecordingPage) => navigate((previous) => [...(previous.length || !page ? previous : [page]), next]);
  const select = (id: string) => navigate([{ kind: "recording", id }]);
  return (
    <div className="swiftLib meeting-library">
      <aside className="swiftLib-list">
        {chrome}
        {live && <LiveCaptureCard recording={live} current={page?.kind === "live"} onOpen={() => open({ kind: "live" })} />}
        {rowTools.overlay}
        {(error || (needle && searchError === needle)) && <p role="alert">{t("meetingLoadError")}</p>}
        {!value && !error && <p className="loading" role="status">{t("loading")}</p>}
        <div className="meeting-list swiftLib-listScroll">
          {rows.length > 0 && filtered.length === 0 && <p className="swiftLib-noMatch">{t("libraryUiNoMatch")}</p>}
          {recordingDays(filtered, lang, t).map(day => <section key={day.key} className="swiftLib-day">
            <h3 className="swiftLib-dayHeading">{day.label}</h3>
            <ul className="swiftLib-cards">{day.meetings.map(row => <li key={row.id}>
              <button type="button" className="swiftLib-row" aria-current={id === row.id} onClick={() => select(row.id)} {...rowTools.rowProps(row)}>
                <span className="swiftLib-rowMain"><span className="swiftLib-rowTitle">{row.title || t("meetingUntitled")}</span>
                  <span className="swiftLib-rowMeta">{[new Date(row.createdAt).toLocaleTimeString(lang, { hour: "numeric", minute: "2-digit" }),
                    row.durationMs || (row.durationMs === 0 && row.phase === "complete") ? duration(row.durationMs / 1000, lang) : null, row.phase === "complete" ? null : t(phases[row.phase])].filter(Boolean).join(t("actionsUi.separator"))}</span>
                </span>
              </button>
            </li>)}</ul>
          </section>)}
        </div>
      </aside>
      <section className="swiftLib-detail">
        {history.length > 1 && <button type="button" className="swiftLib-round meeting-back" aria-label={t("memoryBack")} title={t("memoryBack")} onClick={() => navigate((pages) => pages.slice(0, -1))}><Icon name="back" /></button>}
        {page?.kind === "live" && live ? (
            <LiveCaptureStage key={live.sessionId} api={api} recording={live} control={recordingControl} />
          ) : id ? (
            <MeetingPage data={data} key={id} id={id} api={api} row={rows.find((r) => r.id === id)} open={open} onOpenPerson={onOpenPerson} />
          ) : page && page.kind !== "recording" && page.kind !== "live" ? (
            <article className="meeting-document">
              <small>{t(page.kind === "people" ? "memoryPeople" : "memoryProjects")}</small>
              <h2>{page.name}</h2>
              <h3>{t("meetingRecordings")}</h3>
              <div className="meeting-list">{rows.filter((r) => r[page.kind]?.includes(page.name)).map((r) =>
                <button key={r.id} onClick={() => open({ kind: "recording", id: r.id })} {...rowTools.rowProps(r)}>
                  <strong>{r.title || t("meetingUntitled")}</strong><small>{new Date(r.createdAt).toLocaleDateString(lang)}</small>
                </button>)}</div>
            </article>
          ) : value ? (
            <div className="meeting-empty">{t(rows.length ? "libraryUiNoMatch" : "meetingNoRecordings")}</div>
          ) : null}
      </section>
    </div>
  );
}
function MeetingPage({ data, api, id, row, open, onOpenPerson }: { onOpenPerson?: (personId: string, meetingId: string) => void; data: NoteData; api: LocalMeetings; id: string; row?: MeetingRow; open: (page: RecordingPage) => void }) {

  const { t, lang } = useLanguage();
  const playback = useRecordingPlayback(id, api.getAudio);
  const read = useCallback(() => api.detail(id), [api, id]);
  const [detailRevision, setDetailRevision] = useState(0);
  const refreshDetail = useCallback(() => setDetailRevision((previous) => previous + 1), []);
  const { value, error, revision: readRevision } = useRead<LocalDetail>(read, true, detailRevision, true);
  // After a saved edit, the next edit waits for a detail read made after it, so it never sends a stale revision.
  const edits = { onSaved: refreshDetail, settling: readRevision !== detailRevision };
  const speakers = useSpeakerControls(api, id, value?.speakers, refreshDetail);
  const action = useMeetingResummarize({ api, detail: value });
  const [tab, setTab] = useState<"notes" | "transcript">("notes");
  const [retryError, setRetryError] = useState<StringKey>();
  const [retrying, setRetrying] = useState(false);
  const [redrawing, setRedrawing] = useState(false);
  const [cleared, setCleared] = useState(false);
  const words = diagramCopy[lang];
  // The Brain only returns open and snoozed promises, so a receipt missing from it is done or dropped
  // and no longer belongs at the top of the notes. Until the Brain answers (or when it can't), all show.
  const [live, setLive] = useState<ReadonlySet<string> | null>(null);
  const readIndex = data.memoryIndex;
  // Read again on the detail's own 1.5 s beat, and at once when the note gains or loses a to-do, so a new
  // to-do appears and a finished one leaves while the note is open.
  const receipts = (value?.meeting.notes?.promises ?? []).map((p) => p.receipt ?? "").join("|");
  useEffect(() => {
    if (!readIndex) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const update = async () => {
      try {
        const index = await readIndex();
        if (active) setLive(new Set(index.promises.filter((p) => p.status === "open" || p.status === "snoozed").map((p) => p.id)));
      } catch { /* keep what was last known */ }
      if (active) timer = setTimeout(() => void update(), 1500);
    };
    void update();
    return () => { active = false; clearTimeout(timer); };
  }, [readIndex, id, receipts]);
  // The detail is re-read every 1.5 s: key the PDF on content so it is made once per version.
  const done = value?.meeting.phase === "complete" ? withEffectiveDues(value.meeting, value.promiseStates) : null;
  const pdfDiagram = value?.diagramStale ? null : value?.diagram;
  const notesVersion = value?.notesVersion;
  const pdfKey = done?.notes ? JSON.stringify([notesVersion, done.id, done.notes, pdfDiagram ?? null, lang]) : "";
  const pdf = useMemo<MeetingPdf | undefined>(() => {
    if (!pdfKey || !data.printPdf || !done) return undefined;
    const meeting = done, diagram = pdfDiagram, print = data.printPdf;
    return { notesVersion, make: async () => print(await meetingPdfHtml(meeting, diagram, {
      summary: t("summary"), decisions: t("decisions"), promises: t("meetingPromises"), noDue: t("meetingNoDue"), footer: words.footer,
    }, lang, t("meetingUntitled"))) };
    // pdfKey stands for the meeting, diagram and language it is made from.
  }, [pdfKey, notesVersion, data.printPdf]);
  if (!value) return <p role="status">{t(error ? "meetingLoadError" : "loading")}</p>;
  const m = value.meeting;
  const notes = m.notes;
  const writer = notes?.writerModel;
  const showWriter = tab !== "transcript" && writer && writer !== "claude-opus-5-5";
  const sent = withEffectiveDues(m, value.promiseStates);
  const people = m.participants ?? (row?.people ?? []).map(name => ({ name, personId: null }));
  const diagram = m.phase === "complete" ? value.diagram : null;
  const title = notes?.title || row?.title || t("meetingUntitled");
  const { actionRevision, noteModel } = value;
  const readyToGenerate = m.phase === "transcriptReady" && !notes && value.canResummarize;
  const retryAvailable = !!actionRevision && noteModel !== undefined;
  const metered = noteModel?.allowMetered === true && (value.canResummarize || (m.phase === "failed" && !notes && m.segments.length > 0));
  const nextStep = readyToGenerate ? m.nextStep : undefined;
  const processingError = m.error && meetingActionFailureCopy({ message: m.error }, nextStep ? "meetingNotesWaiting" : "meetingFailedHelp");
  const settingsStep = nextStep && nextStep !== "tryAgain" ? noteSteps[nextStep] : undefined;
  const todos = (notes?.promises ?? []).map((p, i) => ({ p, i })).filter(({ p }) => !(live && p.receipt && !live.has(p.receipt)));
  return (
    <RecordingDetailTools api={api} data={data} meeting={sent} title={title}
      ask={value.localOnly ? undefined : <MeetingChatButton api={api} data={data} meeting={m} />}
      summarize={value.localOnly || readyToGenerate ? undefined : action.item} redoSpeakers={speakers.redo}>
      {({ transcriptAction, feedback }) => <article className="swiftLib-noteInner meeting-document">
      <header className="swiftLib-noteHeading">
        <h2 className="swiftLib-noteTitle">{title}</h2>
        <p className="swiftLib-noteDate">
          {[dateAndTime(new Date(m.createdAt).toISOString(), lang), m.durationMs || m.phase === "complete" ? duration(m.durationMs / 1000, lang) : null].filter(Boolean).join(t("actionsUi.separator"))}
        </p>
        {showWriter && <p className="swiftLib-noteDate">
          {t("meetingNotesWrittenBy").replace("{model}", modelShort(writer))}
          {writer === "gpt-6-luna" && <>{t("actionsUi.separator")}<button type="button" className="meeting-note-connect"
            onClick={() => openSettingsPage(noteSteps.connectAi.section)}>{t("meetingNotesConnectClaude")}</button></>}
        </p>}
      </header>
      <MeetingPeople api={api} detail={value} {...edits} people={people} onOpenPerson={onOpenPerson} open={open} />
      {row?.projects?.length ? (
        <section className="meeting-links">
          <strong>{t("memoryProjects")}</strong>
          {row.projects.map(name => <button type="button" className="meeting-citation" key={name} onClick={() => open({ kind: "projects", name })}>{name}</button>)}
        </section>
      ) : null}
      {playback.status !== "missing" && <RecordingAudioBar playback={playback} />}
      <div className="recording-tools-tabs">
        <div className="swiftLib-tabs" role="tablist">
          {(["notes", "transcript"] as const).map((item) => (
            <button key={item} type="button" role="tab" aria-selected={tab === item} className="swiftLib-segment"
              onClick={() => setTab(item)}>{t(item === "notes" ? "libraryUiNotes" : "transcript")}</button>
          ))}
        </div>
        {tab === "transcript" && transcriptAction}
      </div>
      {action.status}
      {feedback}
      {metered && <p className="meeting-actions-status">{t("meetingActionsMeteredNotice")}</p>}
      {m.phase !== "complete" && (
        <section role="status" className="meeting-progress">
          <h3>{t(phases[m.phase])}</h3>
          {m.phase === "downloading" && (
            <>
              <progress value={value.downloaded} max={value.total} />
              <small>
                {t("meetingDownloadProgress").replace("{done}", String(Math.floor(value.downloaded / 1e6))).replace("{total}", String(Math.ceil(value.total / 1e6)))}
              </small>
            </>
          )}
          {m.phase === "transcriptReady" && !m.error && <p>{t("meetingAutomaticOff")}</p>}
          {processingError && <p>{t(processingError)}</p>}
          <div className="meeting-next-step">
          {settingsStep && <button className="button primary" type="button"
            onClick={() => openSettingsPage(settingsStep.section)}>{t(settingsStep.label)}</button>}
          {(readyToGenerate || m.phase === "failed") && (
            <button
              className="button"
              type="button"
              disabled={!retryAvailable || retrying || action.busy}
              onClick={async () => {
                if (!retryAvailable || retrying || action.busy) return;
                setRetrying(true);
                setRetryError(undefined);
                try {
                  await api.retry(id, { expectedRevision: actionRevision, expectedNoteModel: noteModel });
                } catch (error) {
                  setRetryError(meetingActionFailureCopy(error, "meetingRetryFailed"));
                } finally {
                  setRetrying(false);
                  refreshDetail();
                }
              }}
            >
              {t(readyToGenerate && nextStep !== "tryAgain" ? "meetingActionsGenerate" : "meetingRetry")}
            </button>
          )}
          </div>
          {retryError && <p role="alert">{t(retryError)}</p>}
        </section>
      )}
      {!!m.missing?.length && <p className="meeting-actions-status">{t("meetingMissingPart").replace("{times}",
        m.missing.map(part => `${stamp(part.startMs)}${t("rangeSeparator")}${stamp(part.endMs)}`).filter((time, i, all) => all.indexOf(time) === i).join(", "))}</p>}
      {tab === "transcript" ? (
        <section className="swiftLib-card">
          {playback.status === "missing" && value.speakers?.resplit !== "noAudio" && <p className="recording-audio-status" role="status">{t("meetingAudioMissing")}</p>}
          {speakers.header}
          <ol className="swiftLib-transcriptList">
            {m.segments.map((s, i) => {
              const speaker = value.speakers?.turns[i];
              const canSeek = playback.canSeekSegment(s.startMs, s.channel);
              const seek = () => playback.seek(s.startMs / 1000);
              const time = `${stamp(s.startMs)}${t("rangeSeparator")}${stamp(s.endMs)}`;
              return <li className="swiftLib-turn" key={i} id={"segment-" + i}>
                <div className="swiftLib-segmentHead">
                  <SpeakerLabel speaker={speaker} channel={s.channel} onEdit={speaker && speakers.canEdit ? () => speakers.edit(speaker, i) : undefined} />
                  {canSeek ? <button type="button" className="swiftLib-segmentTime recording-audio-segment"
                    aria-label={t("meetingAudioSeekTo").replace("{time}", stamp(s.startMs))} onClick={seek}>{time}</button>
                    : <span className="swiftLib-segmentTime">{time}</span>}
                </div>
                <p>{canSeek ? <span className="recording-audio-segment-text"
                  onClick={() => { if (document.getSelection()?.isCollapsed !== false) seek(); }}>{s.text}</span> : s.text}</p>
              </li>;
            })}
          </ol>
          {speakers.dialog}
        </section>
      ) : (
        <>
          {notes && (
          <>
            {todos.length > 0 && (
              <section className="swiftLib-card meeting-todos" data-note-ref="todos">
                <h3>{t("todosTitle")}</h3>
                {todos.map(({ p, i }) => {
                  const span = m.segments[p.segment];
                  const { due: effective } = effectiveDue(value.promiseStates, p.receipt);
                  return (
                    <div key={i} className="meeting-todo-row" data-note-ref={"promise:" + i}>
                      <p>{p.what}</p>
                      <div className="meeting-todo-meta">
                        <span>{p.who}</span>
                        <MeetingPromiseDue api={api} detail={value} {...edits} receipt={p.receipt} noted={p.due} />
                        {span && (
                          <button
                            type="button"
                            onClick={() => {
                              setTab("transcript");
                              requestAnimationFrame(() =>
                                document
                                  .getElementById("segment-" + p.segment)
                                  ?.scrollIntoView({ block: "center" }),
                              );
                            }}
                          >
                            {stamp(span.startMs)}{t("rangeSeparator")}{stamp(span.endMs)}
                          </button>
                        )}
                        {done && <MeetingPromiseAction promise={p} meetingId={m.id} index={i} title={title} summary={notes.tldr} effectiveDue={effective} />}
                      </div>
                    </div>
                  );
                })}
              </section>
            )}
            <section className="swiftLib-card" data-note-ref="summary">
              <h3>{t("summary")}</h3>
              <MeetingSummary data={data} text={notes.tldr} />
            </section>
            {notes.decisions.length > 0 && (
              <section className="swiftLib-card">
                <h3>{t("decisions")}</h3>
                {notes.decisions.map((d, i) => (
                  <p key={i} data-note-ref={"decision:" + i}>{d}</p>
                ))}
              </section>
            )}
            {notes.topics.map((topic, i) => !value.localOnly && ["참석자", "프로젝트", "Participants", "Projects"].includes(topic.title.trim()) && row ? null : (
              <section key={i} className="swiftLib-card" data-note-ref={"topic:" + i}>
                <h3>{topic.title}</h3>
                <MarkdownContent data={data} variant="wiki" source={topic.body} />
              </section>
            ))}
            {!value.localOnly && (diagram || (done && value.diagramNeedsDraw && api.redrawDiagram)) && (
              <section className="swiftLib-card meeting-diagram-card">
                <div className="meeting-diagram-head">
                  <h3>{words.title}</h3>
                  {api.redrawDiagram && (
                    <button type="button" className="meeting-diagram-redraw" disabled={redrawing || value.drawing}
                      onClick={async () => {
                        setRedrawing(true);
                        try { await api.redrawDiagram!(m.id); } catch { /* the current diagram stays */ } finally { setRedrawing(false); }
                      }}>
                      {redrawing || value.drawing ? words.drawing : diagram ? words.redraw : words.draw}
                    </button>
                  )}
                </div>
                {value.diagramStale && <p className="meeting-actions-status">{t("meetingActionsStaleDiagram")}</p>}
                {diagram && <div className="meeting-diagram-scroll"><MeetingDiagram spec={diagram} onSelect={showNoteRef} /></div>}
              </section>
            )}
            {api.snapshotUrl && !cleared && value.snapshots?.length ? (
              <MeetingSnapshots items={value.snapshots} src={(at) => api.snapshotUrl!(m.id, at)}
                onDelete={api.deleteSnapshots ? async () => { await api.deleteSnapshots!(m.id); setCleared(true); } : undefined} />
            ) : null}
            <div className="meeting-correction-row"><MeetingNoteCorrection api={api} detail={value} {...edits} /></div>
          </>
          )}
          {api.draft && (
            <section className="swiftLib-card">
              <h3>{t("meetingDraftTitle")}</h3>
              <MeetingDraftEditor draft={api.draft} meetingId={m.id} />
            </section>
          )}
          {notes && !value.localOnly && api.share && m.phase === "complete" && <MeetingShareCard key={m.id} api={api.share} meeting={sent} pdf={pdf} notesVersion={notesVersion} openLink={data.openMarkdownLink} />}
        </>
      )}
      <RecordingOptions api={api} id={id} meeting={m} localOnly={value.localOnly} />
    </article>}
    </RecordingDetailTools>
  );
}

/** What is rarely needed, folded under the recording: what leaves this Mac, and what wrote the text. */
function RecordingOptions({ api, id, meeting, localOnly }: { api: LocalMeetings; id: string; meeting: LocalMeeting; localOnly?: boolean }) {
  const { t } = useLanguage();
  const exclusion = !localOnly && api.autoYes;
  const transfer = !localOnly && api.deviceTransfer;
  const mark = meeting.provider ? agentMark({ provider: meeting.provider, model: meeting.model }) : null;
  if (!exclusion && !transfer && !meeting.transcription && !meeting.provider) return null;
  return <details className="meeting-options">
    <summary><Icon name="chevron" />{t("meetingOptions")}</summary>
    {exclusion && <RecordingExclusion api={exclusion} id={id} />}
    {transfer && <TransferOnce api={api} meetingId={id} />}
    {meeting.transcription && <small>{t(({ local: "meetingScribeStatusLocal", elevenLabs: "meetingScribeStatusCloud", mixed: "meetingScribeStatusMixed" } as const)[meeting.transcription])}</small>}
    {meeting.provider && <small className="meeting-model">{mark ? <><ProviderLogo mark={mark} size={14} />{modelDisplay(meeting.provider, meeting.model)}</>
      : [meeting.provider, meeting.model].filter(Boolean).join(t("actionsUi.separator"))}</small>}
  </details>;
}
