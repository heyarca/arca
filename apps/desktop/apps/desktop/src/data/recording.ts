import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { commands, events } from "../bindings";
import type { RecordingError as HostRecordingError, RecordingStatus } from "../bindings";
import type { StringKey } from "../strings/catalog";
import type { RecordingTranscription } from "./localMeetings";

export type { RecordingStatus };
/** The local capture service also says when there is no microphone and when another app holds it. */
export type RecordingError = HostRecordingError | { kind: "microphoneMissing" } | { kind: "microphoneBusy" };
export type RecordingPhase = RecordingStatus["phase"];
/** One recognized live line; the wire fields of the capture service's projection. */
export interface LiveLine { channel: string; startMs: number; endMs: number; text: string; }
/** Display-only speech recognition while a recording runs; never part of the saved transcript. */
export interface LiveTranscript {
  active: boolean;
  /** True when no recognizer can run (no local speech model, or it stepped back): live text is off. */
  unavailable?: boolean;
  lines: LiveLine[]; provisional: LiveLine[];
}
/** Capture status with the source and live-text fields the local capture service reports. */
export type LiveRecordingStatus = RecordingStatus & {
  /** False while only the microphone is recorded; system audio can still join. Absent before the microphone is heard. */
  systemAudio?: boolean | null;
  /** True after ten seconds of nothing but digital silence from the microphone. The recording goes on. */
  microphoneSilent?: boolean;
  /** The live projection, or null before the first live round and after the recording ends. */
  live?: LiveTranscript | null;
  speechDownload?: { downloaded: number; total: number } | null;
};

export interface RecordingData {
  status(): Promise<LiveRecordingStatus>;
  start(includeSystemAudio: boolean, transcription?: RecordingTranscription): Promise<RecordingStatus>;
  pause(): Promise<RecordingStatus>;
  resume(): Promise<RecordingStatus>;
  stop(transcription?: { transcription: "local" }): Promise<string | null>;
  recover(): Promise<string>;
  subscribe(onChange: (state: LiveRecordingStatus) => void): Promise<() => void>;
}

async function unwrap<T>(promise: Promise<{ status: "ok"; data: T } | { status: "error"; error: RecordingError }>): Promise<T> {
  const result = await promise;
  if (result.status === "error") throw result.error;
  return result.data;
}

export const recordingData: RecordingData = {
  status: () => commands.recordingStatus(),
  start: (includeSystemAudio) => unwrap(commands.recordingStart(includeSystemAudio)),
  pause: () => unwrap(commands.recordingPause()),
  resume: () => unwrap(commands.recordingResume()),
  stop: () => unwrap(commands.recordingStop()),
  recover: () => unwrap(commands.recordingRecover()),
  subscribe: async (onChange) => events.recordingStateChanged(getCurrentWebviewWindow()).listen(({ payload }) => onChange(payload)),
};

export function recordingIssue(error: unknown): StringKey | null {
  if (typeof error !== "object" || !error || !("kind" in error)) return "recordErrorStartFailed";
  switch (error.kind) {
    case "notLinked": return "recordErrorNotLinked";
    case "alreadyRecording": return "recordErrorAlreadyRecording";
    case "microphoneDenied": return "recordErrorMicrophoneDenied";
    case "microphoneMissing": return "recordErrorMicrophoneMissing";
    case "microphoneBusy": return "recordErrorMicrophoneBusy";
    case "systemAudioUnavailable": return "recordErrorSystemAudio";
    case "noRecording": return "recordErrorNoRecording";
    case "nothingToRecover": return "recordErrorNothingToRecover";
    case "operationFailed": return "recordErrorOperationFailed";
    default: return "recordErrorStartFailed";
  }
}

/** Why nothing records. Outdated as soon as something does, for example from the notch. */
const NOT_STARTED: ReadonlySet<StringKey> = new Set<StringKey>(["recordErrorMicrophoneDenied", "recordErrorMicrophoneMissing",
  "recordErrorMicrophoneBusy", "recordErrorStartFailed"]);

