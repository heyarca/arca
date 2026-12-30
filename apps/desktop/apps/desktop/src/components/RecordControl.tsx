import { useEffect } from "react";
import { useRecording } from "../data/recording";
import { matches } from "../data/shortcuts";
import { SwiftGlyph } from "./SwiftGlyph";
import { Icon } from "./Icon";
import type { LiveRecordingStatus, RecordingPhase } from "../data/recording";
import type { StringKey } from "../strings/catalog";
import { modelProgress, transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";

export const recordingBadges: Record<RecordingPhase, StringKey> = {
  idle: "recordBadgeIdle",
  starting: "recordBadgeStarting",
  recording: "recordBadgeRecording",
  paused: "recordBadgePaused",
  stopping: "recordBadgeStopping",
  finished: "recordBadgeFinished",
  failed: "recordBadgeFailed",
  recovering: "recordBadgeRecovering",
};

/** What a running recording is missing, the worst first: without sound there may be nothing to keep. */
export function RecordingHints({ recording, className, micOnly = "recordErrorSystemAudio" }: {
  recording: LiveRecordingStatus; className: string; micOnly?: StringKey;
}) {
  const { t, lang } = useLanguage();
  const download = recording.speechDownload;
  return <>
    {recording.microphoneSilent && <p className={className} role="status">{t("recordMicrophoneSilent")}</p>}
    {recording.systemAudio === false && <p className={className} role="status">{t(micOnly)}</p>}
    <p className={download ? className : "visually-hidden"} role={download ? "status" : undefined} aria-live="polite" aria-atomic="true">
      <span className="visually-hidden">{download ? t("meetingSpeechDownloading") : ""}</span>
      {download && <span aria-hidden="true">{modelProgress(download.downloaded, download.total, lang, t("meetingSpeechDownloading"))}</span>}
    </p>
  </>;
}

type RecordingController = ReturnType<typeof useRecording>;
type RecordControlProps = { controller?: RecordingController; variant?: "panel" | "sidebar"; onRecord?: () => void; showIssue?: boolean; canManage?: boolean };

export function RecordControl(props: RecordControlProps) {
  return props.controller ? <RecordingButtons {...props} recording={props.controller} /> : <StandaloneRecording {...props} />;
}

function StandaloneRecording(props: RecordControlProps) {
  const recording = useRecording();
  return <RecordingButtons {...props} recording={recording} />;
}

function RecordingButtons({ recording, variant = "panel", onRecord, showIssue = true, canManage = true }: RecordControlProps & { recording: RecordingController }) {
  const { t, lang } = useLanguage();
  const { phase, elapsedMs, recoverable } = recording.state;
  const busy = recording.busy;
  const idle = phase === "idle" || phase === "finished" || phase === "failed";
  const start = onRecord ?? (() => recording.start());
  const stopLabel: StringKey = phase === "starting" ? "recordCancel" : "recordStop";
  useEffect(() => {
    if (variant !== "sidebar") return;
    const shortcut = (event: KeyboardEvent) => {
      // ⇧⌘N records; plain ⌘N is a new chat (App.tsx).
      if (!matches(event, "record.toggle") || event.repeat) return;
      event.preventDefault();
      if (!busy) start();
    };
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [variant, busy, start]);
  if (variant === "sidebar") {
    return <div className="sidebar-recording" role="group" aria-label={t("recordingControls")}>
      {showIssue && recording.issue !== null && <p className="recording-issue" role="alert">{t(recording.issue)}</p>}
      {idle ? <button type="button" className="sidebar-record-button" onClick={start} disabled={busy} aria-label={t("record")} title={`${t("record")} ${t("recordShortcut")}`}>
        <SwiftGlyph name="record" /><span>{t("record")}</span>
      </button> : <div className="sidebar-record-live">
        <span className="recording-dot" aria-hidden="true" />
        <div><strong>{t(recordingBadges[phase])}</strong><span role="timer" aria-label={t("recordElapsed")}>{transcriptTime(elapsedMs / 1000, lang)}</span></div>
        {phase === "recording" ? <button type="button" aria-label={t("recordPause")} title={t("recordPause")} disabled={busy} onClick={recording.pause}><Icon name="pause" /></button>
          : (phase === "paused" || phase === "recovering") && <button type="button" aria-label={t("recordResume")} title={t("recordResume")} disabled={busy || !canManage} onClick={recording.resume}><Icon name="play" /></button>}
        {/* A start keeps the control busy, and that is when it has to be possible to take it back. */}
        <button type="button" aria-label={t(stopLabel)} title={t(stopLabel)} disabled={phase !== "starting" && (busy || phase === "stopping")} onClick={recording.stop}><Icon name="stop" /></button>
      </div>}
      {recoverable && <button type="button" className="button recover-recording" disabled={busy || !canManage} onClick={recording.recover}>{t("recordRecover")}</button>}
      <RecordingHints recording={recording.state} className="recording-mic-only" />
    </div>;
  }
  const stopButton = (
    <button type="button" className="button" disabled={busy} onClick={recording.stop}>
      {t("recordStop")}
    </button>
  );
  return (
    <div className="record-control" role="group" aria-label={t("record")}>
      {recording.issue !== null && <span role="alert">{t(recording.issue)}</span>}
      <span role="timer" aria-label={t("recordElapsed")}>{transcriptTime(elapsedMs / 1000, lang)}</span>
      <span className="record-badge">{t(recordingBadges[phase])}</span>
      {recoverable && (
        <button type="button" className="button" disabled={busy} onClick={recording.recover}>
          {t("recordRecover")}
        </button>
      )}
      <RecordingHints recording={recording.state} className="recording-mic-only" />
      {phase === "recording" ? (
        <>
          <button type="button" className="button" disabled={busy} onClick={recording.pause}>{t("recordPause")}</button>
          {stopButton}
        </>
      ) : phase === "paused" || phase === "recovering" ? (
        <>
          <button type="button" className="button" disabled={busy} onClick={recording.resume}>{t("recordResume")}</button>
          {stopButton}
        </>
      ) : phase === "starting" || phase === "stopping" ? null : (
        <button type="button" className="button primary" disabled={busy} onClick={() => void recording.start()}>
          {t("record")}
        </button>
      )}
    </div>
  );
}
