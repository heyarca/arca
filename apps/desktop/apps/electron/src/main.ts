// Electron main process of the Arca shell: it runs the arca-harnessd sidecar,
// exposes the daemon through a loopback proxy, and hosts the shared React UI.

import { chatAlertCoordinator, type ChatSignal, type MeetingOutcome } from "./chatAlerts";
import { meetingAlertCopy, meetingAlertTarget, ownerMatches, type MeetingAlertTarget } from "./meetingAlerts";
import { app, Notification, BrowserWindow, desktopCapturer, dialog, globalShortcut, ipcMain, nativeTheme, safeStorage, ShareMenu, screen, shell, systemPreferences } from "electron";
import { registerScreenSnapshots } from "./screenSnapshots";
import { createAgentSessions } from "./agentSessions";
import { registerUpdates, type UpdateControl } from "./updates";
import { createLogs } from "./logs";
import { registerTalkVoice } from "./talkVoice";
import { registerPrintPdf } from "./printPdf";
import { registerRecordingExport } from "./saveRecordingTranscript";
import { attachPhoneLink } from "../../../relay/desktop-session";
import { deviceRequest } from "./deviceRequest";
import { profileCloudRequest, profileToken } from "./profileCloud";
import { createScreenAsk } from "./screenAsk";
import { createLegacyArchiveLibrary } from "./legacyArchive";
import { createLegacyArchiveIpc } from "./legacyArchiveIpc";
import { importSwiftRecording } from "./swiftArchiveMigrate";
import { startBundledChat, chatOwner } from "./bundledChat";
import { WINDOW_VISIBILITY_PATH } from "./chatWindowVisibilityRoute";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { existsSync, mkdirSync, realpathSync, statSync, readFileSync, writeFileSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { pathToFileURL } from "node:url";
import { bindRecordingOrigin } from "./recordingOrigin";
import type { ChildProcess } from "node:child_process";
import type { ArcaAppInfo, HarnessEndpointInfo } from "./bridge";
import { createBrowserManager, guardShellWindow, type BrowserManager } from "./browserWindows";
import { guardPreviewWindow } from "./devPreview";
import { windowShower } from "./launchFocus";
import { watchChatWindowVisibility } from "./chatWindowVisibility";
import { assertWebUrl } from "./externalLinks";
import { readDaemonEndpoint, resolveConfigPath, DEFAULT_HARNESS_TARGET, type HarnessTarget } from "./harnessEndpoint";
import { resolveSidecarBinary, shutdownSidecar, spawnSidecar, waitForEndpoint } from "./sidecar";
import { startHarnessProxy, type HarnessProxy } from "./proxy";
import { forgetWriting } from "./forgetWriting";
import { createSignInStore, type SignInStore } from "./signInStore";
import { createNotesService } from "./notes";
import { accountHome, createSystemLogin, supportsInAppLogin } from "./providerLogin";
import { isNotchTalkPhase, notchEnabled, notchRecord, readDroppedFiles, readNotchColor, resolveNotch, saveNotchEnabled, startNotch, THREAD_ID, type NotchControl, type NotchMessage } from "./notch";

const READY_TIMEOUT_MS = 10_000;
// The bundled daemon allows five seconds each for the briefing and engine to exit.
const BUNDLED_CHAT_SHUTDOWN_GRACE_MS = 11_000;

// Support logs: ~/Library/Logs/Arca/{main,daemon,engine}.log. The engine's own file is written by the
// daemon, which learns the folder from ARCA_LOG_DIR.
const logs = createLogs(app.getPath("logs"));
process.env.ARCA_LOG_DIR = logs.dir;

function log(line: string): void {
  console.log(`[arca] ${line}`);
  logs.write("main.log", line);
}

function markStartup(phase: string): void {
  if (process.argv.includes("--arca-startup-bench")) {
    console.log(`[arca-startup] ${phase} ${Date.now()}`);
  }
}

markStartup("main");
// Run Chromium's network service inside this process instead of a separate helper: the helper held
// ~50 MiB of resident memory at idle for a UI that only talks to loopback and a few https pages.
app.commandLine.appendSwitch("enable-features", "NetworkServiceInProcess2");
if (process.argv.includes("--arca-startup-bench")) process.on("SIGTERM", () => app.quit());

let sidecar: ChildProcess | null = null;
let chatSidecar: ChildProcess | null = null;
let chatProxy: HarnessProxy | null = null;
let proxy: HarnessProxy | null = null;
let endpoint: Promise<HarnessEndpointInfo | null> = Promise.resolve(null);
let mainWindow: BrowserWindow | null = null;
let quitting = false;
let stopVoice = () => {};
let updateControl: UpdateControl | null = null;
let screenAsk: ReturnType<typeof createScreenAsk> | null = null;
// Arca in the notch: the helper runs while the bundled chat daemon does and the setting is on.
let notch: NotchControl | null = null;
/** The window's saved character color, kept so a helper started later draws it from the first frame. */
let notchColor: string | null = null;
// The window's main chat, kept here so a helper that (re)starts learns it at once.
let notchMain: string | null = null;
let chatBackend: Awaited<ReturnType<typeof startBundledChat>> | null = null;
let stopChatWindowVisibility = () => {};
let syncChatWindowVisibility = () => {};

// A login item starts in the background: the daemon and the phone link run, the window waits for the Dock icon.
const startHidden = process.argv.includes("--hidden") || (process.platform === "darwin" && app.getLoginItemSettings().wasOpenedAtLogin);

declare const __ARCA_BUILD_SHA__: string;
declare const __ARCA_BUILD_DATE__: string;

const appInfo: ArcaAppInfo = {
  version: app.getVersion(),
  platform: process.platform,
  ...(typeof __ARCA_BUILD_SHA__ === "string" && typeof __ARCA_BUILD_DATE__ === "string"
    ? { buildSha: __ARCA_BUILD_SHA__, buildDate: __ARCA_BUILD_DATE__ }
    : {}),
};

// One app instance per daemon port: a second shell would spawn a second
// daemon that cannot bind the same endpoint.
if (!app.requestSingleInstanceLock()) {
  app.quit();
}

// The Google sign-in page (/arca/linked) opens `arca-mac://linked` to bring
// the app forward; the renderer re-checks the link instead of waiting a poll.
const LINK_SCHEME = "arca-mac";
app.setAsDefaultProtocolClient(LINK_SCHEME);

/** When the main window last lost focus; a finished sign-in may take focus back for this long. */
let leftAt = 0;
const FOCUS_STEAL_WINDOW_MS = 3 * 60 * 1000;
const showWindow = windowShower(app, process.platform, startHidden);

function focusMainWindow(): void {
  const window = mainWindow ?? BrowserWindow.getAllWindows()[0];
  if (!window || window.isDestroyed()) return;
  if (window.isMinimized()) window.restore();
  window.show();
  void window.focus();
}

let openFromAlert: string | null = null;
// A finished-meeting alert, held until the window's renderer takes it.
let openFromMeetingAlert: { target: MeetingAlertTarget; owner: ChatOwnerShape } | null = null;
let alertLanguage: string | undefined;
// The saved sign-in record the shell reads for owner checks (set when ready).
let ownerStore: SignInStore | null = null;
// The owner the bundled chat daemon was started for; its meeting events belong to it.
let chatOwnerAtStart: ChatOwnerShape = null;
type ChatOwnerShape = { userId: string; organizationId: string } | null;
const alertFile = () => join(app.getPath("userData"), "chat-notifications");
function alertsEnabled() {
  try { return readFileSync(alertFile(), "utf8") !== "off"; }
  catch (error) { return (error as NodeJS.ErrnoException).code === "ENOENT"; }
}
const alerts = chatAlertCoordinator({
  enabled: alertsEnabled,
  focused: () => Boolean(mainWindow && !mainWindow.isDestroyed() && mainWindow.isFocused()),
  // The dock badge counts the threads that need the person, as the sidebar reports them (arca:attention).
  badge: () => undefined,
  refresh: thread => {
    if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.send("arca:question-changed", thread);
  },
  show: (kind, open, meeting) => {
    if (!Notification.isSupported()) return;
    const ko = (alertLanguage ?? app.getLocale()).startsWith("ko");
    // Every notification stays a fixed generic copy: never a content preview.
    const body = kind === "question"
      ? (ko ? "채팅에 답할 질문이 있습니다." : "A question is waiting in your chat.")
      : kind === "approval"
        ? (ko ? "승인이 필요한 작업이 있습니다." : "A chat needs your approval.")
        : kind === "failed"
          ? (ko ? "작업이 실패했습니다." : "Your chat run failed.")
          : kind === "arca"
            ? (ko ? "Arca가 메시지를 보냈어요." : "Arca sent you a message.")
            : kind === "overdue"
              ? (ko ? "기한이 지났는데 아직 안 끝난 요청이 있어요." : "Something you asked Arca is past due.")
              : kind === "meeting"
                ? meetingAlertCopy(meeting, ko)
            : (ko ? "작업이 끝났습니다." : "Your chat run has finished.");
    const notification = new Notification({ title: "Arca", body, silent: false, sound: "Glass" });
    notification.once("click", open);
    notification.show();
  },
  open: thread => openChatThread(thread),
  openMeeting: (id, outcome) => void openMeetingFromAlert(id, outcome),
});

async function openMeetingFromAlert(id: string, outcome: MeetingOutcome | undefined): Promise<void> {
  const service = chatProxy, store = ownerStore, owner = chatOwnerAtStart;
  if (!service || !store) return;
  const target = await meetingAlertTarget(id, outcome, service.url, owner, () => store.load());
  if (!target || chatProxy !== service || chatOwnerAtStart !== owner) return;
  openFromMeetingAlert = { target, owner };
  if (!mainWindow || mainWindow.isDestroyed()) createWindow();
  focusMainWindow();
  mainWindow?.webContents.send("arca:open-meeting");
}

function openChatThread(thread: string): void {
  openFromAlert = thread;
  if (!mainWindow || mainWindow.isDestroyed()) createWindow();
  focusMainWindow();
  mainWindow?.webContents.send("arca:open-chat");
}

const notchFile = () => join(app.getPath("userData"), "notch");
// "Ask when a meeting starts" (the notch's "Should Arca listen?"): on unless turned off, like the notch.
const meetingPromptFile = () => join(app.getPath("userData"), "notch-meeting-prompt");
function notchLanguage(): "ko" | "en" { return (alertLanguage ?? app.getLocale()).startsWith("ko") ? "ko" : "en"; }

/** Starts or stops the notch helper to match the setting and the daemon. */
function syncNotch(): void {
  const want = process.platform === "darwin" && !quitting && chatBackend !== null && notchEnabled(notchFile());
  if (!want) {
    const running = notch;
    notch = null;
    void running?.stop();
    return;
  }
  if (notch || !chatBackend) return;
  const found = resolveNotch({ isPackaged: app.isPackaged, resourcesPath: app.isPackaged ? process.resourcesPath : null, env: process.env, appPath: app.getAppPath() });
  if (!found) { log("no notch helper; Arca stays out of the notch"); return; }
  const control = startNotch({ ...found, target: chatBackend.target, bearer: chatBackend.bearer, language: notchLanguage(), color: notchColor,
    askMeetings: notchEnabled(meetingPromptFile()), offerSend: alertsEnabled(), onMessage: onNotchMessage, log: line => logs.write("main.log", line) });
  control.child.once("exit", (code, signal) => {
    if (notch === control) { notch = null; log(`notch helper exited (code=${String(code)} signal=${String(signal)})`); }
  });
  notch = control;
  if (notchMain) control.setMain(notchMain);
}

/** Sends to the window once it has loaded; creates it (shown) when there is none. */
function toWindow(channel: string, payload?: unknown): void {
  if (!mainWindow || mainWindow.isDestroyed()) createWindow();
  const window = mainWindow!;
  const deliver = () => window.webContents.send(channel, payload);
  if (window.webContents.isLoading()) window.webContents.once("did-finish-load", deliver); else deliver();
}

/** The notch's start that has no answer yet. Its Stop takes it back, also while macOS still asks for the microphone. */
let notchStart: AbortController | null = null;

/** Record from the notch: the shell asks for the microphone (only it can show the prompt), then the daemon records. */
async function notchRecording(action: "start" | "stop"): Promise<void> {
  const backend = chatBackend;
  if (!backend) return;
  notchStart?.abort();
  notchStart = null;
  if (action === "stop") {
    await notchRecord(backend.target, backend.bearer, "stop");
  } else {
    const attempt = new AbortController();
    notchStart = attempt;
    const status = systemPreferences.getMediaAccessStatus("microphone");
    const granted = status === "granted" || (status === "not-determined" && await systemPreferences.askForMediaAccess("microphone"));
    const refusal = granted ? await notchRecord(backend.target, backend.bearer, "start", attempt.signal) : "microphoneDenied";
    if (notchStart === attempt) notchStart = null;
    if (!attempt.signal.aborted) notch?.recordAnswered(refusal);
  }
  notch?.refresh();
}

/** The daemon says that a recording started, paused or ended. The window and the notch read it again now. */
function recordingChanged(): void {
  if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.send("arca:recording-changed");
  notch?.refresh();
}

function onNotchMessage(message: NotchMessage): void {
  if (message.type === "record") { void notchRecording(message.action); return; }
  // Talk runs the window's voice session; the window may stay hidden behind the overlay.
  if (message.type === "start-talk" || message.type === "stop-talk") {
    if (message.type === "stop-talk" && (!mainWindow || mainWindow.isDestroyed())) return;
    toWindow("arca:notch-talk", message.type === "start-talk");
    return;
  }
  if (message.type === "open-actions") {
    app.focus({ steal: true });
    toWindow("arca:notch-open-actions");
    focusMainWindow();
    return;
  }
  if (message.type === "toggle-window") {
    if (mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible() && mainWindow.isFocused()) { mainWindow.hide(); return; }
    if (!mainWindow || mainWindow.isDestroyed()) createWindow();
    app.focus({ steal: true });
    focusMainWindow();
  } else if (message.type === "open-thread") {
    app.focus({ steal: true });
    openChatThread(message.id);
  } else if (message.type === "open-meeting" || message.type === "attach") {
    if (!mainWindow || mainWindow.isDestroyed()) createWindow();
    app.focus({ steal: true });
    focusMainWindow();
    const payload = message.type === "attach" ? readDroppedFiles(message.paths) : message.id;
    if (message.type === "attach" && !payload.length) return;
    const window = mainWindow!;
    const deliver = () => window.webContents.send(message.type === "attach" ? "arca:notch-attach" : "arca:notch-open-meeting", payload);
    if (window.webContents.isLoading()) window.webContents.once("did-finish-load", deliver); else deliver();
  }
}

function handleLinkUrl(url: string): void {
  if (!url.startsWith(`${LINK_SCHEME}://`)) return;
  focusMainWindow();
  if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.send("arca:linked");
}

app.on("open-url", (event, url) => {
  event.preventDefault();
  handleLinkUrl(url);
});

function registerIpc(signInStore: SignInStore, browserManager: BrowserManager): void {
  const trusted = (event: Electron.IpcMainInvokeEvent) => {
    if (!mainWindow || event.sender !== mainWindow.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
  };
  registerScreenSnapshots(() => mainWindow, trusted);
  let sessions: ReturnType<typeof createAgentSessions> | undefined;
  ipcMain.handle("arca:agent-sessions", async (event, operation: unknown, value: unknown) => {
    trusted(event);
    const backend = chatBackend, proxy = chatProxy;
    if (!backend || !proxy) throw new Error("Agent Sessions needs private chat");
    const checkOwner = async () => {
      const record = await signInStore.load();
      trusted(event);
      if (quitting || backend !== chatBackend || proxy !== chatProxy || !ownerMatches(record, chatOwnerAtStart)) {
        throw new Error("The active desktop profile changed");
      }
    };
    await checkOwner();
    sessions ??= createAgentSessions(backend.state, app.getPath("home"), app.getVersion(), async query => {
      const response = await fetch(proxy.url + "/v3/chat/search?q=" + encodeURIComponent(query), {
        redirect: "error", signal: AbortSignal.timeout(5000),
      });
      if (!response.ok) throw new Error("Arca chat search unavailable");
      return response.json();
    });
    if (operation === "status") return sessions.status();
    if (operation === "configure" && Array.isArray(value)) return sessions.configure(value);
    if (operation !== "search" || typeof value !== "string") throw new Error("Invalid session request");
    const results = await sessions.search(value);
    await checkOwner();
    return results;
  });
  const legacyArchive = createLegacyArchiveIpc({
    library: createLegacyArchiveLibrary(app.getPath("userData")),
    runtimeOwner: () => chatProxy && !quitting ? chatOwnerAtStart : null,
    currentOwner: async () => chatOwner(await signInStore.load()),
    migrate: importSwiftRecording(() => chatProxy && !quitting ? chatBackend : null),
  });
  ipcMain.handle("arca:legacy-archive", (event, operation: unknown, ...args: unknown[]) => {
    trusted(event);
    const owner = mainWindow!;
    return legacyArchive.run(() => trusted(event), {
      async directory(purpose) {
        const picked = await dialog.showOpenDialog(owner, {
          title: purpose === "inspect" ? "Choose a Swift Mac Archive" : "Choose a Folder for the Original Archive",
          properties: purpose === "inspect" ? ["openDirectory"] : ["openDirectory", "createDirectory"],
        });
        return picked.canceled ? null : picked.filePaths[0] ?? null;
      },
    }, operation, ...args);
  });
  // "Ask about a screen": a global shortcut that is off until Settings turns it
  // on, captures the display under the pointer, and hands the PNG to the
  // renderer as a chat draft attachment. The capture precedes every focus
  // change; nothing lands on disk and nothing reaches a model before Send.
  screenAsk = createScreenAsk({
    shortcut: globalShortcut,
    screen,
    capturer: desktopCapturer,
    permission: () => process.platform === "darwin" && systemPreferences.getMediaAccessStatus("screen") === "granted",
    openPermissionSettings: () => shell.openExternal("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"),
    present: () => {
      if (!mainWindow || mainWindow.isDestroyed()) createWindow();
      app.focus({ steal: true });
      focusMainWindow();
    },
    send: channel => toWindow(channel),
    pref: {
      // Off until the person turns it on; anything unreadable stays off.
      read: () => { try { return readFileSync(join(app.getPath("userData"), "screen-ask"), "utf8") === "on"; } catch { return false; } },
      write: value => writeFileSync(join(app.getPath("userData"), "screen-ask"), value ? "on" : "off", { mode: 0o600 }),
    },
  });
  ipcMain.handle("arca:screen-ask", (event, operation: unknown) => {
    trusted(event);
    if (operation === "take-captured") return screenAsk!.takeCaptured();
    if (operation === "take-unavailable") return screenAsk!.takeUnavailable();
    return screenAsk!.handle(operation);
  });
  // The cloud profile reads and saves with the stored device credential; the
  // token and the reply bytes stay in this process.
  ipcMain.handle("arca:profile-cloud", async (event, operation: unknown, origin: unknown, profile: unknown) => {
    trusted(event);
    const token = profileToken(await signInStore.load());
    if (!token) return { kind: "notLinked" };
    if (operation !== "read" && operation !== "save") throw new Error("invalid profile operation");
    return profileCloudRequest(operation, typeof origin === "string" ? origin : "", token, profile);
  });
  registerPrintPdf(trusted);
  registerRecordingExport(trusted);
  ipcMain.handle("arca:chat-alerts", (event, value?: unknown) => {
    trusted(event);
    if (value === undefined) return alertsEnabled();
    if (typeof value !== "boolean") throw new Error("invalid preference");
    writeFileSync(alertFile(), value ? "on" : "off", { mode: 0o600 });
    if (!value) alerts.clear();
    notch?.setOfferSend(value);
    return value;
  });
  // The window tells the notch which chat is the main chat and what its voice session is doing.
  ipcMain.handle("arca:notch-main", (event, id: unknown) => {
    trusted(event);
    if (id !== null && (typeof id !== "string" || !THREAD_ID.test(id))) throw new Error("invalid thread");
    if (id === notchMain) return;
    notchMain = id;
    notch?.setMain(id);
  });
  ipcMain.handle("arca:notch-talk-phase", (event, phase: unknown) => {
    trusted(event);
    if (!isNotchTalkPhase(phase)) throw new Error("invalid phase");
    notch?.setTalk(phase);
  });
  ipcMain.handle("arca:notch", (event, value?: unknown) => {
    trusted(event);
    if (value === undefined) return notchEnabled(notchFile());
    if (typeof value !== "boolean") throw new Error("invalid preference");
    saveNotchEnabled(notchFile(), value);
    syncNotch();
    return value;
  });
  ipcMain.handle("arca:notch-meeting-prompt", (event, value?: unknown) => {
    trusted(event);
    if (value === undefined) return notchEnabled(meetingPromptFile());
    if (typeof value !== "boolean") throw new Error("invalid preference");
    saveNotchEnabled(meetingPromptFile(), value);
    notch?.setAskMeetings(value);
    return value;
  });
  ipcMain.handle("arca:notch-character", (event, value: unknown) => {
    trusted(event);
    const color = readNotchColor(value);
    if (color === undefined) throw new Error("invalid color");
    notchColor = color;
    notch?.setCharacter(color);
  });
  // The sidebar's count of threads that need the person (approval, question, failure, unread result).
  ipcMain.handle("arca:attention", (event, count: unknown) => {
    trusted(event);
    if (typeof count !== "number" || !Number.isInteger(count) || count < 0 || count > 999) throw new Error("invalid count");
    app.dock?.setBadge(count ? String(count) : "");
  });
  ipcMain.handle("arca:take-open-chat", event => {
    trusted(event);
    const id = openFromAlert;
    openFromAlert = null;
    return id;
  });
  ipcMain.handle("arca:take-open-meeting", async event => {
    trusted(event);
    const pending = openFromMeetingAlert;
    openFromMeetingAlert = null;
    if (!pending) return null;
    const record = await signInStore.load().catch(() => undefined);
    return record !== undefined && ownerMatches(record, pending.owner) ? pending.target : null;
  });
  if (app.isPackaged) ipcMain.on("arca:update-language", (event, lang) => {
    if (event.sender === mainWindow?.webContents && event.senderFrame === event.sender.mainFrame && (lang === "en" || lang === "ko")) { alertLanguage = lang; notch?.setLanguage(lang); }
  });
  ipcMain.handle("arca:provider-login", async (event, driver: unknown) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    const commands = new Map([["claudeAgent", "claude auth login"], ["codex", "codex login"], ["grok", "grok login"],
      ["kiro", "kiro-cli login"], ["fx", "fx login"], ["muse", "muse login"], ["cursor", "cursor-agent login"],
      ["opencode", "opencode auth login"], ["pi", "pi"]]);
    const command = typeof driver === "string" && commands.get(driver);
    if (!command) throw new Error("unknown login command");
    await promisify(execFile)("/usr/bin/osascript", ["-e", `tell application "Terminal" to do script "${command}"`, "-e", 'tell application "Terminal" to activate']);
  });
  // Codex and Claude sign in inside Arca: the CLI's own login runs here, the renderer polls its state.
  const login = createSystemLogin(url => shell.openExternal(assertWebUrl(url)),
    app.isPackaged ? app.getPath("userData") : undefined);
  ipcMain.handle("arca:provider-login:start", (event, driver: unknown, home?: unknown) => {
    trusted(event);
    if (typeof driver !== "string" || !supportsInAppLogin(driver)) throw new Error("invalid driver");
    const folder = home === undefined ? undefined : accountHome(home, app.getPath("home"));
    if (home !== undefined && !folder) throw new Error("invalid account folder");
    if (folder) mkdirSync(folder, { recursive: true, mode: 0o700 });
    return login.start(driver, folder ?? undefined);
  });
  ipcMain.handle("arca:provider-login:sign-out", (event, driver: unknown, home?: unknown) => {
    trusted(event);
    if (typeof driver !== "string") throw new Error("invalid driver");
    const folder = home === undefined ? undefined : accountHome(home, app.getPath("home"));
    if (home !== undefined && !folder) throw new Error("invalid account folder");
    return login.signOut(driver, folder ?? undefined);
  });
  ipcMain.handle("arca:system", async (event, op: unknown, arg?: unknown) => {
    trusted(event);
    if (op === "open-logs") {
      logs.write("main.log", "opened the log folder");
      const failure = await shell.openPath(logs.dir);
      if (failure) throw new Error("could not open the log folder");
      return;
    }
    if (op === "login-item") return app.getLoginItemSettings().openAtLogin;
    if (op === "set-login-item" && typeof arg === "boolean") {
      app.setLoginItemSettings({ openAtLogin: arg, args: arg ? ["--hidden"] : [] });
      return app.getLoginItemSettings().openAtLogin;
    }
    if (!updateControl) throw new Error("updates unavailable");
    if (op === "updates") return updateControl.status();
    if (op === "check-updates") return updateControl.check();
    if (op === "set-auto-updates" && typeof arg === "boolean") return updateControl.setAuto(arg);
    throw new Error("invalid system request");
  });
  ipcMain.handle("arca:provider-login:state", (event) => { trusted(event); return login.state(); });
  ipcMain.handle("arca:provider-login:cancel", (event) => { trusted(event); login.cancel(); });
  ipcMain.handle("arca:provider-login:code", (event, code: unknown) => {
    trusted(event);
    return typeof code === "string" && login.submitCode(code);
  });
  app.on("before-quit", () => login.cancel());
  // A sign-in finished in Terminal and the browser: come back, but only take focus while the user
  // is plausibly still in that sign-in. Long after they left Arca, bounce the Dock icon instead.
  ipcMain.handle("arca:focus-app", (event) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    if (mainWindow.isFocused()) return;
    if (Date.now() - leftAt > FOCUS_STEAL_WINDOW_MS) { app.dock?.bounce("informational"); return; }
    app.focus({ steal: true });
    focusMainWindow();
  });
  ipcMain.handle("arca:device-request", (event, operation, token) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown sign-in caller");
    return deviceRequest(operation, token);
  });
  ipcMain.handle("arca:app-info", (event): ArcaAppInfo => {
    trusted(event);
    return appInfo;
  });
  ipcMain.handle("arca:harness-endpoint", (event) => {
    trusted(event);
    return endpoint;
  });
  ipcMain.handle("arca:open-external", (event, url: string) => {
    trusted(event);
    return shell.openExternal(assertWebUrl(url));
  });
  ipcMain.handle("arca:sign-in-record:load", (event) => {
    trusted(event);
    return signInStore.load();
  });
  async function changeOwner(update: () => void | Promise<void>) {
    const endUpdate = legacyArchive.beginOwnerUpdate();
    try {
      const before = JSON.stringify(chatOwner(await signInStore.load()));
      await update();
      if (before === JSON.stringify(chatOwner(await signInStore.load()))) return;
      openFromMeetingAlert = null;
      if (app.isPackaged && !process.env.ARCA_HARNESSD_CONFIG) {
        app.relaunch();
        app.quit();
      }
    } finally { endUpdate(); }
  }
  ipcMain.handle("arca:sign-in-record:save", (event, record: string) => {
    trusted(event);
    return changeOwner(() => signInStore.save(record));
  });
  ipcMain.handle("arca:sign-in-record:delete", (event) => {
    trusted(event);
    return changeOwner(() => signInStore.delete());
  });
  const pickFolder = async () => {
    const picked = await dialog.showOpenDialog(mainWindow!, { properties: ["openDirectory", "createDirectory"] });
    return picked.canceled ? null : picked.filePaths[0] ?? null;
  };
  // The bundled daemon records the microphone, but only this process can show the macOS prompt: asked from
  // the daemon, an undetermined permission blocks the start forever. Resolve it here first.
  ipcMain.handle("arca:microphone-access", async (event) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    const status = systemPreferences.getMediaAccessStatus("microphone");
    if (status === "not-determined") return systemPreferences.askForMediaAccess("microphone");
    return status === "granted";
  });
  ipcMain.handle("arca:pick-folder", async (event) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    return pickFolder();
  });
  // Memory's local notes: an Obsidian vault read-only, plus Arca's own memories file. Never uploaded.
  const notes = createNotesService({
    configPath: join(app.getPath("home"), "Library", "Application Support", "obsidian", "obsidian.json"),
    statePath: join(app.getPath("userData"), "obsidian-vault.json"),
    memoriesPath: join(app.getPath("home"), ".arca", "local-memories.json"),
    memoryRoot: join(app.getPath("documents"), "Arca", "Memory"),
    pickFolder,
  });
  void notes.initialize().catch(() => log("Could not initialize the memory folder"));
  ipcMain.handle("arca:notes", async (event, op: unknown, arg: unknown) => {
    trusted(event);
    if (op === "snapshot") return notes.snapshot();
    if (op === "open-folder") {
      await notes.initialize();
      const result = await shell.openPath(join(app.getPath("documents"), "Arca", "Memory"));
      if (result) throw new Error("could not open the memory folder");
      return;
    }
    if (op === "save-highlight" && arg && typeof arg === "object" && "id" in arg && "quote" in arg &&
        typeof arg.id === "string" && arg.id.length <= 128 &&
        typeof arg.quote === "string" && arg.quote.trim() && Buffer.byteLength(arg.quote) <= 16 * 1024) {
      return notes.saveHighlight(arg.id, arg.quote.trim());
    }
    // Forgetting a saved quote is one host-side authorized operation: the private
    // chat daemon of the current owner revokes the claim (loopback proxy injects
    // the caller secret), and only the confirmed result removes the hashed mirror.
    // The renderer never holds a standalone destructive capability.
    if (op === "forget-writing" && arg && typeof arg === "object" && "claimId" in arg &&
        typeof arg.claimId === "string" && arg.claimId.length <= 128 &&
        "expectedRevision" in arg && typeof arg.expectedRevision === "number" && Number.isSafeInteger(arg.expectedRevision)) {
      if (!chatProxy) throw new Error("the private chat daemon is not running");
      return forgetWriting({ fetch, baseUrl: chatProxy.url, removeMirror: (claimId) => notes.removeHighlight(claimId) },
        arg.claimId, arg.expectedRevision);
    }
    if (op === "connect" && (arg === undefined || typeof arg === "string")) return notes.connect(arg);
    if (op === "disconnect") return notes.disconnect();
    if (op === "search" && typeof arg === "string" && arg.length <= 200) return notes.search(arg);
    if (op === "read" && typeof arg === "string" && arg.length <= 1024) return notes.read(arg);
    throw new Error("invalid notes request");
  });
  ipcMain.handle("arca:reveal-path", async (event, threadId: unknown) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    if (typeof threadId !== "string" || !/^(?:[0-9a-f]{64}|import:(?:claudeAgent|codex|pi):[\w-]{1,96})$/i.test(threadId)) throw new Error("unknown thread");
    const service = await endpoint;
    if (!service) throw new Error("chat unavailable");
    const url = (service.chatBaseUrl ?? service.baseUrl) + "/v3/chat/threads/" + threadId + "/workspace";
    const response = await fetch(url, { redirect: "error" });
    if (!response.ok) throw new Error("workspace unavailable");
    const value: unknown = await response.json();
    if (!value || typeof value !== "object" || !("folder" in value) || typeof value.folder !== "string" ||
        !isAbsolute(value.folder) || realpathSync(value.folder) !== value.folder || !statSync(value.folder).isDirectory()) throw new Error("invalid workspace");
    shell.showItemInFolder(value.folder);
  });
  // A project's folder in Finder: the root comes from the daemon's project list, never from the page.
  ipcMain.handle("arca:reveal-project", async (event, projectId: unknown) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    if (typeof projectId !== "string" || !/^[\w-]{1,128}$/.test(projectId)) throw new Error("unknown project");
    const service = await endpoint;
    if (!service) throw new Error("chat unavailable");
    const response = await fetch((service.chatBaseUrl ?? service.baseUrl) + "/v3/chat/projects", { redirect: "error" });
    if (!response.ok) throw new Error("projects unavailable");
    const list: unknown = await response.json();
    const root = Array.isArray(list) ? list.find((p) => p && typeof p === "object" && p.id === projectId)?.workspaceRoot : undefined;
    if (typeof root !== "string" || !isAbsolute(root) || !statSync(root, { throwIfNoEntry: false })?.isDirectory()) throw new Error("folder not found");
    shell.showItemInFolder(root);
  });
  ipcMain.handle("arca:share-text", (event, text: unknown) => {
    if (event.sender !== mainWindow?.webContents || event.senderFrame !== mainWindow.webContents.mainFrame) throw new Error("unknown caller");
    if (typeof text !== "string" || text.length > 100_000 || !text.trim()) throw new Error("nothing to share");
    new ShareMenu({ texts: [text] }).popup({ window: mainWindow });
  });
  ipcMain.handle("arca:browser-open", (event, url: string) => {
    trusted(event);
    return browserManager.browserOpenUrl(url);
  });
}

