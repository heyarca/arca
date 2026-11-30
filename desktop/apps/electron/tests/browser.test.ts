// The renderer browser surface: the thin command mirror over the bridge
// (Tauri binding names), the shared BrowserData face built on it, and the
// adapter selector that swaps the face in for Electron runtimes. The shared
// screen and its browserIssue mapping are consumed unchanged.

import { afterEach, describe, expect, it, vi } from "vitest";
import type { BrowserOpenResult } from "../src/bridge";
import { commands, onBrowserEvent } from "../src/browser";
import { electronBrowserData } from "../src/data/electronBrowser";
import { createElectronRuntime, isElectronRuntime, selectBrowserData } from "../src/data/adapter";
import { browserData as sharedBrowserData, browserIssue } from "../../desktop/src/data/browser";

const ok: BrowserOpenResult = { status: "ok", data: null };
const fail = (kind: "invalidLink" | "browserWindow"): BrowserOpenResult => ({
  status: "error",
  error: { kind },
});

const bridgeFace = () => ({
  browserOpenUrl: vi.fn<(url: string) => Promise<BrowserOpenResult>>(async () => ok),
  onBrowserEvent: vi.fn(() => () => undefined),
});

// The adapter runtime bridge: the same face adapter.test.ts builds on, with
// no live network - nothing here calls the daemon.
const runtimeBridge = () => ({
  harnessEndpoint: vi.fn(async () => ({ baseUrl: "http://127.0.0.1:45121" })),
  openExternal: vi.fn(async () => undefined),
  loadSignInRecord: vi.fn(async () => null),
  saveSignInRecord: vi.fn(async () => undefined),
  deleteSignInRecord: vi.fn(async () => undefined),
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("the renderer command mirror", () => {
  it("routes the Tauri-named command through the window.arca bridge", async () => {
    const face = bridgeFace();
    vi.stubGlobal("window", { arca: face });
    await commands.browserOpenUrl("https://example.test/notes");
    expect(face.browserOpenUrl).toHaveBeenCalledExactlyOnceWith("https://example.test/notes");
    const listener = vi.fn();
    const stop = onBrowserEvent(listener);
    expect(face.onBrowserEvent).toHaveBeenCalledExactlyOnceWith(listener);
    stop();
  });

  it("refuses to run without the preload bridge", () => {
    expect(() => commands.browserOpenUrl("https://example.test/")).toThrow(/window\.arca bridge/);
  });
});

describe("electronBrowserData", () => {
  it("resolves the ok envelope and passes the address untouched", async () => {
    const browser = { browserOpenUrl: vi.fn(async () => ok) };
    const data = electronBrowserData({ browser });
    await expect(data.openUrl("https://example.test/notes")).resolves.toBeUndefined();
    expect(browser.browserOpenUrl).toHaveBeenCalledExactlyOnceWith("https://example.test/notes");
  });

  it("throws the typed error objects the shared browserIssue mapping expects", async () => {
    for (const kind of ["invalidLink", "browserWindow"] as const) {
      const data = electronBrowserData({ browser: { browserOpenUrl: async () => fail(kind) } });
      let caught: unknown;
      try {
        await data.openUrl("https://example.test/");
      } catch (error) {
        caught = error;
      }
      expect(caught).toEqual({ kind });
      // The shared screen maps invalidLink to its own copy and anything else
      // to browserUi.windowError - unchanged behavior across shells.
      expect(browserIssue(caught)).toBe(kind === "invalidLink" ? "invalidLink" : "browserUi.windowError");
    }
  });
});

describe("selectBrowserData", () => {
  it("keeps the shared Tauri face outside Electron", () => {
    expect(isElectronRuntime()).toBe(false);
    expect(selectBrowserData()).toBe(sharedBrowserData);
  });

  it("swaps the bridge-backed face in inside Electron", async () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 Electron/45.0" });
    const arca = bridgeFace();
    vi.stubGlobal("window", { arca });
    const runtime = await createElectronRuntime(runtimeBridge());
    const data = selectBrowserData();
    expect(data).not.toBe(sharedBrowserData);
    await data.openUrl("https://example.test/notes");
    expect(arca.browserOpenUrl).toHaveBeenCalledExactlyOnceWith("https://example.test/notes");
    runtime.dispose();
  });
});
