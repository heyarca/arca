// A keychain prompt ("Arca Safe Storage") must never stall startup: the window
// loads at once, the bundled chat daemon waits for the decrypted sign-in
// record, and a denied decrypt leaves the app working signed out.

import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it, vi } from "vitest";

const userData = mkdtempSync(join(tmpdir(), "arca-keyring-"));
writeFileSync(join(userData, "sign-in-record"), Buffer.concat([
  Buffer.from("arca-sign-in-record v1 encrypted "), Buffer.from([1, 2, 3]),
]));

const { loadFile, startBundledChat, decrypt } = vi.hoisted(() => ({
  loadFile: vi.fn(),
  startBundledChat: vi.fn(() => Promise.reject(new Error("stop after owner is read"))),
  decrypt: vi.fn(),
}));

vi.mock("electron", () => ({
  app: {
    on: vi.fn(), whenReady: () => Promise.resolve(), isPackaged: true, getVersion: () => "test", getLoginItemSettings: () => ({ wasOpenedAtLogin: false, openAtLogin: false }),
    getPath: () => userData, getAppPath: () => "/unused", requestSingleInstanceLock: () => true, commandLine: { appendSwitch: vi.fn() },
    setAsDefaultProtocolClient: vi.fn(),
  },
  BrowserWindow: class {
    once = vi.fn(); on = vi.fn(); loadFile = loadFile;
    webContents = { mainFrame: {}, session: { setPermissionRequestHandler: vi.fn(), webRequest: { onBeforeSendHeaders: vi.fn() } }, on: vi.fn(), setWindowOpenHandler: vi.fn() };
  },
  nativeTheme: { shouldUseDarkColors: false },
  ipcMain: { handle: vi.fn(), on: vi.fn() },
  ShareMenu: class {},
  // Only the async API exists: the deprecated sync decryptString would block
  // the main process behind the keychain prompt.
  safeStorage: { decryptStringAsync: decrypt },
  shell: {},
  // The screen-ask shell wiring: off by default, and the shortcut stays free.
  screen: {
    getCursorScreenPoint: () => ({ x: 0, y: 0 }),
    getDisplayNearestPoint: () => ({ id: 1, size: { width: 10, height: 10 }, scaleFactor: 1 }),
    getPrimaryDisplay: () => ({ id: 1, size: { width: 10, height: 10 }, scaleFactor: 1 }),
  },
  desktopCapturer: { getSources: vi.fn(async () => []) },
  globalShortcut: { register: vi.fn(() => false), unregister: vi.fn() },
  systemPreferences: { getMediaAccessStatus: () => "granted" },
}));
vi.mock("../../../relay/desktop-session", () => ({ attachPhoneLink: vi.fn() }));
vi.mock("../src/bundledChat", async (original) => ({ ...(await original<object>()), startBundledChat }));
vi.mock("../src/proxy", () => ({ startHarnessProxy: () => Promise.resolve({ url: "http://127.0.0.1:1" }) }));
vi.mock("../src/updates", () => ({ registerUpdates: vi.fn() }));
vi.mock("../src/talkVoice", () => ({ registerTalkVoice: () => vi.fn() }));
vi.mock("../src/screenSnapshots", () => ({ registerScreenSnapshots: vi.fn() }));

const owner = { owner: { userId: "u1", organizationId: "o1" } };
const startOwner = () => (startBundledChat.mock.calls[0] as unknown[])[2];
const settle = () => new Promise(resolve => setTimeout(resolve, 20));

it("loads the window before a pending keychain prompt and starts chat once it is allowed", async () => {
  let allow!: (value: { result: string; shouldReEncrypt: boolean }) => void;
  decrypt.mockReturnValue(new Promise(resolve => { allow = resolve; }));
  await import("../src/main");
  await settle();
  expect(loadFile).toHaveBeenCalledOnce();
  expect(decrypt).toHaveBeenCalledOnce();
  expect(startBundledChat).not.toHaveBeenCalled();
  allow({ result: JSON.stringify(owner), shouldReEncrypt: false });
  await settle();
  expect(startOwner()).toEqual(owner.owner);
});

it("starts signed out when the keychain denies decryption", async () => {
  vi.resetModules();
  startBundledChat.mockClear();
  loadFile.mockClear();
  decrypt.mockRejectedValue(new Error("denied"));
  await import("../src/main");
  await settle();
  expect(loadFile).toHaveBeenCalledOnce();
  expect(startOwner()).toBeNull();
});
