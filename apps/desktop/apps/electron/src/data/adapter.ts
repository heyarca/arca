// The single import seam between the two desktop hosts. The Electron renderer
// entry awaits `createElectronRuntime` before its first render and passes the
// resulting data/recording faces to the shared `App`; every Electron
// screen therefore runs on the HTTP-backed implementations. Inside Tauri the
// same module falls through to the shared Tauri IPC implementations, so the
// same bundled code runs in both shells.

import { browserData as nativeBrowserData } from "../../../desktop/src/data/browser";
import type { BrowserData } from "../../../desktop/src/data/browser";
import { desktopData } from "../../../desktop/src/data/contract";
import { recordingData } from "../../../desktop/src/data/recording";
import type { ChatSelection, DesktopData } from "../../../desktop/src/data/contract";
import type { RecordingData } from "../../../desktop/src/data/recording";
import type { ArcaBridge } from "../bridge";
import { localMeetings, localCapture, meetingContext } from "./meetings";
import { DaemonClient, createSseParser } from "./daemon";
import { electronBrowserData } from "./electronBrowser";
import { electronCloudMemory } from "./electronCloudMemory";
import { electronGmailMemory } from "./electronGmailMemory";
import { electronConnections } from "./electronConnections";
import { electronAgentSkillLinks, electronBriefings, electronCalendarEvents, electronDesktopData, electronRecordingData } from "./electronData";
import { DEFAULT_ARCA_ORIGIN, createElectronSignIn } from "./electronSignIn";
import type { ElectronSignIn } from "./electronSignIn";

/// What the Electron preload must expose on `window.arca` through
/// contextBridge. The daemon base URL is the shell's loopback proxy, resolved
/// asynchronously through the `harnessEndpoint` IPC at runtime construction -
/// a synchronous `config` cannot call IPC. The proxy injects the daemon's
/// caller secret into every request, so the renderer never holds the harness
/// bearer and this contract deliberately has no way to ask for it; the proxy
/// is the auth boundary. The sign-in record is the safeStorage-encrypted
/// device credential the main process stores under userData; it crosses only
/// as an opaque string.
export interface ArcaElectronBridge {
  appInfo?: ArcaBridge["appInfo"];
  agentSessions?: ArcaBridge["agentSessions"];
  snapshots?: ArcaBridge["snapshots"];
  chatAlerts?: ArcaBridge["chatAlerts"];
  speak?: ArcaBridge["speak"];
  stopVoice?: ArcaBridge["stopVoice"];
  onSpeaking?: ArcaBridge["onSpeaking"];
  loginInTerminal?: ArcaBridge["loginInTerminal"];
  providerLogin?: ArcaBridge["providerLogin"];
  focusApp?: ArcaBridge["focusApp"];
  deviceRequest?: ArcaBridge["deviceRequest"];
  /// The proxy base URL, or null while the shell has not finished starting.
  harnessEndpoint(): Promise<{ baseUrl: string; chatBaseUrl?: string } | null>;
  openExternal(url: string): Promise<void>;
  loadSignInRecord(): Promise<string | null>;
  saveSignInRecord(record: string): Promise<void>;
  deleteSignInRecord(): Promise<void>;
  onLinked?(listener: () => void): () => void;
  pickFolder?: ArcaBridge["pickFolder"];
  microphoneAccess?: ArcaBridge["microphoneAccess"];
  onRecordingChanged?: ArcaBridge["onRecordingChanged"];
  notes?: ArcaBridge["notes"];
  revealPath?: ArcaBridge["revealPath"];
  revealProject?: ArcaBridge["revealProject"];
  shareText?: ArcaBridge["shareText"];
  printPdf?: ArcaBridge["printPdf"];
  saveRecordingTranscript?: ArcaBridge["saveRecordingTranscript"];
  system?: ArcaBridge["system"];
  profileCloud?: ArcaBridge["profileCloud"];
  screenAsk?: ArcaBridge["screenAsk"];
  legacyArchive?: ArcaBridge["legacyArchive"];
}

// The window.arca global stays typed by src/renderer/global.d.ts (ArcaBridge,
// the full preload contract); ArcaElectronBridge is the subset this module
// consumes, and ArcaBridge is structurally assignable to it.

export function isElectronRuntime(): boolean {
  return typeof navigator !== "undefined" && /Electron\/\d/.test(navigator.userAgent);
}

function bridgeOf(explicit?: ArcaElectronBridge): ArcaElectronBridge {
  const bridge = explicit ?? (typeof window !== "undefined" ? window.arca : undefined);
  if (bridge === undefined) {
    throw new Error("the Electron preload did not install the window.arca bridge");
  }
  return bridge;
}

export interface ElectronRuntime {
  data: DesktopData;
  recording: RecordingData;
  signIn: ElectronSignIn;
  dispose(): void;
}

