import type { LiveRecordingStatus, RecordingData } from "../../../desktop/src/data/recording";
import type { LocalMeetingAudio, LocalMeetings, NoteLength, RecordingTranscription, ScribeSettings } from "../../../desktop/src/data/localMeetings";
import { recordingRefusal, type RecordingRefusal } from "../recordingRefusal";
import type { DaemonClient } from "./daemon";

function choice() {
  const today = new Date();
  return {
    date: [
      today.getFullYear(),
      String(today.getMonth() + 1).padStart(2, "0"),
      String(today.getDate()).padStart(2, "0"),
    ].join("-"),
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  };
}
export function localMeetings(client: DaemonClient, baseUrl?: string, saveTranscript?: LocalMeetings["saveTranscript"]): LocalMeetings {
  const base = "/v3/meetings";
  return {
    autoYes: {
      read: () => client.json("GET", base + "/auto-yes"),
      choices: () => client.json("GET", base + "/auto-yes/choices"),
      update: input => client.json("POST", base + "/auto-yes", input),
      excluded: id => client.json("GET", `${base}/${encodeURIComponent(id)}/exclude`),
      exclude: (id, excluded) => client.json("POST", `${base}/${encodeURIComponent(id)}/exclude`, { excluded }),
    },
    model: () => client.json("GET", base + "/model"),
    setModel: (choice) => client.json("POST", base + "/model", choice),
    gateway: () => client.json("GET", base + "/gateway"),
    setGateway: (update) => client.json("POST", base + "/gateway", update),
    list: () => client.json("GET", base),
    library: (query) => client.json("GET", base + "/library" + (query ? "?" + new URLSearchParams({ q: query }) : "")),
    detail: (id) => client.json("GET", base + "/" + encodeURIComponent(id)),
    ...(baseUrl ? { getAudio: async (id: string, signal?: AbortSignal): Promise<LocalMeetingAudio | null> => {
      const path = `${base}/${encodeURIComponent(id)}/audio`;
      const audio = await client.json<Omit<LocalMeetingAudio, "url"> | null>("GET", path, undefined, signal);
      return audio ? { ...audio, url: `${baseUrl}${path}.wav` } : null;
    } } : {}),
    recordingText: (id) => client.json("GET", base + "/" + encodeURIComponent(id) + "/recording-text"),
    deviceTransfer: {
      list: () => client.json("GET", base + "/devices"),
      start: (label) => client.json("POST", base + "/devices", { op: "start", label }),
      revoke: (id) => client.json("POST", base + "/devices", { op: "revoke", id }),
      allowOnce: (approval) => client.json("POST", base + "/devices/once", approval),
    },
    draft: {
      read: (id) => client.json("GET", base + "/" + encodeURIComponent(id) + "/draft"),
      save: (id, text, includeInNotes) =>
        client.json("POST", base + "/" + encodeURIComponent(id) + "/draft", { text, includeInNotes }),
    },
    liveEvent: {
      read: (id) => client.json("GET", base + "/" + encodeURIComponent(id) + "/event"),
      name: async (email, name) => { await client.json("POST", base + "/people/name", { email, name }); },
      grantAccess: () => client.json("POST", "/v3/chat/calendar-access"),
    },
    saveTranscript,
    deleteRecording: (id) => client.json("POST", base + "/" + encodeURIComponent(id) + "/delete", {}),
    retry: (id, request) => client.json("POST", base + "/" + encodeURIComponent(id) + "/retry", request),
    conversation: {
      read: (id, signal) => client.json("GET", base + "/" + encodeURIComponent(id) + "/conversation", undefined, signal),
      ask: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/conversation", input),
    },
    resummarize: (id, request) => client.json("POST", base + "/" + encodeURIComponent(id) + "/resummarize", request),
    correctNote: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/notes/correct", input),
    applyNoteCorrection: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/notes/apply", input),
    undoNoteCorrection: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/notes/undo", input),
    editParticipant: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/participants/edit", input),
    removeParticipant: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/participants/remove", input),
    editPromiseDue: (id, input) => client.json("POST", base + "/" + encodeURIComponent(id) + "/promises/due", input),
    renameSpeaker: (id, revision, speakerId, name) => client.json("POST", base + "/" + encodeURIComponent(id) + "/speakers/rename", { revision, speakerId, name }),
    correctSpeakerLine: async (id, revision, segment, speakerId, name) => {
      await client.json("POST", base + "/" + encodeURIComponent(id) + "/speakers/turn", { revision, segment, speakerId, choice: name === null ? null : { name } });
    },
    resplitSpeakers: (id, revision) => client.json("POST", base + "/" + encodeURIComponent(id) + "/speakers/resplit", { revision }),
    redrawDiagram: async (id) => { await client.json("POST", base + "/" + encodeURIComponent(id) + "/diagram", {}); },
    ...(baseUrl ? { snapshotUrl: (id: string, atMs: number) => `${baseUrl}${base}/${encodeURIComponent(id)}/snapshots/${Math.trunc(atMs)}` } : {}),
    deleteSnapshots: async (id) => { await client.json("POST", base + "/" + encodeURIComponent(id) + "/snapshots/delete", {}); },
    import: (file, transcription) => client.upload(base + "/import?" + new URLSearchParams(Object.entries({ ...choice(), ...transcription })), file),
    automatic: async () => !(await client.json<{ disabled: boolean }>("GET", base + "/settings")).disabled,
    setAutomatic: async (enabled) =>
      !(await client.json<{ disabled: boolean }>("POST", base + "/settings", { disabled: !enabled }))
        .disabled,
    language: async () => {
      const saved = await client.json<{ transcriptionLanguage?: string; transcriptionLanguages?: string[] }>("GET", base + "/settings");
      return { choice: saved.transcriptionLanguage ?? null, languages: saved.transcriptionLanguages ?? [] };
    },
    setLanguage: async (choice) =>
      (await client.json<{ transcriptionLanguage?: string }>("POST", base + "/settings", { transcriptionLanguage: choice }))
        .transcriptionLanguage ?? null,
    scribe: async () =>
      (await client.json<{ scribe?: ScribeSettings }>("GET", base + "/settings")).scribe ?? { scope: null, automatic: false },
    audioStorage: () => client.json("GET", base + "/storage"),
    cleanAudio: () => client.json("POST", base + "/storage/clean"),
    audioRetention: async () => (await client.json<{ audioRetentionDays: number }>("GET", base + "/settings")).audioRetentionDays,
    setAudioRetention: async (days) =>
      (await client.json<{ audioRetentionDays: number }>("POST", base + "/settings", { audioRetentionDays: days }))
        .audioRetentionDays,
    noteStyle: async () => {
      const saved = await client.json<{ summaryLength?: NoteLength; noteStyle?: string }>("GET", base + "/settings");
      return { length: saved.summaryLength ?? "standard", style: saved.noteStyle ?? "" };
    },
    setNoteLength: choice => client.json("POST", base + "/summary-length", choice),
    setNoteStyle: async text =>
      (await client.json<{ noteStyle?: string }>("POST", base + "/settings", { noteStyle: text.trim() || null })).noteStyle ?? "",
    share: {
      state: (id) => client.json("GET", base + "/" + encodeURIComponent(id) + "/share"),
      approve: (id, approval) => client.json("POST", base + "/" + encodeURIComponent(id) + "/share", approval),
      settings: () => client.json("GET", base + "/sharing"),
      setSettings: (settings) => client.json("POST", base + "/sharing", settings),
      connect: (toolkit) => client.json("POST", base + "/sharing/connect", { toolkit }),
      slack: () => client.json("GET", base + "/sharing/slack"),
    },
  };
}
/** Tells the daemon what only the window knows: the language Arca is shown in, and the owner's
 *  name, which the iPhone writes on their lines and action items. */
