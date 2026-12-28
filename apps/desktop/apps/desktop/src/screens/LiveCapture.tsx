import { RecordingExclusion } from "../components/settings/AutoYes";
import { useRef, useState } from "react";
import type { LocalMeetings } from "../data/localMeetings";
import type { LiveLine, LiveRecordingStatus, RecordingController } from "../data/recording";
import type { Translate } from "../strings/catalog";
import { transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";
import { LiveMeetingPeople, useLiveEvent } from "../components/LiveMeetingPeople";
import { MeetingDraftEditor, type DraftFlush } from "../components/MeetingDraft";
import { recordingBadges, RecordingHints } from "../components/RecordControl";
import "../styles/live-capture.css";

const stamp = (ms: number) =>
  Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");

/**
 * The recording in progress, or null. It stays until its meeting is saved: also while a lost microphone is
 * opened again and while it is finishing. A start is not one yet, since nothing remains when it is taken back.
 */
export function activeCapture(recording: LiveRecordingStatus | null | undefined): LiveRecordingStatus | null {
  if (!recording?.sessionId) return null;
  return ["recording", "paused", "recovering", "stopping"].includes(recording.phase) ? recording : null;
}

function channelLabel(line: LiveLine, t: Translate): string {
  return line.channel === "system" ? t("meetingSystem") : t("meetingMic");
}

/** The pinned list-column entry for a recording in progress; the Library keeps browsing around it. */
export function LiveCaptureCard({ recording, current, onOpen }: {
  recording: LiveRecordingStatus;
  current: boolean;
  onOpen: () => void;
}) {
  const { t, lang } = useLanguage();
  return (
    <div className="meeting-live-block">
      <button type="button" className="swiftLib-row meeting-live-card" aria-current={current || undefined} onClick={onOpen}>
        <span className="swiftLib-rowMain">
          <span className="swiftLib-liveTitle"><span className="swiftLib-liveDot" />{t("libraryUiRecordingNow")}</span>
          <span className="swiftLib-rowMeta">{recording.phase === "recording" ? transcriptTime(recording.elapsedMs / 1000, lang)
            : t(recording.phase === "paused" ? "libraryUiPaused" : recordingBadges[recording.phase])}</span>
        </span>
      </button>
      <RecordingHints recording={recording} className="meeting-live-warning" micOnly="libraryUiMicOnly" />
    </div>
  );
}

/** The stage for the recording in progress: source warnings, live text and the attached draft. */
export function LiveCaptureStage({ api, recording, control }: {
  api: LocalMeetings;
  recording: LiveRecordingStatus;
  control?: RecordingController;
}) {
  const { t, lang } = useLanguage();
  const live = recording.live ?? null;
  const { event, rename, connect } = useLiveEvent(api.liveEvent, recording.sessionId ?? null);
  const [stopping, setStopping] = useState(false);
  const busy = (control?.busy ?? false) || stopping || recording.phase === "stopping";
  const flushDraft = useRef<DraftFlush>({ current: null });
  const stop = async (keepLocal = false) => {
    setStopping(true);
    try {
      // The rough text reaches this recording before the stop does.
      await flushDraft.current.current?.();
      if (keepLocal) await control?.stopPrivate();
      else await control?.stop();
    } finally {
      setStopping(false);
    }
  };
  return (
    <article className="swiftLib-noteInner meeting-document meeting-live-stage">
      <header className="swiftLib-noteHeading">
        <h2 className="swiftLib-noteTitle">{event?.title || t("libraryUiRecordingNow")}</h2>
        <p className="swiftLib-noteDate">
          {t(recordingBadges[recording.phase])}{t("actionsUi.separator")}
          <span role="timer" aria-label={t("recordElapsed")}>{transcriptTime(recording.elapsedMs / 1000, lang)}</span>
        </p>
      </header>
      <LiveMeetingPeople event={event} onRename={rename} onConnect={connect} />
      <RecordingHints recording={recording} className="meeting-live-warning" />
      {control && (
        <div className="record-control meeting-live-controls" role="group" aria-label={t("recordingControls")}>
          {recording.phase === "paused" || recording.phase === "recovering"
            ? <button type="button" className="button" disabled={busy} onClick={() => void control.resume()}>{t("recordResume")}</button>
            : <button type="button" className="button" disabled={busy} onClick={() => void control.pause()}>{t("recordPause")}</button>}
          <button type="button" className="button" disabled={busy} onClick={() => void stop()}>
            {t("recordStop")}
          </button>
          {api.scribe && <button type="button" className="button" disabled={busy} onClick={() => void stop(true)}>
            {t("meetingScribeStopLocal")}
          </button>}
        </div>
      )}
      <section className="swiftLib-card">
        <h3>{t("libraryUiLiveTranscript")}</h3>
        {live?.unavailable
          ? <p className="meeting-live-idle" role="status">{t("libraryUiLiveUnavailable")}</p>
          : live && !live.active && (live.lines.length > 0 || live.provisional.length > 0) &&
            <p className="meeting-live-idle" role="status">{t("libraryUiLiveIdle")}</p>}
        {live && live.lines.length > 0 ? (
          <ol className="meeting-live-lines">
            {live.lines.map((line, i) => (
              <li className="meeting-live-line" key={i}>
                <span className="meeting-live-lineHead">
                  <small>{channelLabel(line, t)}</small>
                  <span className="swiftLib-segmentTime">{stamp(line.startMs)}{t("rangeSeparator")}{stamp(line.endMs)}</span>
                </span>
                <p>{line.text}</p>
              </li>
            ))}
          </ol>
        ) : !live?.provisional.length && !live?.unavailable ? (
          <p className="meeting-live-empty">{t("libraryUiLiveWaiting")}</p>
        ) : null}
        {live && live.provisional.length > 0 && (
          <div className="meeting-live-provisional">
            {live.provisional.map((line, i) => (
              <p key={i}>
                <small>{t("libraryUiProvisional")}{t("actionsUi.separator")}{channelLabel(line, t)}</small>{" "}{line.text}
              </p>
            ))}
          </div>
        )}
      </section>
      {api.autoYes && recording.sessionId && <RecordingExclusion key={recording.sessionId} api={api.autoYes} id={recording.sessionId} />}
      {api.draft && recording.sessionId && (
        <section className="swiftLib-card">
          <h3>{t("meetingDraftTitle")}</h3>
          <MeetingDraftEditor draft={api.draft} meetingId={recording.sessionId} flushRef={flushDraft.current} />
        </section>
      )}
    </article>
  );
}