/// Builds the HTTP-backed stack from a preload bridge: the config resolution
/// asks the shell for the proxy base URL, then the sign-in device flow runs
/// against the cloud origin and a DaemonClient without any credential - the
/// proxy authenticates every request before the daemon sees it. `config` is
/// the resolution step's knobs: `daemonBaseUrl` always comes from the bridge
/// (the proxy URL), `cloudOrigin` optionally overrides the default Arca
/// deployment for embedders that run against another environment. The React
/// app calls this once at startup, before the first render.
export async function createElectronRuntime(
  bridge?: ArcaElectronBridge,
  config?: { cloudOrigin?: string },
): Promise<ElectronRuntime> {
  const resolved = bridgeOf(bridge);
  const appInfo = await resolved.appInfo?.().catch(() => undefined);
  const snapshots = resolved.snapshots;
  const snapshotStatus = snapshots?.status().catch(() => null);
  const endpoint = await resolved.harnessEndpoint();
  if (endpoint === null) {
    throw new Error("the Electron shell did not report a harness proxy endpoint");
  }
  // The renderer talks to the loopback proxy only, never to the daemon port.
  const daemonBaseUrl = endpoint.baseUrl;
  const cloudOrigin = config?.cloudOrigin ?? DEFAULT_ARCA_ORIGIN;
  const signIn = createElectronSignIn({
    origin: cloudOrigin,
    fetch: resolved.deviceRequest && cloudOrigin === DEFAULT_ARCA_ORIGIN ? async (input, init) => {
      const path = String(input);
      const mint = path === cloudOrigin + "/api/arca/device" && init?.method === "POST";
      if (!mint && path !== cloudOrigin + "/api/arca/me") throw new Error("unknown sign-in endpoint");
      const token = new Headers(init?.headers).get("x-arca-device") ?? undefined;
      const result = await resolved.deviceRequest!(mint ? "mint" : "status", token);
      return new Response(result.body, { status: result.status });
    } : undefined,
    shell: { openExternal: (url) => resolved.openExternal(url) },
    secrets: {
      get: () => resolved.loadSignInRecord(),
      set: (record) => resolved.saveSignInRecord(record),
      delete: () => resolved.deleteSignInRecord(),
    },
  });
  // `arca-mac://linked` from the browser: check now instead of waiting for the next poll.
  resolved.onLinked?.(() => void signIn.checkAgain().catch(() => undefined));
  const createClient = (baseUrl: string) => new DaemonClient({
    baseUrl,
    // No bearer here: the proxy is the auth boundary and injects the caller
    // secret in the main process. The renderer-side server-proof check is
    // impossible without the secret (the proof is HMAC-keyed with it) and
    // unnecessary - the proxy holds the secret in the same process that owns
    // the sidecar.
    expectedIdentity: async () => {
      const snapshot = signIn.snapshot();
      return snapshot.state.status === "linked"
        ? { issuer: cloudOrigin, userId: snapshot.state.identity.userId }
        : null;
    },
  });
  const client = createClient(daemonBaseUrl);
  const local = endpoint.chatBaseUrl ? createClient(endpoint.chatBaseUrl) : null;
  const desktop = electronDesktopData({
    client: local ?? client,
    baseUrl: endpoint.chatBaseUrl ?? daemonBaseUrl,
    signIn,
    cloudOrigin,
    profileCloud: resolved.profileCloud,
    shell: { system: resolved.system, loginInTerminal: resolved.loginInTerminal, providerLogin: resolved.providerLogin, focusApp: resolved.focusApp, openExternal: (url) => resolved.openExternal(url), pickFolder: resolved.pickFolder, revealPath: resolved.revealPath, revealProject: resolved.revealProject, shareText: resolved.shareText, printPdf: resolved.printPdf },
    clipboard: { writeText: (text) => navigator.clipboard.writeText(text) },
  });
  const context = local ? meetingContext(local) : null;
  const readProfile = desktop.cloudProfile;
  const built: ElectronRuntime = {
    signIn,
    data: {
      ...desktop,
      ...(context && readProfile ? { cloudProfile: async () => {
        const profile = await readProfile();
        const { state } = signIn.snapshot();
        context.ownerName(profile?.displayName.trim() || (state.status === "linked" ? state.identity.name : null));
        return profile;
      } } : {}),
      // The Settings and saved-chat routes belong to the bundled private daemon.
      ...(local ? {
        personIdentity: (id) => local.json("GET", "/v3/memory/people/" + encodeURIComponent(id) + "/identity"),
        reviewPerson: (id, review) => local.json("POST", "/v3/memory/people/" + encodeURIComponent(id) + "/identity", {
          ...review, request: crypto.randomUUID(),
        }),
      } : { admin: undefined, readSavedChatThread: undefined }),
      ...(appInfo ? { appInfo } : {}),
      ...(snapshots && await snapshotStatus ? { snapshots } : {}),
      async dispatchGesture(request) {
        const receipt = await desktop.dispatchGesture!(request);
        // A fresh acceptance writes the mirror once. A deduplicated replay (and a
        // rejected gesture) writes nothing: a mirror of a forgotten quote must never
        // come back through a replayed command id.
        if (request.kind === "highlight" && request.action !== "execute" && receipt.status === "accepted" && receipt.memoryRef) {
          await resolved.notes?.saveHighlight?.(receipt.memoryRef, request.target.quote);
        }
        return receipt;
      },
      // Forgetting exists only on the bundled private chat daemon, and the whole
      // operation runs host-side (daemon revoke, then hashed mirror cleanup).
      ...(local && resolved.notes?.forgetWriting ? { forgetWriting: (claimId: string, expectedRevision: number) =>
        resolved.notes!.forgetWriting!(claimId, expectedRevision) } : {}),
      ...(resolved.notes ? { notes: resolved.notes } : {}),
      ...(resolved.screenAsk ? { screenAsk: resolved.screenAsk } : {}),
      ...(local && resolved.agentSessions ? { agentSessions: resolved.agentSessions } : {}),
      ...(local && resolved.legacyArchive ? { legacyArchive: resolved.legacyArchive } : {}),
      ...(local && resolved.chatAlerts ? { chatAlerts: resolved.chatAlerts } : {}),
      ...(local && resolved.speak && resolved.stopVoice && resolved.onSpeaking ? { talk: {
        openChat: (selection?: ChatSelection) => local.json<{ id: string }>("POST", "/v3/chat/talk/sessions", selection ?? {}),
        closeChat: (id: string) => local.json<void>("POST", `/v3/chat/talk/sessions/${encodeURIComponent(id)}/close`),
        voiceTurn: async (id: string, text: string, delta: (text: string) => void, summaryLanguage?: string) => {
          const response = await local.postStream(`/v3/chat/talk/sessions/${encodeURIComponent(id)}/messages`, { text, summaryLanguage });
          const reader = response.body?.getReader();
          if (!reader) throw new Error("Missing Talk stream");
          let outcome: "done" | "work" | undefined;
          const parser = createSseParser(event => {
            if (event.name === "failure") throw new Error("Voice turn failed");
            if (event.name === "text") delta(JSON.parse(event.data));
            if (event.name === "done" || event.name === "work") outcome = event.name;
          });
          try {
            for (;;) {
              const part = await reader.read();
              if (part.done) break;
              parser.push(part.value);
            }
            parser.flush();
            if (!outcome) throw new Error("Incomplete Talk stream");
            return outcome;
          } finally { await reader.cancel().catch(() => undefined); }
        },
        prepare: (signal) => local.json<void>("POST", "/v3/talk/prepare", undefined, signal),
        recognize: (audio: File, signal: AbortSignal) => local.upload<{ text: string; language: string }>("/v3/talk/transcribe", audio, signal),
        speak: resolved.speak, stopVoice: resolved.stopVoice, onSpeaking: resolved.onSpeaking,
      } } : {}),
      ...(local ? { localMeetings: localMeetings(local, endpoint.chatBaseUrl, resolved.saveRecordingTranscript),
        importT3Providers: () => local.json<{ imported: string[]; attention?: { name: string; reason: string }[] }>("POST", "/v3/chat/providers/t3/import", {}),
      } : {}),
      // Briefings and project skill links are private-chat routes. Do not
      // advertise the capabilities on a configured-only daemon or probe it.
      ...(local ? { briefings: electronBriefings(local), agentSkillLinks: electronAgentSkillLinks(local) } : {}),
      // Reviewed calendar events are private-chat routes with the calendar
      // helper beside the daemon; never advertised on a configured-only daemon.
      ...(local ? { calendarEvents: electronCalendarEvents(local) } : {}),
      ...(local ? { gmailMemory: electronGmailMemory(local), cloudMemory: electronCloudMemory(local, resolved.saveRecordingTranscript) } : {}),
      ...(local ? { connections: electronConnections(local) } : {}),

    },
    recording: local ? localCapture(local, () => signIn.ownerGeneration(), resolved.microphoneAccess, resolved.onRecordingChanged) : electronRecordingData,
    dispose: () => { context?.dispose(); signIn.dispose(); },
  };
  runtime = built;
  return built;
}

let runtime: ElectronRuntime | null = null;

/// The process-wide stack after `createElectronRuntime` has completed. The
/// config resolution is asynchronous (the proxy URL arrives over IPC), so
/// there is no build-on-first-use anymore: the React app awaits
/// `createElectronRuntime` at startup before the first render, and every later
/// reader - including the `select*` accessors below - gets the built stack.
export function electronRuntime(): ElectronRuntime {
  if (runtime === null) {
    throw new Error("createElectronRuntime() has not completed; call it before the first render");
  }
  return runtime;
}

export async function createElectronData(
  bridge?: ArcaElectronBridge,
  config?: { cloudOrigin?: string },
): Promise<DesktopData> {
  return (await createElectronRuntime(bridge, config)).data;
}

export function selectDesktopData(): DesktopData {
  return isElectronRuntime() ? electronRuntime().data : desktopData;
}

export function selectRecordingData(): RecordingData {
  return isElectronRuntime() ? electronRuntime().recording : recordingData;
}

// The browser face is stateless over the bridge, so it needs no slot in the
// startup runtime; the selector mirrors the faces above.
export function selectBrowserData(): BrowserData {
  return isElectronRuntime() ? electronBrowserData() : nativeBrowserData;
}
