import { expect, it, vi } from "vitest";

const { loadFile, waitForEndpoint } = vi.hoisted(() => ({
  loadFile: vi.fn(),
  waitForEndpoint: vi.fn(() => new Promise<boolean>(() => {})),
}));

vi.mock("electron", () => ({
  app: {
    on: vi.fn(),
    whenReady: () => Promise.resolve(),
    getVersion: () => "test",
    getPath: () => "/unused",
    getAppPath: () => "/unused",
    requestSingleInstanceLock: () => true,
    setAsDefaultProtocolClient: vi.fn(),
  },
  BrowserWindow: class {
    once = vi.fn();
    on = vi.fn();
    loadFile = loadFile;
    webContents = { session: { setPermissionRequestHandler: vi.fn() }, on: vi.fn(), setWindowOpenHandler: vi.fn() };
  },
  nativeTheme: { shouldUseDarkColors: false },
  ipcMain: { handle: vi.fn() },
  safeStorage: {},
  shell: {},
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