function createWindow(): BrowserWindow {
  const window = new BrowserWindow({
    width: 1440,
    height: 900,
    minWidth: 900,
    minHeight: 648,
    title: "Arca",
    show: false,
    backgroundColor: nativeTheme.shouldUseDarkColors ? "#101113" : "#ffffff",
    webPreferences: {
      webviewTag: true,
      preload: join(import.meta.dirname, "preload.cjs"),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });
  window.webContents.session.setPermissionRequestHandler((contents, permission, callback, details) => {
    if (permission !== "media") { callback(contents === window.webContents); return; }
    if (contents !== window.webContents || !details.isMainFrame || !("mediaTypes" in details) || !details.mediaTypes?.length ||
        details.mediaTypes.some(type => type !== "audio")) { callback(false); return; }
    void systemPreferences.askForMediaAccess("microphone").then(callback, () => callback(false));
  });
  window.webContents.on("render-process-gone", (_event, details) => { logs.write("main.log", `window process gone: ${details.reason}`); stopVoice(); });
  window.on("closed", () => {
    if (mainWindow === window) mainWindow = null;
    syncChatWindowVisibility();
    stopVoice();
  });
  const reportVisibility = () => syncChatWindowVisibility();
  window.on("show", reportVisibility);
  window.on("hide", reportVisibility);
  window.on("minimize", reportVisibility);
  window.on("restore", reportVisibility);
  window.on("focus", () => alerts.clear());
  window.on("blur", () => { leftAt = Date.now(); });
  markStartup("window");
  guardShellWindow(window);
  guardPreviewWindow(window);
  window.once("ready-to-show", () => showWindow(window));
  const devServerUrl = process.env.VITE_DEV_SERVER_URL;
  if (devServerUrl) {
    void window.loadURL(devServerUrl);
    if (process.env.ARCA_DEVTOOLS === "1") window.webContents.openDevTools({ mode: "detach" });
  } else {
    const file = join(import.meta.dirname, "../renderer/index.html");
    bindRecordingOrigin(window, pathToFileURL(file).href, () => chatProxy?.url);
    void window.loadFile(file);
  }
  mainWindow = window;
  return window;
}

app.on("second-instance", (_event, argv) => {
  focusMainWindow();
  const link = argv.find((arg) => arg.startsWith(`${LINK_SCHEME}://`));
  if (link) handleLinkUrl(link);
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") app.quit();
});

app.on("activate", () => {
  if (BrowserWindow.getAllWindows().length === 0) createWindow();
  else focusMainWindow();
});

// The quit path owns the sidecar: SIGTERM first, SIGKILL only after the grace
// period, and the proxy closes so no renderer request survives the shell.
app.on("before-quit", (event) => {
  if (quitting) return;
  quitting = true;
  stopChatWindowVisibility();
  screenAsk?.stop();
  stopVoice();
  syncNotch();
  event.preventDefault();
  const stopped = (async () => {
    await Promise.all([
      sidecar && shutdownSidecar(sidecar),
      chatSidecar && shutdownSidecar(chatSidecar, BUNDLED_CHAT_SHUTDOWN_GRACE_MS),
    ]);
    await Promise.all([proxy?.close(), chatProxy?.close()]);
  })();
  void stopped.then(() => {
    app.quit();
  });
});

app.whenReady().then(() => {
  markStartup("ready");
  // The store falls back to plaintext 0600 per save when the keyring cannot
  // encrypt; safeStorage itself stays wired so encrypted records still decode.
  const signInStore = createSignInStore({
    directory: app.getPath("userData"),
    safeStorage,
  });
  ownerStore = signInStore;
  // The browser launcher owns one BrowserWindow per accepted https address;
  // its events stream to the main window's renderer over the bridge.
  const browserManager = createBrowserManager({
    onEvent: (event) => {
      if (mainWindow !== null && !mainWindow.isDestroyed()) {
        mainWindow.webContents.send("arca:browser-event", event);
      }
    },
  });

  updateControl = registerUpdates(() => mainWindow, async () => {
    // A separately configured harness has independent admission. Defer its
    // restart until that daemon supports the same reservation contract.
    if (sidecar || !chatProxy) return null;
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 5000);
    try {
      const response = await fetch(chatProxy.url + "/desktop-update/reserve", {
        method: "POST", signal: controller.signal, redirect: "error",
      });
      if (response.status === 200) return controller;
      controller.abort();
      return null;
    } catch {
      controller.abort();
      return null;
    } finally {
      clearTimeout(timeout);
    }
  });
  stopVoice = registerTalkVoice(() => mainWindow);
  registerIpc(signInStore, browserManager);
  screenAsk?.start();
  endpoint = startBackend(signInStore).catch((error: unknown) => {
    log(`harness proxy failed: ${describe(error)}`);
    return null;
  });
  createWindow();
});