export function meetingContext(client: DaemonClient, root = globalThis.document?.documentElement) {
  const sent: Record<string, string> = {};
  const send = (field: "appLanguage" | "ownerName", value: string | null | undefined) => {
    const text = value?.trim();
    if (!text || sent[field] === text) return;
    sent[field] = text;
    void client.json("POST", "/v3/meetings/settings", { [field]: text }).catch(() => { delete sent[field]; });
  };
  let watch: MutationObserver | undefined;
  if (root) {
    // The page starts in English until React has read the saved choice, so wait for its first word.
    watch = new MutationObserver(() => send("appLanguage", root.lang));
    watch.observe(root, { attributes: true, attributeFilter: ["lang"] });
  }
  return { ownerName: (name?: string | null) => send("ownerName", name), dispose: () => watch?.disconnect() };
}
/**
 * Recording on this Mac, done by the daemon. `changes` fires when a recording changed anywhere, for
 * example in the notch, so the window does not learn of it only at its next poll.
 */
export function localCapture(client: DaemonClient, generation: () => number, microphoneAccess?: () => Promise<boolean>,
  changes?: (listener: () => void) => () => void): RecordingData {
  type Status = Omit<LiveRecordingStatus, "generation">;
  const nothing: Status = { phase: "idle", elapsedMs: 0, sessionId: null, recoverable: false };
  const call = <T>(action: string, transcription?: RecordingTranscription, signal?: AbortSignal) =>
    client.json<T>("POST", "/v3/meetings/capture/" + action, action === "status" ? {} : { ...choice(), ...transcription }, signal);
  const listeners = new Set<(state: LiveRecordingStatus) => void>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** What the window shows now. */
  let shown = nothing;
  /** Something changed after the status was last asked for. */
  let stale = false;
  /** A start this window asked for and the daemon did not answer yet. */
  let starting: AbortController | null = null;
  let unhook: (() => void) | undefined;
  function schedule() {
    clearTimeout(timer);
    if (!listeners.size || globalThis.document?.hidden) return;
    timer = setTimeout(() => {
      void state("status").catch(schedule);
    }, stale ? 0 : shown.phase === "idle" ? 4000 : 800);
  }
  const refresh = () => { stale = true; schedule(); };
  function tell(status: Status, epoch = generation()): LiveRecordingStatus {
    const value = { ...status, generation: epoch };
    if (epoch === generation()) {
      shown = status;
      for (const listen of listeners) listen(value);
    }
    return value;
  }
  async function state(action: string, transcription?: RecordingTranscription, signal?: AbortSignal) {
    const epoch = generation();
    stale = false;
    const status = await call<Status>(action, transcription, signal);
    // "Idle" can be older than the start this window just asked for.
    const outdated = starting !== null && action === "status" && status.phase === "idle";
    const value = outdated ? { ...status, generation: epoch } : tell(status, epoch);
    schedule();
    return value;
  }
  /** Shows what the daemon has now. Without an answer a start is over, and anything else may still run. */
  const settle = () => state("status").catch(() => {
    const value = tell(shown.phase === "starting" ? nothing : shown);
    schedule();
    return value;
  });
  const explain = (otherwise: RecordingRefusal) => async (error: unknown): Promise<never> => {
    await settle();
    throw { kind: recordingRefusal(error, otherwise) };
  };
  const finish = async <T>(action: string, transcription?: RecordingTranscription) => {
    const id = await call<T>(action, transcription);
    await settle();
    return id;
  };
  return {
    status: () => state("status"),
    start: async (_includeSystemAudio, transcription) => {
      const attempt = new AbortController();
      starting = attempt;
      tell({ ...nothing, phase: "starting" });
      schedule();
      let refusal: RecordingRefusal = "microphoneDenied";
      try {
        // macOS only shows the permission prompt to this app, not to the daemon that records.
        if (!microphoneAccess || await microphoneAccess()) {
          attempt.signal.throwIfAborted();
          return await state("start", transcription, attempt.signal);
        }
      } catch (error) {
        refusal = recordingRefusal(error);
      } finally {
        if (starting === attempt) starting = null;
      }
      const now = await settle();
      // Whoever presses Record while something records gets to see it. Only options chosen for a new
      // recording, such as keeping it on this Mac, cannot be promised for the one that runs.
      if (attempt.signal.aborted || refusal === "cancelled" || (refusal === "alreadyRecording" && !transcription)) return now;
      throw { kind: refusal };
    },
    pause: () => state("pause").catch(explain("operationFailed")),
    resume: () => state("resume").catch(explain("startFailed")),
    stop: async (transcription) => {
      // Cancels this window's own start wherever it is. The daemon takes back a start nobody waits for.
      const attempt = starting;
      starting = null;
      attempt?.abort();
      if (shown.phase !== "idle") tell({ ...shown, phase: "stopping" });
      try { return await finish<string | null>("stop", transcription); }
      catch (error) {
        await settle();
        const kind = recordingRefusal(error, "operationFailed");
        if (attempt && kind === "noRecording") return null;
        throw { kind };
      }
    },
    recover: () => finish<string>("recover").catch(explain("operationFailed")),
    subscribe: async (listener) => {
      listeners.add(listener);
      if (listeners.size === 1) {
        globalThis.document?.addEventListener("visibilitychange", refresh);
        unhook = changes?.(refresh);
        schedule();
      }
      return () => {
        listeners.delete(listener);
        if (!listeners.size) {
          clearTimeout(timer);
          globalThis.document?.removeEventListener("visibilitychange", refresh);
          unhook?.();
        }
      };
    },
  };
}
