import { expect, it, vi } from "vitest";

const { loadFile, waitForEndpoint, contents, handlers, popup, windows } = vi.hoisted(() => ({
  windows: [] as { once: ReturnType<typeof vi.fn>; show: ReturnType<typeof vi.fn> }[],
  loadFile: vi.fn(),
  contents: { mainFrame: {}, session: { setPermissionRequestHandler: vi.fn(), webRequest: { onBeforeSendHeaders: vi.fn() } }, on: vi.fn(), setWindowOpenHandler: vi.fn() },
  handlers: new Map<string, (event: unknown, payload: unknown) => unknown>(),
  popup: vi.fn(),
  waitForEndpoint: vi.fn(() => new Promise<boolean>(() => {})),
}));

vi.mock("electron", () => ({
  app: {
    on: vi.fn(),
    isActive: () => false,
    whenReady: () => Promise.resolve(),
    getVersion: () => "test",
    getLoginItemSettings: () => ({ wasOpenedAtLogin: false, openAtLogin: false }),
    getPath: () => "/unused",
    getAppPath: () => "/unused",
    requestSingleInstanceLock: () => true, commandLine: { appendSwitch: vi.fn() },
    setAsDefaultProtocolClient: vi.fn(),
  },
  BrowserWindow: class {
    constructor() { windows.push(this); }
    once = vi.fn();
    on = vi.fn();
    show = vi.fn();
    isDestroyed = () => false;
    loadFile = loadFile;
    webContents = contents;
  },
  nativeTheme: { shouldUseDarkColors: false },
  ipcMain: { handle: (name: string, fn: (event: unknown, payload: unknown) => unknown) => handlers.set(name, fn) },
  ShareMenu: class { popup = popup; },
  safeStorage: {},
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

// The phone link lives outside this package and would load an unmocked electron.
vi.mock("../../../relay/desktop-session", () => ({ attachPhoneLink: vi.fn() }));

vi.mock("../src/sidecar", () => ({
  resolveSidecarBinary: () => null,
  waitForEndpoint,
}));
vi.mock("../src/proxy", () => ({
  startHarnessProxy: () => Promise.resolve({ url: "http://127.0.0.1:1" }),
}));

it("loads the window while the daemon readiness probe is pending", async () => {
  await import("../src/main");
  expect(waitForEndpoint).toHaveBeenCalledOnce();
  expect(loadFile).toHaveBeenCalledOnce();
});

it("keeps the first window hidden while macOS keeps Arca in the background", async () => {
  await import("../src/main");
  const window = windows[0]!;
  const ready = window.once.mock.calls.find(([event]) => event === "ready-to-show")![1] as () => void;
  ready();
  expect(window.show).toHaveBeenCalledTimes(process.platform === "darwin" ? 0 : 1);
});

it("shares only bounded text from the main frame", async () => {
  await import("../src/main");
  const share = handlers.get("arca:share-text")!;
  const main = { sender: contents, senderFrame: contents.mainFrame };
  expect(() => share({ ...main, senderFrame: {} }, "sample")).toThrow("unknown caller");
  expect(() => share(main, " ".repeat(100_001))).toThrow("nothing to share");
  expect(() => share(main, "   ")).toThrow("nothing to share");
  expect(popup).not.toHaveBeenCalled();
  share(main, "sample");
  expect(popup).toHaveBeenCalledOnce();
});

it("rejects preview browser handoffs from any other sender or subframe", async () => {
  await import("../src/main");
  const open = handlers.get("arca:open-external")!;
  const target = "http://localhost:3000/";
  expect(() => open({ sender: {}, senderFrame: contents.mainFrame }, target)).toThrow("unknown caller");
  expect(() => open({ sender: contents, senderFrame: {} }, target)).toThrow("unknown caller");
});

it.each(["app-info", "harness-endpoint", "sign-in-record:load", "sign-in-record:save", "sign-in-record:delete", "browser-open"])(
  "restricts arca:%s to the shell's main frame", async channel => {
    await import("../src/main");
    const invoke = handlers.get(`arca:${channel}`)!;
    expect(() => invoke({ sender: contents, senderFrame: {} }, undefined)).toThrow("unknown caller");
    expect(() => invoke({ sender: {}, senderFrame: contents.mainFrame }, undefined)).toThrow("unknown caller");
  },
);
