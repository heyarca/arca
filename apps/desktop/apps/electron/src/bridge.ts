import type { DeviceOperation, DeviceResponse } from "./deviceRequest";
// The only API surface the renderer sees across the context bridge; everything
// else stays behind the isolation boundary. No Node.js APIs cross it.
export type ArcaAppInfo = { version: string; platform: NodeJS.Platform; buildSha?: string; buildDate?: string };

// The renderer calls the Harness v3 API with plain fetch against this base URL;
// the paths after it are exactly the daemon's /v3 routes. The base URL points
// at the shell's loopback proxy, which injects the caller secret: the bearer
// never crosses this bridge, and null means the proxy is not up yet.
/** `chatOnly`: no harnessd config, so the bundled chat daemon serves everything (it has no run routes). */
export type HarnessEndpointInfo = { baseUrl: string; chatBaseUrl?: string; chatOnly?: boolean };

export type ArcaBridge = {
  agentSessions?: NonNullable<import("../../desktop/src/data/contract").DesktopData["agentSessions"]>;
  snapshots: import("../../desktop/src/data/snapshots").SnapshotData;
  chatAlerts: NonNullable<import("../../desktop/src/data/contract").DesktopData["chatAlerts"]>;
  speak(text: string, language: string): Promise<void>;
  stopVoice(): Promise<void>;
  onSpeaking(listener: () => void): () => void;
  deviceRequest(operation: DeviceOperation, token?: string): Promise<DeviceResponse>;
  loginInTerminal(driver: string): Promise<void>;
  /** Codex and Claude sign in inside Arca (the CLI login runs in the main process). */
  providerLogin: NonNullable<import("../../desktop/src/data/contract").DesktopData["providerLogin"]>;
  // Brings the Arca window forward, e.g. once a provider sign-in finished elsewhere.
  focusApp(): Promise<void>;
  appInfo(): Promise<ArcaAppInfo>;
  harnessEndpoint(): Promise<HarnessEndpointInfo | null>;
  // Opens a web URL through the OS; the main process refuses non-http(s)
  // schemes, so the renderer cannot launch local handlers.
  openExternal(url: string): Promise<void>;
  // The sign-in device credential, stored by the main process under userData
  // (safeStorage-encrypted, 0600; plaintext 0600 when safeStorage is
  // unavailable). The renderer never sees the storage location or keyring.
  loadSignInRecord(): Promise<string | null>;
  saveSignInRecord(record: string): Promise<void>;
  deleteSignInRecord(): Promise<void>;
  // Opens a dedicated browser window for an https address: the Electron
  // counterpart of the Tauri browser_open_url command, returning the same
  // wire shape and error kinds so the shared screen maps them unchanged.
  browserOpenUrl(url: string): Promise<BrowserOpenResult>;
  // Subscribes to browser window events; the returned function unsubscribes.
  onBrowserEvent(listener: (event: BrowserWindowEvent) => void): () => void;
  // The system folder picker; null when cancelled. Reveal shows an existing folder in Finder.
  pickFolder(): Promise<string | null>;
  // Whether the microphone is allowed; asks macOS the first time. Recording starts only after this is true.
  microphoneAccess(): Promise<boolean>;
  // A recording started, paused or ended, wherever that was asked for; the returned function unsubscribes.
  onRecordingChanged(listener: () => void): () => void;
  // Local notes for Memory: an Obsidian vault read in the main process (read-only, never uploaded).
  notes: import("../../desktop/src/data/notes").NotesData & {
    saveHighlight?(id: string, quote: string): Promise<void>;
    /** One host-side authorized forget of a saved quote: the private daemon revokes the claim, then the hashed mirror goes. */
    forgetWriting?(claimId: string, expectedRevision: number): Promise<{ forgotten: true; revision: number }>;
  };
  revealPath(threadId: string): Promise<void>;
  revealProject(projectId: string): Promise<void>;
  // The macOS share menu (Messages, Mail, AirDrop, Notes) for plain text, at the pointer.
  shareText(text: string): Promise<void>;
  // Prints one self-contained HTML document to an A4 PDF in an offscreen, script-free window.
  printPdf(html: string): Promise<{ base64: string; pages: number; bytes: number }>;
  saveRecordingTranscript: NonNullable<import("../../desktop/src/data/localMeetings").LocalMeetings["saveTranscript"]>;
  // The log folder, start at login and updates (Settings).
  system: import("../../desktop/src/data/admin").SystemData;
  // Fires when the browser hands back `arca-mac://linked` after Google sign-in.
  onLinked(listener: () => void): () => void;
  // The cloud profile routes of the main process: the stored device credential
  // stays there, and the reply crosses as raw `{status, body}` for the renderer
  // to parse into its typed CloudProfile.
  profileCloud(operation: "read" | "save", origin: string, profile?: unknown): Promise<import("./profileCloud").ProfileCloudResult>;
  // "Ask about a screen": the global shortcut capture into a chat draft.
  screenAsk?: import("../../desktop/src/data/screenAsk").ScreenAskData;
  legacyArchive: import("../../desktop/src/data/legacyArchive").LegacyArchiveData;
};

// The browser launcher result mirrors the Tauri typedError envelope for a
// Result<(), DesktopError> command: ok, or the error kinds the Rust command
// produces for a refused address or a failed window.
export type BrowserOpenError = { kind: "invalidLink" } | { kind: "browserWindow" };
export type BrowserOpenResult =
  | { status: "ok"; data: null }
  | { status: "error"; error: BrowserOpenError };

/// Browser window events the shell forwards to the main renderer: a launcher
/// window was opened, its address changed, it gained focus, or it closed.
export type BrowserWindowEvent =
  | { type: "opened"; id: number; url: string }
  | { type: "navigated"; id: number; url: string }
  | { type: "focused"; id: number }
  | { type: "closed"; id: number };
