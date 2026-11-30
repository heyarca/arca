import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createElectronData,
  createElectronRuntime,
  isElectronRuntime,
  selectDesktopData,
  selectHarnessData,
  selectRecordingData,
} from "./adapter";
import { DEFAULT_ARCA_ORIGIN } from "./electronSignIn";

// The shared Tauri implementations stay hermetic in these tests: the runtime
// selection must fall through to them without loading their host APIs.
vi.mock("../../../desktop/src/data/contract", () => ({
  desktopData: { __host: "tauri" },
}));
vi.mock("../../../desktop/src/data/harness", () => ({
  nativeHarnessData: { __host: "tauri" },
}));
vi.mock("../../../desktop/src/data/recording", () => ({
  recordingData: { __host: "tauri" },
}));

const bridge = () => ({
  config: { daemonBaseUrl: "http://127.0.0.1:4733", cloudOrigin: undefined },
  openExternal: vi.fn(async () => undefined),
  harnessBearer: vi.fn(async () => "caller-secret-caller-secret-caller-1"),
  loadSignInRecord: vi.fn(async () => null),
  saveSignInRecord: vi.fn(async () => undefined),
  deleteSignInRecord: vi.fn(async () => undefined),
});

describe("adapter runtime selection", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it("selects the Tauri implementations outside Electron", () => {
    expect(isElectronRuntime()).toBe(false);
    expect(selectDesktopData()).toEqual({ __host: "tauri" });
    expect(selectHarnessData()).toEqual({ __host: "tauri" });
    expect(selectRecordingData()).toEqual({ __host: "tauri" });
  });

  it("builds the electron stack from the preload bridge", async () => {
    const fakeBridge = bridge();
    const runtime = createElectronRuntime(fakeBridge);
    expect(runtime.data.listChatThreads).toBeTypeOf("function");
    expect(runtime.harness.subscribe).toBeTypeOf("function");
    await expect(runtime.data.listChatThreads()).resolves.toEqual([]);
    await expect(runtime.data.listMeetings()).resolves.toEqual({
      generation: 0,
      value: { kind: "offline", meetings: null },
    });
    // The shell's restore pass reads the stored record exactly once.
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(fakeBridge.loadSignInRecord).toHaveBeenCalledTimes(1);
    runtime.dispose();
  });

  it("throws without the preload bridge inside Electron", () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 Electron/33.0" });
    expect(isElectronRuntime()).toBe(true);
    expect(() => selectDesktopData()).toThrow(/window\.arca bridge/);
  });

  it("createElectronData returns the DesktopData face", () => {
    const data = createElectronData(bridge());
    expect(data.signInState).toBeTypeOf("function");
    expect(data.startSignIn).toBeTypeOf("function");
    expect(data.copyMarkdownCode).toBeTypeOf("function");
  });

  it("keeps the electron marker out of the tauri path", () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 (Macintosh) Chrome/130 Safari/537" });
    expect(isElectronRuntime()).toBe(false);
    expect(DEFAULT_ARCA_ORIGIN).toContain("https://");
  });
});