/** True when the live projection and reported sources are identical, so a poll can be dropped. */
function sameLive(previous: LiveRecordingStatus, next: LiveRecordingStatus): boolean {
  return previous.systemAudio === next.systemAudio && previous.microphoneSilent === next.microphoneSilent
    && previous.speechDownload?.downloaded === next.speechDownload?.downloaded
    && previous.speechDownload?.total === next.speechDownload?.total
    && JSON.stringify(previous.live ?? null) === JSON.stringify(next.live ?? null);
}

export function useRecording(data: RecordingData = recordingData, ownerGeneration?: number) {
  const [state, setState] = useState<LiveRecordingStatus>({ phase: "idle", elapsedMs: 0, sessionId: null, recoverable: false, generation: 0 });
  const [issue, setIssue] = useState<StringKey | null>(null);
  const [pending, setPending] = useState<{ request: number; generation: number | undefined } | null>(null);
  const busy = pending !== null && (ownerGeneration === undefined || pending.generation === ownerGeneration);
  const command = useRef(0);
  // Delivery fence: payloads and seed reads from an older sign-in generation
  // than the newest one seen are stale and never reach the state.
  const generation = useRef(0);

  useEffect(() => {
    let current = true;
    // Events are the live state; the seed read may only fill the gap before
    // the first event and must never overwrite one.
    let received = false;
    let unsubscribe: (() => void) | undefined;
    const accept = (payload: LiveRecordingStatus) => {
      if (ownerGeneration !== undefined && payload.generation !== ownerGeneration) return false;
      if (payload.generation < generation.current) return false;
      generation.current = payload.generation;
      if (current && payload.phase === "recording") setIssue(why => why !== null && NOT_STARTED.has(why) ? null : why);
      if (current) setState(previous =>
        previous.phase === payload.phase && previous.elapsedMs === payload.elapsedMs &&
        previous.sessionId === payload.sessionId && previous.recoverable === payload.recoverable &&
        previous.generation === payload.generation && sameLive(previous, payload) ? previous : payload);
      return current;
    };
    void data.subscribe((change) => {
      received = accept(change) || received;
    }).then((unlisten) => {
      if (!current) { unlisten(); return; }
      unsubscribe = unlisten;
      if (received) return;
      void data.status().then((status) => {
        if (current && !received) accept(status);
      }, () => {
        if (current && !received) setIssue("recordErrorStartFailed");
      });
    }, () => {
      if (current) setIssue("recordErrorStartFailed");
    });
    return () => {
      current = false;
      command.current += 1;
      unsubscribe?.();
    };
  }, [data, ownerGeneration]);

  const run = useCallback(async (action: () => Promise<unknown>) => {
    const requested = ++command.current;
    setPending({ request: requested, generation: ownerGeneration });
    setIssue(null);
    try {
      await action();
      return command.current === requested;
    } catch (error) {
      if (command.current === requested) setIssue(recordingIssue(error));
      return false;
    } finally {
      if (command.current === requested) setPending(null);
    }
  }, [ownerGeneration]);

  const isCurrent = ownerGeneration === undefined || state.generation === ownerGeneration;
  const visible = isCurrent
    ? state
    : { ...state, sessionId: null, recoverable: false, generation: ownerGeneration };

  return {
    state: visible, issue, busy, isCurrent,
    /** True when something records afterwards, so not when the start was taken back. */
    start: async (transcription?: RecordingTranscription): Promise<boolean> => {
      let phase: RecordingPhase = "idle";
      const done = await run(async () => {
        ({ phase } = await (transcription ? data.start(true, transcription) : data.start(true)));
      });
      return done && phase as RecordingPhase !== "idle";
    },
    pause: async () => { await run(data.pause); },
    resume: async () => { await run(data.resume); },
    stop: async () => { await run(data.stop); },
    stopPrivate: async () => { await run(() => data.stop({ transcription: "local" })); },
    recover: async () => { await run(data.recover); },
  };
}

export type RecordingController = ReturnType<typeof useRecording>;
