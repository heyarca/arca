import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  promisesThisWeek,
  type LocalDetail,
  type LocalIndex,
  type LocalMeetings,
  type MeetingPhase,
} from "../data/localMeetings";
import type { DesktopData } from "../data/contract";
import type { MeetingModel } from "../data/localMeetings";
import { useLanguage } from "../strings/language";
import type { StringKey } from "../strings/catalog";
import "../styles/local-meetings.css";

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
const stamp = (ms: number) =>
  Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");

function useRead<T>(read: () => Promise<T>, repeat: boolean, revision = 0) {
  const [state, set] = useState<{ value?: T; error?: boolean }>({});
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function update() {
      try {
        const value = await read();
        if (active) set({ value });
      } catch {
        if (active) set((previous) => ({ ...previous, error: true }));
      }
      if (active && repeat) timer = setTimeout(() => void update(), 1500);
    }
    set({});
    void update();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [read, repeat, revision]);
  return state;
}
function MeetingModelSetting({ read, save, providers }: {
  read: NonNullable<LocalMeetings["model"]>;
  save: NonNullable<LocalMeetings["setModel"]>;
  providers: NonNullable<DesktopData["listChatProviders"]>;
}) {
  const { t } = useLanguage();
  const settings = useRead(read, false);
  const [revision, setRevision] = useState(0);
  const refresh = useCallback(() => setRevision(n => n + 1), []);
  const catalog = useRead(providers, false, revision);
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
  const [updated, setUpdated] = useState<MeetingModel>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const selected = updated ?? settings.value;
  const options = (catalog.value ?? []).filter(p => p.available && p.subscription).flatMap(p =>
    p.models.map(m => ({ label: p.name + " · " + m.name, choice: { provider: p.id, model: m.id } })));
  const id = (item: MeetingModel) => JSON.stringify([item.provider, item.model]);
  return <label>{t("meetingModel")}
    <select disabled={busy || settings.value === undefined || !catalog.value} value={selected ? id(selected) : ""} onChange={async e => {
      const choice = options.find(o => id(o.choice) === e.currentTarget.value)?.choice;
      if (!choice) return;
      setBusy(true); setFailed(false);
      try { setUpdated(await save(choice)); } catch { setFailed(true); } finally { setBusy(false); }
    }}>
      {!selected && <option value="">{t("meetingModelDefault")}</option>}
      {selected && !options.some(o => id(o.choice) === id(selected)) &&
        <option value={id(selected)}>{`${selected.provider} · ${selected.model} (${t("aiAttention")})`}</option>}
      {options.map(o => <option key={id(o.choice)} value={id(o.choice)}>{o.label}</option>)}
    </select>
    {(settings.error || catalog.error || failed) && <small role="alert">{t("meetingLoadError")}</small>}
  </label>;
}
export function MeetingPreferences({ api, providers }: { api: LocalMeetings; providers?: DesktopData["listChatProviders"] }) {
  const { t } = useLanguage();
  const { value, error } = useRead(api.automatic, false);
  const [updated, setUpdated] = useState<boolean>();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  return (
    <div className="meeting-setting">
      <label>
        <input
          type="checkbox"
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
        />{" "}
        {t("meetingAuto")}
      </label>
      {api.model && api.setModel && providers && <MeetingModelSetting read={api.model} save={api.setModel} providers={providers} />}
      <small>{t("meetingPrivacy")}</small>
      {(error || failed) && <p role="alert">{t("meetingLoadError")}</p>}
    </div>
  );
}
export function LocalLibrary({
  api,
  chrome,
  query,
  liveStage,
  initial = null,
}: {
  api: LocalMeetings;
  chrome: ReactNode;
  query: string;
  liveStage: ReactNode;
  initial?: string | null;
}) {
  const { t, lang } = useLanguage();
  const { value, error } = useRead(api.list, true);
  const [selected, select] = useState<string | null>(initial);
  const [failed, setFailed] = useState(false);
  const rows = value?.meetings ?? [];
  const filtered = rows.filter((r) =>
    (r.title || t("meetingUntitled")).toLowerCase().includes(query.toLowerCase()),
  );
  const id = selected ?? rows[0]?.id;
  return (
    <div className="swiftLib">
      <aside className="swiftLib-list">
        {chrome}
        <label className="button meeting-import">
          {t("meetingImport")}
          <input
            type="file"
            accept=".wav,audio/wav"
            onChange={async (e) => {
              const file = e.currentTarget.files?.[0];
              e.currentTarget.value = "";
              if (!file) return;
              setFailed(false);
              try {
                select(await api.import(file));
              } catch {
                setFailed(true);
              }
            }}
          />
        </label>
        {failed && <p role="alert">{t("meetingImportError")}</p>}
        {error && <p role="alert">{t("meetingLoadError")}</p>}
        {!value && !error && <p className="loading" role="status">{t("loading")}</p>}
        <div className="meeting-list">
          {rows.length > 0 && filtered.length === 0 && <p className="swiftLib-noMatch">{t("libraryUiNoMatch")}</p>}
          {filtered.map((row) => (
            <button type="button" aria-current={id === row.id} key={row.id} onClick={() => select(row.id)}>
              <strong>{row.title || t("meetingUntitled")}</strong>
              <small>
                {new Date(row.createdAt).toLocaleString(lang)}{t("actionsUi.separator")}{t(phases[row.phase])}
              </small>
            </button>
          ))}
        </div>
      </aside>
      <section className="swiftLib-detail">
        {liveStage ||
          (id ? (
            <MeetingPage key={id} id={id} api={api} />
          ) : value ? (
            <div className="meeting-empty">{t("meetingNoRecordings")}</div>
          ) : null)}
      </section>
    </div>
  );
}
function MeetingPage({ api, id }: { api: LocalMeetings; id: string }) {
  const { t, lang } = useLanguage();
  const read = useCallback(() => api.detail(id), [api, id]);
  const { value, error } = useRead<LocalDetail>(read, true);
  const [tab, setTab] = useState<"notes" | "transcript">("notes");
  const [retryError, setRetryError] = useState(false);
  if (!value) return <p role="status">{t(error ? "meetingLoadError" : "loading")}</p>;
  const m = value.meeting;
  const notes = m.notes;
  return (
    <article className="swiftLib-noteInner meeting-document">
      <header className="swiftLib-noteHeading">
        <h2 className="swiftLib-noteTitle">{notes?.title || t("meetingUntitled")}</h2>
        <p className="swiftLib-noteDate">
          {new Date(m.createdAt).toLocaleString(lang)}{t("actionsUi.separator")}{stamp(m.durationMs)}
        </p>
      </header>
      <div className="swiftLib-tabs swiftLib-glass" role="tablist">
        {(["notes", "transcript"] as const).map((item) => (
          <button
            key={item}
            role="tab"
            aria-selected={tab === item}
            className="swiftLib-segment"
            onClick={() => setTab(item)}
          >
            {t(item === "notes" ? "libraryUiNotes" : "transcript")}
          </button>
        ))}
      </div>
      {m.phase !== "complete" && (
        <section role="status">
          <p>{t(phases[m.phase])}</p>
          {m.phase === "downloading" && (
            <>
              <progress value={value.downloaded} max={value.total} />
              <small>
                {t("meetingDownloadProgress").replace("{done}", String(Math.floor(value.downloaded / 1e6))).replace("{total}", String(Math.ceil(value.total / 1e6)))}
              </small>
            </>
          )}
          {m.error && <p>{m.error}</p>}
          {m.phase === "failed" && (
            <button
              className="button"
              onClick={async () => {
                try {
                  await api.retry(id);
                  setRetryError(false);
                } catch {
                  setRetryError(true);
                }
              }}
            >
              {t("meetingRetry")}
            </button>
          )}
          {retryError && <p role="alert">{t("meetingLoadError")}</p>}
        </section>
      )}
      {m.provider && (
        <small>
          {m.provider}{t("actionsUi.separator")}{m.model}
        </small>
      )}
      {tab === "transcript" ? (
        <section className="swiftLib-card">
          {m.segments.map((s, i) => (
            <p key={i} id={"segment-" + i}>
              <small>
                {stamp(s.startMs)}{t("rangeSeparator")}{stamp(s.endMs)}{" "}
                {s.channel && t(s.channel === "mic" ? "meetingMic" : "meetingSystem")}
              </small>
              <br />
              {s.text}
            </p>
          ))}
        </section>
      ) : (
        notes && (
          <>
            <section className="swiftLib-card">
              <h3>{t("summary")}</h3>
              <p>{notes.tldr}</p>
            </section>
            {notes.decisions.length > 0 && (
              <section className="swiftLib-card">
                <h3>{t("decisions")}</h3>
                {notes.decisions.map((d, i) => (
                  <p key={i}>
                    <strong>{d}</strong>
                  </p>
                ))}
              </section>
            )}
            {notes.promises.length > 0 && (
              <section className="swiftLib-card">
                <h3>{t("meetingPromises")}</h3>
                {notes.promises.map((p, i) => {
                  const span = m.segments[p.segment];
                  return (
                    <p key={i}>
                      <strong>{p.who}</strong>{t("actionsUi.separator")}{p.what}
                      <br />
                      <small>
                        {p.due ?? t("meetingNoDue")}{t("actionsUi.separator")}
                        {span && (
                          <button
                            className="meeting-citation"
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
                      </small>
                    </p>
                  );
                })}
              </section>
            )}
            {notes.topics.map((topic, i) => (
              <section key={i} className="swiftLib-card">
                <h3>{topic.title}</h3>
                <p>{topic.body}</p>
              </section>
            ))}
          </>
        )
      )}
    </article>
  );
}
export function LocalInsights({ api }: { api: LocalMeetings }) {
  const { t } = useLanguage();
  const { value, error } = useRead<LocalIndex>(api.list, true);
  if (error && !value) return <p role="status">{t("meetingLoadError")}</p>;
  if (!value) return <div className="insights-list"><section><h2>{t("meetingWeek")}</h2><div className="workspace-skeleton" aria-hidden="true" /></section></div>;
  const recent = value.meetings.filter((m) => m.phase === "complete").slice(0, 8);
  const promises = promisesThisWeek(value, new Date());
  return (
    <div className="insights-list">
      <section>
        <h2>{t("meetingWeek")}</h2>
        {promises.length ? (
          promises.map(({ id, promise: p }, i) => (
            <article className="insights-card" key={id + i}>
              <strong>{p.who}</strong>{t("actionsUi.separator")}{p.what}
              <small>{p.due ?? t("meetingNoDue")}</small>
            </article>
          ))
        ) : (
          <p>{t("meetingNoPromises")}</p>
        )}
      </section>
      <section>
        <h2>{t("meetingRecent")}</h2>
        {recent.length ? (
          recent.map((row) => (
            <article className="insights-card" key={row.id}>
              <h3>{row.title}</h3>
              <p>{row.tldr}</p>
              <small>
                {row.provider}{t("actionsUi.separator")}{row.model}
              </small>
            </article>
          ))
        ) : (
          <p>{t("meetingNoNotes")}</p>
        )}
      </section>
    </div>
  );
}
