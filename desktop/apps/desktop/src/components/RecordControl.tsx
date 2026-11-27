import { useRecording } from "../data/recording";
import type { RecordingPhase } from "../data/recording";
import type { StringKey } from "../strings/catalog";
import { transcriptTime } from "../strings/format";
import { useLanguage } from "../strings/language";

const badges: Record<RecordingPhase, StringKey> = {
  idle: "recordBadgeIdle",
  starting: "recordBadgeStarting",
  recording: "recordBadgeRecording",
  paused: "recordBadgePaused",
  stopping: "recordBadgeStopping",
  finished: "recordBadgeFinished",
  failed: "recordBadgeFailed",
  recovering: "recordBadgeRecovering",
};

export function RecordControl() {
  const { t, lang } = useLanguage();
  const recording = useRecording();
  const { phase, elapsedMs, recoverable } = recording.state;
  const busy = recording.busy;
  const stopButton = (
    <button type="button" className="button" disabled={busy} onClick={recording.stop}>
      {t("recordStop")}
    </button>
  );
  return (
    <div className="record-control" role="group" aria-label={t("record")}>
      {recording.issue !== null && <span role="alert">{t(recording.issue)}</span>}
      <span role="timer" aria-label={t("recordElapsed")}>{transcriptTime(elapsedMs / 1000, lang)}</span>
      <span className="record-badge">{t(badges[phase])}</span>
      {recoverable && (
        <button type="button" className="button" disabled={busy} onClick={recording.recover}>
          {t("recordRecover")}
        </button>
      )}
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
        <button type="button" className="button primary" disabled={busy} onClick={recording.start}>
          {t("record")}
        </button>
      )}
    </div>
  );
}
