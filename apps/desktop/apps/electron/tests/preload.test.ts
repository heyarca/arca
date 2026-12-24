// The bridge surface: the preload registers the window.arca contract with a
// mocked electron module - the six original members stay untouched, and the
// browser additions map to their channels (arca:browser-open invoke,
// arca:browser-event push with an unsubscribe function).

import { beforeEach, describe, expect, it, vi } from "vitest";
import { ipcRenderer } from "electron";
import type { BrowserWindowEvent } from "../src/bridge";

const { exposed } = vi.hoisted(() => ({
  exposed: { name: "", api: null as Record<string, unknown> | null },
}));

vi.mock("electron", () => ({
  contextBridge: {
    exposeInMainWorld: vi.fn((name: string, api: Record<string, unknown>) => {
      exposed.name = name;
      exposed.api = api;
    }),
  },
  ipcRenderer: {
    invoke: vi.fn(async () => ({ status: "ok", data: null })),
    on: vi.fn(),
    removeListener: vi.fn(),
  },
}));

import "../src/preload";

const members = [
  "agentSessions",
  "chatAlerts",
  "snapshots",
  "deviceRequest",
  "loginInTerminal",
  "providerLogin",
  "focusApp",
  "appInfo",
  "speak",
  "stopVoice",
  "onSpeaking",
  "harnessEndpoint",
  "openExternal",
  "pickFolder",
  "microphoneAccess",
  "onRecordingChanged",
  "notes",
  "legacyArchive",
  "revealPath",
  "revealProject",
  "shareText",
  "printPdf",
  "saveRecordingTranscript",
  "system",
  "loadSignInRecord",
  "saveSignInRecord",
  "deleteSignInRecord",
  "browserOpenUrl",
  "onBrowserEvent",
  "onLinked",
  "profileCloud",
  "screenAsk",
];

beforeEach(() => {
  vi.clearAllMocks();
  expect(exposed.name).toBe("arca");
  expect(exposed.api).not.toBeNull();
});

