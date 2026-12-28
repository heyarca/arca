// Context bridge of the Arca shell: the app info, the proxied Harness
// endpoint, the OS page opener, and the opaque sign-in record storage. No
// credential and no Node.js API crosses the isolation boundary.

import { contextBridge, ipcRenderer } from "electron";
import type { IpcRendererEvent } from "electron";
import type { ArcaBridge, BrowserWindowEvent } from "./bridge";

contextBridge.exposeInMainWorld(
  "arca",
  {
    agentSessions: {
      status: () => ipcRenderer.invoke("arca:agent-sessions", "status"),
      configure: sources => ipcRenderer.invoke("arca:agent-sessions", "configure", sources),
      search: query => ipcRenderer.invoke("arca:agent-sessions", "search", query),
    },
    snapshots: {
      status: () => ipcRenderer.invoke("arca:screen-snapshots", "status"),
      enable: () => ipcRenderer.invoke("arca:screen-snapshots", "enable"),
      setMode: value => ipcRenderer.invoke("arca:screen-snapshots", "mode", value),
      setExcludes: value => ipcRenderer.invoke("arca:screen-snapshots", "excludes", value),
      openPermissionSettings: () => ipcRenderer.invoke("arca:screen-snapshots", "permission-settings"),
      deleteAll: () => ipcRenderer.invoke("arca:screen-snapshots", "delete"),
      days: names => ipcRenderer.invoke("arca:screen-snapshots", "days", names),
      onChange: listener => {
        const forward = () => listener();
        ipcRenderer.on("arca:screen-snapshots:changed", forward);
        return () => ipcRenderer.removeListener("arca:screen-snapshots:changed", forward);
      },
    },
    chatAlerts: {
      enabled: () => ipcRenderer.invoke("arca:chat-alerts"),
      setEnabled: value => ipcRenderer.invoke("arca:chat-alerts", value),
      setAttention: count => ipcRenderer.invoke("arca:attention", count),
      onOpen: listener => {
        let active = true;
        const forward = () => { void ipcRenderer.invoke("arca:take-open-chat").then(thread => {
          if (active && typeof thread === "string") listener(thread);
        }); };
        ipcRenderer.on("arca:open-chat", forward);
        // Also drain a click that created a window before React mounted.
        queueMicrotask(() => { if (active) forward(); });
        return () => { active = false; ipcRenderer.removeListener("arca:open-chat", forward); };
      },
      onOpenMeeting: listener => {
        let active = true;
        const forward = () => { void ipcRenderer.invoke("arca:take-open-meeting").then(target => {
          if (!active || !target) return;
          if (target.kind === "recording" && typeof target.id === "string") listener(target.id);
          else if (target.kind === "recovery") listener(null);
        }); };
        ipcRenderer.on("arca:open-meeting", forward);
        queueMicrotask(() => { if (active) forward(); });
        return () => { active = false; ipcRenderer.removeListener("arca:open-meeting", forward); };
      },
      onQuestionsChanged: listener => {
        const forward = (_event: IpcRendererEvent, thread: string) => listener(thread);
        ipcRenderer.on("arca:question-changed", forward);
        return () => ipcRenderer.removeListener("arca:question-changed", forward);
      },
    },
    speak: (text, language) => ipcRenderer.invoke("arca:talk-speak", text, language),
    stopVoice: () => ipcRenderer.invoke("arca:talk-stop"),
    onSpeaking: (listener) => {
      const forward = () => listener();
      ipcRenderer.on("arca:talk-speaking", forward);
      return () => ipcRenderer.removeListener("arca:talk-speaking", forward);
    },
    deviceRequest: (operation, token) => ipcRenderer.invoke("arca:device-request", operation, token),
    loginInTerminal: (driver) => ipcRenderer.invoke("arca:provider-login", driver),
    providerLogin: {
      start: (driver, home) => ipcRenderer.invoke("arca:provider-login:start", driver, home),
      signOut: (driver, home) => ipcRenderer.invoke("arca:provider-login:sign-out", driver, home),
      state: () => ipcRenderer.invoke("arca:provider-login:state"),
      cancel: () => ipcRenderer.invoke("arca:provider-login:cancel"),
      submitCode: code => ipcRenderer.invoke("arca:provider-login:code", code),
    },
    focusApp: () => ipcRenderer.invoke("arca:focus-app"),
    appInfo: () => ipcRenderer.invoke("arca:app-info"),
    harnessEndpoint: () => ipcRenderer.invoke("arca:harness-endpoint"),
    openExternal: (url: string) => ipcRenderer.invoke("arca:open-external", url),
    loadSignInRecord: () => ipcRenderer.invoke("arca:sign-in-record:load"),
    saveSignInRecord: (record: string) => ipcRenderer.invoke("arca:sign-in-record:save", record),
    deleteSignInRecord: () => ipcRenderer.invoke("arca:sign-in-record:delete"),
    pickFolder: () => ipcRenderer.invoke("arca:pick-folder"),
    microphoneAccess: () => ipcRenderer.invoke("arca:microphone-access"),
    onRecordingChanged: (listener: () => void) => {
      const forward = (): void => listener();
      ipcRenderer.on("arca:recording-changed", forward);
      return () => ipcRenderer.removeListener("arca:recording-changed", forward);
    },
    notes: {
      snapshot: () => ipcRenderer.invoke("arca:notes", "snapshot"),
      openFolder: () => ipcRenderer.invoke("arca:notes", "open-folder"),
      saveHighlight: (id: string, quote: string) => ipcRenderer.invoke("arca:notes", "save-highlight", { id, quote }),
      forgetWriting: (claimId: string, expectedRevision: number) => ipcRenderer.invoke("arca:notes", "forget-writing", { claimId, expectedRevision }),
      connect: (vaultId?: string) => ipcRenderer.invoke("arca:notes", "connect", vaultId),
      disconnect: () => ipcRenderer.invoke("arca:notes", "disconnect"),
      search: (query: string) => ipcRenderer.invoke("arca:notes", "search", query),
      read: (id: string) => ipcRenderer.invoke("arca:notes", "read", id),
    },
    revealPath: (threadId: string) => ipcRenderer.invoke("arca:reveal-path", threadId),
    revealProject: (projectId: string) => ipcRenderer.invoke("arca:reveal-project", projectId),
    shareText: (text: string) => ipcRenderer.invoke("arca:share-text", text),
    printPdf: (html: string) => ipcRenderer.invoke("arca:print-pdf", html),
    saveRecordingTranscript: request => ipcRenderer.invoke("arca:save-recording-transcript", request),
    system: {
      openLogs: () => ipcRenderer.invoke("arca:system", "open-logs"),
      loginItem: () => ipcRenderer.invoke("arca:system", "login-item"),
      setLoginItem: open => ipcRenderer.invoke("arca:system", "set-login-item", open),
      updates: {
        status: () => ipcRenderer.invoke("arca:system", "updates"),
        check: () => ipcRenderer.invoke("arca:system", "check-updates"),
        setAuto: auto => ipcRenderer.invoke("arca:system", "set-auto-updates", auto),
      },
      notch: {
        enabled: () => ipcRenderer.invoke("arca:notch"),
        setEnabled: on => ipcRenderer.invoke("arca:notch", on),
        meetingPrompt: () => ipcRenderer.invoke("arca:notch-meeting-prompt"),
        setMeetingPrompt: on => ipcRenderer.invoke("arca:notch-meeting-prompt", on),
        setCharacter: hex => { void ipcRenderer.invoke("arca:notch-character", hex); },
        onOpenMeeting: listener => {
          const forward = (_event: IpcRendererEvent, id: unknown) => { if (typeof id === "string") listener(id); };
          ipcRenderer.on("arca:notch-open-meeting", forward);
          return () => ipcRenderer.removeListener("arca:notch-open-meeting", forward);
        },
        onAttach: listener => {
          const forward = (_event: IpcRendererEvent, files: unknown) => {
            if (!Array.isArray(files)) return;
            listener(files.filter(f => f && typeof f.name === "string" && f.bytes instanceof Uint8Array));
          };
          ipcRenderer.on("arca:notch-attach", forward);
          return () => ipcRenderer.removeListener("arca:notch-attach", forward);
        },
        setMain: id => { void ipcRenderer.invoke("arca:notch-main", id).catch(() => {}); },
        setTalkPhase: phase => { void ipcRenderer.invoke("arca:notch-talk-phase", phase).catch(() => {}); },
        onTalk: listener => {
          const forward = (_event: IpcRendererEvent, on: unknown) => { if (typeof on === "boolean") listener(on); };
          ipcRenderer.on("arca:notch-talk", forward);
          return () => ipcRenderer.removeListener("arca:notch-talk", forward);
        },
        onOpenActions: listener => {
          const forward = () => listener();
          ipcRenderer.on("arca:notch-open-actions", forward);
          return () => ipcRenderer.removeListener("arca:notch-open-actions", forward);
        },
      },
    },
    browserOpenUrl: (url: string) => ipcRenderer.invoke("arca:browser-open", url),
    onBrowserEvent: (listener: (event: BrowserWindowEvent) => void) => {
      const forward = (_event: IpcRendererEvent, payload: BrowserWindowEvent): void =>
        listener(payload);
      ipcRenderer.on("arca:browser-event", forward);
      return () => ipcRenderer.removeListener("arca:browser-event", forward);
    },
    onLinked: (listener: () => void) => {
      const forward = (): void => listener();
      ipcRenderer.on("arca:linked", forward);
      return () => ipcRenderer.removeListener("arca:linked", forward);
    },
    legacyArchive: {
      inspect: () => ipcRenderer.invoke("arca:legacy-archive", "inspect"),
      discard: (reviewId) => ipcRenderer.invoke("arca:legacy-archive", "discard", reviewId),
      migrate: (reviewId) => ipcRenderer.invoke("arca:legacy-archive", "migrate", reviewId),
      listBackups: () => ipcRenderer.invoke("arca:legacy-archive", "listBackups"),
      exportOriginal: (id) => ipcRenderer.invoke("arca:legacy-archive", "exportOriginal", id),
    },
    profileCloud: (operation, origin, profile) => ipcRenderer.invoke("arca:profile-cloud", operation, origin, profile),
    screenAsk: {
      status: () => ipcRenderer.invoke("arca:screen-ask", "status"),
      enable: () => ipcRenderer.invoke("arca:screen-ask", "enable"),
      disable: () => ipcRenderer.invoke("arca:screen-ask", "disable"),
      openPermissionSettings: () => ipcRenderer.invoke("arca:screen-ask", "permission-settings"),
      // Like onOpenMeeting: main holds the result, and a subscribe also drains
      // one that arrived before React mounted.
      onCaptured: listener => {
        let active = true;
        const forward = () => { void ipcRenderer.invoke("arca:screen-ask", "take-captured").then((capture: unknown) => {
          if (!active || capture === null || typeof capture !== "object" || !("name" in capture) || !("bytes" in capture)) return;
          if (typeof capture.name === "string" && capture.bytes instanceof Uint8Array) {
            listener({ name: capture.name, bytes: Uint8Array.from(capture.bytes) });
          }
        }); };
        ipcRenderer.on("arca:screen-ask:captured", forward);
        queueMicrotask(() => { if (active) forward(); });
        return () => { active = false; ipcRenderer.removeListener("arca:screen-ask:captured", forward); };
      },
      onUnavailable: listener => {
        let active = true;
        const forward = () => { void ipcRenderer.invoke("arca:screen-ask", "take-unavailable").then((held: unknown) => {
          if (active && held === true) listener();
        }); };
        ipcRenderer.on("arca:screen-ask:unavailable", forward);
        queueMicrotask(() => { if (active) forward(); });
        return () => { active = false; ipcRenderer.removeListener("arca:screen-ask:unavailable", forward); };
      },
    },
  } satisfies ArcaBridge,
);

// Keep the native update menu in the language selected in Arca.
globalThis.window?.addEventListener("DOMContentLoaded", () => {
  const root = document.documentElement;
  const sync = () => ipcRenderer.send("arca:update-language", root.lang);
  new MutationObserver(sync).observe(root, { attributes: true, attributeFilter: ["lang"] });
  sync();
});