/** Meeting events carry their daemon's owner: drop them when the sign-in owner already changed. */
async function deliverChatSignal(signal: ChatSignal, store: SignInStore): Promise<void> {
  if (signal.kind === "meeting") {
    const record = await store.load().catch(() => undefined);
    if (record === undefined || !ownerMatches(record, chatOwnerAtStart)) return;
  }
  alerts.receive(signal);
  notch?.refresh();
}

async function startBackend(store: SignInStore): Promise<HarnessEndpointInfo | null> {
  const configPath = resolveConfigPath(process.env);
  if (app.isPackaged && !process.env.ARCA_HARNESSD_CONFIG) {
    const owner = chatOwner(await store.load());
    chatOwnerAtStart = owner;
    const backend = await startBundledChat(process.resourcesPath, app.getPath("userData"), owner, (child) => { chatSidecar = child; }, line => { console.log(`[arca] ${line}`); logs.write("daemon.log", line); }, signal => { void deliverChatSignal(signal, store); }, recordingChanged);
    attachPhoneLink(store, backend);
    chatBackend = backend;
    stopChatWindowVisibility();
    const visibility = watchChatWindowVisibility(
      () => Boolean(mainWindow && !mainWindow.isDestroyed() && mainWindow.isVisible() && !mainWindow.isMinimized()),
      async (visible) => {
        const response = await fetch(`http://127.0.0.1:${backend.target.port}${WINDOW_VISIBILITY_PATH}`, {
          method: "POST", redirect: "error", signal: AbortSignal.timeout(2_000),
          headers: { authorization: `Bearer ${backend.bearer}`, "content-type": "application/json" },
          body: JSON.stringify({ visible }),
        });
        if (!response.ok) throw new Error(`daemon returned ${response.status}`);
      },
      (error) => log(`chat window visibility: ${describe(error)}`),
    );
    stopChatWindowVisibility = visibility.stop;
    syncChatWindowVisibility = visibility.sync;
    syncNotch();
    chatProxy = await startHarnessProxy({ ...backend, recordingMedia: true });
    if (!existsSync(configPath)) return { baseUrl: chatProxy.url, chatBaseUrl: chatProxy.url };
  }
  let target: HarnessTarget = { ...DEFAULT_HARNESS_TARGET };
  let bearer: string | null = null;

  let config: ReturnType<typeof readDaemonEndpoint> | null = null;
  try {
    config = readDaemonEndpoint(configPath);
    target = config.target;
    bearer = config.callerSecret;
  } catch (error) {
    log(`no readable harnessd config at ${configPath}; starting without a daemon (${describe(error)})`);
  }

  const binaryPath = resolveSidecarBinary({
    isPackaged: app.isPackaged,
    resourcesPath: app.isPackaged ? process.resourcesPath : null,
    env: process.env,
    workspaceTargetDir: app.isPackaged ? null : join(app.getAppPath(), "../../target"),
  });

  if (binaryPath && config) {
    log(`spawning sidecar ${binaryPath} --config ${configPath}`);
    sidecar = spawnSidecar({ binaryPath, configPath, onLog: (line) => log(`harnessd: ${line}`) });
    sidecar.on("error", (error) => log(`sidecar failed to start: ${String(error)}`));
    sidecar.on("exit", (code, signal) => {
      if (!quitting) log(`sidecar exited (code=${String(code)} signal=${String(signal)})`);
    });
  } else {
    log(binaryPath ? "no harnessd config; the sidecar will not start" : "no sidecar binary; run a daemon separately or set ARCA_HARNESSD_BIN");
  }

  markStartup("sidecar");
  void waitForEndpoint(target, { timeoutMs: READY_TIMEOUT_MS, pollMs: 25 }).then((ready) => {
    if (ready) markStartup("daemon");
    log(ready ? `harness endpoint at ${target.host}:${target.port} is ready` : `harness endpoint at ${target.host}:${target.port} did not become ready within ${READY_TIMEOUT_MS}ms`);
  });

  proxy = await startHarnessProxy({ target, bearer });
  if (quitting) {
    await proxy.close();
    return null;
  }
  log(`harness proxy ready (target ${target.host}:${target.port})`);
  return { baseUrl: proxy.url, chatBaseUrl: chatProxy?.url };
}


function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