describe("the window.arca preload surface", () => {
  it("exposes only the named shell operations", () => {
    expect([...Object.keys(exposed.api!)].sort()).toEqual([...members].sort());
  });

  it("requests migration and recovery export without accepting a filesystem path", () => {
    const archive = exposed.api!.legacyArchive as import("../../desktop/src/data/legacyArchive").LegacyArchiveData;
    expect(Object.keys(archive).sort()).toEqual(["discard", "exportOriginal", "inspect", "listBackups", "migrate"]);
    void archive.inspect();
    void archive.listBackups();
    void archive.migrate("review");
    void archive.exportOriginal("archive");
    expect(vi.mocked(ipcRenderer.invoke).mock.calls).toEqual([
      ["arca:legacy-archive", "inspect"], ["arca:legacy-archive", "listBackups"], ["arca:legacy-archive", "migrate", "review"], ["arca:legacy-archive", "exportOriginal", "archive"],
    ]);
  });

  it("exposes source selection and text search, without a file reader", async () => {
    const reader = exposed.api!.agentSessions as NonNullable<import("../src/bridge").ArcaBridge["agentSessions"]>;
    expect(Object.keys(reader).sort()).toEqual(["configure", "search", "status"]);
    await reader.status();
    await reader.configure(["claude"]);
    await reader.search("design review");
    expect(vi.mocked(ipcRenderer.invoke).mock.calls).toEqual([
      ["arca:agent-sessions", "status"], ["arca:agent-sessions", "configure", ["claude"]],
      ["arca:agent-sessions", "search", "design review"],
    ]);
  });

  it("routes the local notes through one arca:notes channel", () => {
    const notes = exposed.api!.notes as Record<string, (...args: unknown[]) => unknown>;
    void notes.connect!("v1");
    void notes.read!("People/Ada.md");
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:notes", "connect", "v1");
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:notes", "read", "People/Ada.md");
  });

  it("routes the in-app provider sign-in through its own channels", () => {
    const login = exposed.api!.providerLogin as Record<string, (...args: unknown[]) => unknown>;
    void login.start!("codex"); void login.state!(); void login.cancel!(); void login.submitCode!("abc");
    const calls = vi.mocked(ipcRenderer.invoke).mock.calls;
    expect(calls).toEqual([["arca:provider-login:start", "codex", undefined], ["arca:provider-login:state"], ["arca:provider-login:cancel"], ["arca:provider-login:code", "abc"]]);
  });

  it("routes sign-out, the log folder, start at login and updates through the system channels", () => {
    const login = exposed.api!.providerLogin as Record<string, (...args: unknown[]) => unknown>;
    const system = exposed.api!.system as { openLogs(): unknown; loginItem(): unknown; setLoginItem(v: boolean): unknown; updates: Record<string, (...args: unknown[]) => unknown> };
    void login.signOut!("claudeAgent", "~/.claude-arca/work");
    void system.openLogs(); void system.loginItem(); void system.setLoginItem(true);
    void system.updates.status!(); void system.updates.check!(); void system.updates.setAuto!(false);
    expect(vi.mocked(ipcRenderer.invoke).mock.calls).toEqual([
      ["arca:provider-login:sign-out", "claudeAgent", "~/.claude-arca/work"],
      ["arca:system", "open-logs"], ["arca:system", "login-item"], ["arca:system", "set-login-item", true],
      ["arca:system", "updates"], ["arca:system", "check-updates"], ["arca:system", "set-auto-updates", false],
    ]);
  });

  it("prints a meeting PDF over its own channel", () => {
    void (exposed.api!.printPdf as (html: string) => Promise<unknown>)("<!doctype html><p>x</p>");
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:print-pdf", "<!doctype html><p>x</p>");
  });

  it("asks main to save a transcript without giving it a path", () => {
    const request = { format: "txt", title: "Review", text: "Me (00:00:00): Hello" };
    void (exposed.api!.saveRecordingTranscript as (value: typeof request) => Promise<unknown>)(request);
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:save-recording-transcript", request);
  });

  it("reports the sidebar's attention count over its own channel", () => {
    void (exposed.api!.chatAlerts as { setAttention(count: number): Promise<void> }).setAttention(3);
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:attention", 3);
  });

  it("drains a screen capture and an unavailable notice that main held before the renderer subscribed", async () => {
    const capture = { name: "Screen capture.png", bytes: new Uint8Array([1, 2]) };
    vi.mocked(ipcRenderer.invoke).mockImplementation(async (_channel: string, operation?: unknown) =>
      operation === "take-captured" ? capture : operation === "take-unavailable" ? true : null);
    const screenAsk = exposed.api!.screenAsk as {
      onCaptured(listener: (value: typeof capture) => void): () => void;
      onUnavailable(listener: () => void): () => void;
    };
    const captured = vi.fn();
    const unavailable = vi.fn();
    const stopCaptured = screenAsk.onCaptured(captured);
    const stopUnavailable = screenAsk.onUnavailable(unavailable);
    await vi.waitFor(() => expect(captured).toHaveBeenCalledExactlyOnceWith(capture));
    await vi.waitFor(() => expect(unavailable).toHaveBeenCalledOnce());
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:screen-ask", "take-captured");
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith("arca:screen-ask", "take-unavailable");
    stopCaptured(); stopUnavailable();
    vi.mocked(ipcRenderer.invoke).mockReset();
    vi.mocked(ipcRenderer.invoke).mockImplementation(async () => ({ status: "ok", data: null }));
  });

  it("routes browserOpenUrl through the arca:browser-open channel", () => {
    void (exposed.api!.browserOpenUrl as (url: string) => Promise<unknown>)("https://example.test/");
    expect(vi.mocked(ipcRenderer.invoke)).toHaveBeenCalledWith(
      "arca:browser-open",
      "https://example.test/",
    );
  });

  it("forwards browser events to the listener and unsubscribes on demand", () => {
    const listener = vi.fn();
    const stop = (exposed.api!.onBrowserEvent as (l: (event: BrowserWindowEvent) => void) => () => void)(
      listener,
    );
    expect(vi.mocked(ipcRenderer.on)).toHaveBeenCalledTimes(1);
    const [channel, forward] = vi.mocked(ipcRenderer.on).mock.calls[0]!;
    expect(channel).toBe("arca:browser-event");
    const payload: BrowserWindowEvent = { type: "opened", id: 3, url: "https://example.test/" };
    (forward as (event: unknown, payload: BrowserWindowEvent) => void)({ sender: null }, payload);
    expect(listener).toHaveBeenCalledExactlyOnceWith(payload);
    stop();
    expect(vi.mocked(ipcRenderer.removeListener)).toHaveBeenCalledWith("arca:browser-event", forward);
  });
});
