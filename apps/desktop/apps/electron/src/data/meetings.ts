import type { LiveRecordingStatus, RecordingData } from "../../../desktop/src/data/recording";
import type { LocalMeetingAudio, LocalMeetings, RecordingTranscription, ScribeSettings } from "../../../desktop/src/data/localMeetings";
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
    recent: () => client.json("GET", base + "/recent"),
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
export function localCapture(client: DaemonClient, generation: () => number, microphoneAccess?: () => Promise<boolean>): RecordingData {
  const call = <T>(action: string, transcription?: RecordingTranscription) => client.json<T>("POST", "/v3/meetings/capture/" + action, action === "status" ? {} : { ...choice(), ...transcription });
  const listeners = new Set<(state: LiveRecordingStatus) => void>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let idle = true;
  function schedule(immediate = false) {
    clearTimeout(timer);
    if (!listeners.size || globalThis.document?.hidden) return;
    timer = setTimeout(() => {
      void state("status").catch(() => schedule());
    }, immediate ? 0 : idle ? 4000 : 800);
  }
  const onVisibility = () => schedule(true);
  async function state(action: string, transcription?: RecordingTranscription) {
    const epoch = generation();
    const value = { ...(await call<Omit<LiveRecordingStatus, "generation">>(action, transcription)), generation: epoch };
    if (epoch === generation()) {
      idle = value.phase === "idle";
      for (const listen of listeners) listen(value);
    }
    schedule();
    return value;
  }
  const finish = async (action: string, transcription?: RecordingTranscription) => {
    const id = await call<string>(action, transcription);
    await state("status");
    return id;
  };
  return {
    status: () => state("status"),
    start: async (_includeSystemAudio, transcription) => {
      // macOS only shows the permission prompt to this app, not to the daemon that records.
      if (microphoneAccess && !(await microphoneAccess())) throw { kind: "microphoneDenied" };
      try { return await state("start", transcription); }
      catch (error) {
        if (error && typeof error === "object" && "message" in error && error.message === "microphone could not start") {
          throw { kind: "microphoneDenied" };
        }
        throw error;
      }
    },
    pause: () => state("pause"),
    resume: () => state("resume"),
    stop: (transcription) => finish("stop", transcription),
    recover: () => finish("recover"),
    subscribe: async (listener) => {
      listeners.add(listener);
      if (listeners.size === 1) {
        globalThis.document?.addEventListener("visibilitychange", onVisibility);
        schedule();
      }
      return () => {
        listeners.delete(listener);
        if (!listeners.size) {
          clearTimeout(timer);
          globalThis.document?.removeEventListener("visibilitychange", onVisibility);
        }
      };
    },
  };
}
