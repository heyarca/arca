// Why the daemon refused a recording command, by the text it answers with (meetings/capture.rs).
// The window and the notch read the same table, so both say the same thing about the same failure.

export type RecordingRefusal =
  | "microphoneDenied" | "microphoneMissing" | "microphoneBusy" | "startFailed"
  | "alreadyRecording" | "cancelled" | "noRecording" | "nothingToRecover" | "operationFailed";

export const RECORDING_REFUSALS: Readonly<Record<string, RecordingRefusal>> = {
  "microphone access is denied": "microphoneDenied",
  "no microphone is available": "microphoneMissing",
  "the microphone is in use by another app": "microphoneBusy",
  "microphone could not start": "startFailed",
  "a recording is already active": "alreadyRecording",
  "the recording was cancelled": "cancelled",
  "no active recording": "noRecording",
  "no recoverable recording": "nothingToRecover",
  "the recording could not be paused": "operationFailed",
  "the recording could not be saved": "operationFailed",
};

/** Anything the table does not know is a command that failed for no reason a person could act on. */
export function recordingRefusal(error: unknown, otherwise: RecordingRefusal = "startFailed"): RecordingRefusal {
  if (!error || typeof error !== "object" || !("message" in error) || typeof error.message !== "string") return otherwise;
  return Object.hasOwn(RECORDING_REFUSALS, error.message) ? RECORDING_REFUSALS[error.message]! : otherwise;
}
