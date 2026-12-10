import { createServer, type IncomingMessage, type Server } from "node:http";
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
  harnessEndpoint: vi.fn(async () => ({ baseUrl: "http://127.0.0.1:45121" })),
  openExternal: vi.fn(async () => undefined),
  loadSignInRecord: vi.fn(async () => null),
  saveSignInRecord: vi.fn(async () => undefined),
  deleteSignInRecord: vi.fn(async () => undefined),
});

// One-shot capture server: records the headers of the first request, then
// answers 503 so callers treat it as an unreachable daemon.
async function startCaptureServer(
  onHeaders: (headers: IncomingMessage["headers"]) => void,
): Promise<{ port: number; close(): Promise<void> }> {
  const server: Server = createServer((request, response) => {
    onHeaders(request.headers);
    response.writeHead(503, { "content-type": "application/json" });
    response.end(JSON.stringify({ code: "unavailable", message: "" }));
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      server.off("error", reject);
      resolve();
    });
  });
  const port = (server.address() as { port: number }).port;
  return {
    port,
    close: () =>
      new Promise<void>((resolve) => {
        server.close(() => resolve());
      }),
  };
}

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

  // Runs before any test that fills the process-wide memo: without the
  // preload bridge nothing has been built yet, and the sync accessors say so.
  it("throws without the preload bridge inside Electron", async () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 Electron/33.0" });
    expect(isElectronRuntime()).toBe(true);
    await expect(createElectronRuntime()).rejects.toThrow(/window\.arca bridge/);
    expect(() => selectDesktopData()).toThrow(/has not completed/);
  });

  it("builds the electron stack from the preload bridge", async () => {
    const server = createServer((request, response) => {
      expect(request.url).toBe("/v3/chat/threads");
      response.writeHead(200, { "content-type": "application/json" }).end("[]");
    });
    await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
    const port = (server.address() as { port: number }).port;
    const fakeBridge = bridge();
    fakeBridge.harnessEndpoint.mockResolvedValue({ baseUrl: `http://127.0.0.1:${port}` });
    const runtime = await createElectronRuntime(fakeBridge);
    expect(fakeBridge.harnessEndpoint).toHaveBeenCalledTimes(1);
    expect(runtime.data.listChatThreads).toBeTypeOf("function");
    expect(runtime.harness.subscribe).toBeTypeOf("function");
    try {
      await expect(runtime.data.listChatThreads()).resolves.toEqual([]);
    } finally {
      await new Promise<void>(resolve => server.close(() => resolve()));
    }
    await expect(runtime.data.listMeetings()).resolves.toEqual({
      generation: 0,
      value: { kind: "offline", meetings: null },
    });
    // The shell's restore pass reads the stored record exactly once.
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(fakeBridge.loadSignInRecord).toHaveBeenCalledTimes(1);
    runtime.dispose();
  });

  it("sends no Authorization header and no server-proof challenge: the proxy is the auth boundary", async () => {
    let seen: IncomingMessage["headers"] | null = null;
    const server = await startCaptureServer((headers) => {
      seen = headers;
    });
    try {
      const runtime = await createElectronRuntime({
        ...bridge(),
        harnessEndpoint: async () => ({ baseUrl: `http://127.0.0.1:${server.port}` }),
      });
      // listRuns goes to the wire regardless of the sign-in state (listMeetings
      // answers offline without a request while signed out).
      await runtime.harness.listRuns().catch(() => undefined);
      expect(seen).not.toBeNull();
      expect(seen!.authorization).toBeUndefined();
    } finally {
      await server.close();
    }
  });

  it("refuses to build when the shell reports no proxy endpoint", async () => {
    await expect(
      createElectronRuntime({ ...bridge(), harnessEndpoint: async () => null }),
    ).rejects.toThrow(/harness proxy endpoint/);
  });

  it("createElectronData returns the DesktopData face", async () => {
    const data = await createElectronData(bridge());
    expect(data.signInState).toBeTypeOf("function");
    expect(data.startSignIn).toBeTypeOf("function");
    expect(data.copyMarkdownCode).toBeTypeOf("function");
  });

  it.each(["private only", "both"])("uses the private project skill routes with %s", async (mode) => {
    const privateUrl = "http://127.0.0.1:45202";
    const configuredUrl = "http://127.0.0.1:45201";
    const requests: unknown[] = [];
    vi.stubGlobal("fetch", vi.fn<typeof fetch>(async (url, init) => {
      requests.push({ url: String(url), method: init?.method, body: init?.body ? JSON.parse(String(init.body)) : null });
      return Response.json({ skills: [] });
    }));
    const runtime = await createElectronRuntime({
      ...bridge(),
      harnessEndpoint: async () => mode === "private only"
        ? { baseUrl: privateUrl, chatBaseUrl: privateUrl, chatOnly: true }
        : { baseUrl: configuredUrl, chatBaseUrl: privateUrl },
    });
    try {
      expect(runtime.data.agentSkillLinks).toBeDefined();
      await expect(runtime.data.agentSkillLinks!.preview("p 1")).resolves.toEqual({ skills: [] });
      await expect(runtime.data.agentSkillLinks!.link("p 1", "review")).resolves.toEqual({ skills: [] });
      expect(requests).toEqual([
        { method: "GET", url: `${privateUrl}/v3/chat/skill-links?projectId=p+1`, body: null },
        { method: "POST", url: `${privateUrl}/v3/chat/skill-links?projectId=p+1`, body: { name: "review" } },
      ]);
    } finally { runtime.dispose(); }
  });

  it("omits the Agent Skills capability from a configured-only host without probing", async () => {
    const fetcher = vi.fn();
    vi.stubGlobal("fetch", fetcher);
    const runtime = await createElectronRuntime(bridge());
    try {
      expect(runtime.data.agentSkillLinks).toBeUndefined();
      expect(fetcher).not.toHaveBeenCalled();
    } finally { runtime.dispose(); }
  });

  const notesBridge = () => ({
    snapshot: vi.fn(async () => ({ vault: null, detected: [], notes: [], truncated: false })),
    connect: vi.fn(async () => ({ vault: null, detected: [], notes: [], truncated: false })),
    disconnect: vi.fn(async () => ({ vault: null, detected: [], notes: [], truncated: false })),
    search: vi.fn(async () => []),
    read: vi.fn(async () => ({ path: "x", markdown: "", mtimeMs: 0 })),
    saveHighlight: vi.fn(async () => undefined),
    forgetWriting: vi.fn(async () => ({ forgotten: true as const, revision: 9 })),
  });

  it("writes the highlight mirror on acceptance and never on a deduplicated replay", async () => {
    const receipts: object[] = [
      { gestureId: "g1", acceptedSeq: 4, status: "accepted", memoryRef: "claim-1" },
      { gestureId: "g1", acceptedSeq: 4, status: "deduplicated", memoryRef: "claim-1" },
    ];
    vi.stubGlobal("fetch", vi.fn<typeof fetch>(async (_url, init) => {
      void init;
      return Response.json(receipts.shift() ?? { gestureId: "g1", acceptedSeq: 4, status: "deduplicated" });
    }));
    const notes = notesBridge();
    const runtime = await createElectronRuntime({
      ...bridge(),
      notes,
      harnessEndpoint: async () => ({ baseUrl: "http://127.0.0.1:45203", chatBaseUrl: "http://127.0.0.1:45203", chatOnly: true }),
    });
    try {
      const request = {
        kind: "highlight", commandId: "cmd-1", collectionId: "chat", action: "remember",
        target: { threadId: "t1", messageId: "m1", sourceRevision: "r1", startByte: 0, endByte: 4, quote: "haène" },
      } as const;
      await runtime.data.dispatchGesture!(request);
      await runtime.data.dispatchGesture!(request);
      expect(notes.saveHighlight).toHaveBeenCalledTimes(1);
      expect(notes.saveHighlight).toHaveBeenCalledWith("claim-1", "haène");
      // The host-side authorized forget rides the private endpoint only.
      expect(runtime.data.forgetWriting).toBeTypeOf("function");
      await runtime.data.forgetWriting!("claim-1", 7);
      expect(notes.forgetWriting).toHaveBeenCalledWith("claim-1", 7);
    } finally { runtime.dispose(); vi.unstubAllGlobals(); }
  });

  it("omits the forget capability from a configured-only host without probing", async () => {
    const fetcher = vi.fn();
    vi.stubGlobal("fetch", fetcher);
    const notes = { ...notesBridge(), forgetWriting: vi.fn(async () => ({ forgotten: true as const, revision: 1 })) };
    const runtime = await createElectronRuntime({
      ...bridge(),
      notes,
      harnessEndpoint: async () => ({ baseUrl: "http://127.0.0.1:45204" }),
    });
    try {
      expect(runtime.data.forgetWriting).toBeUndefined();
      expect(notes.forgetWriting).not.toHaveBeenCalled();
      expect(fetcher).not.toHaveBeenCalled();
    } finally { runtime.dispose(); vi.unstubAllGlobals(); }
  });

  it("keeps the electron marker out of the tauri path", () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 (Macintosh) Chrome/130 Safari/537" });
    expect(isElectronRuntime()).toBe(false);
    expect(DEFAULT_ARCA_ORIGIN).toContain("https://");
  });
});

it("chunks terminal input at UTF-8 boundaries, preserves order and stops after exit", async () => {
  const writes: string[] = [];
  let sessionStream!: ReadableStreamDefaultController<Uint8Array>;
  const stream = new ReadableStream<Uint8Array>({ start(controller) { sessionStream = controller; } });
  const fetcher = vi.spyOn(globalThis, "fetch").mockImplementation(async (url, init) => {
    if (String(url).includes("/stream?")) return new Response(stream);
    if (String(url).endsWith("/write")) writes.push(JSON.parse(String(init?.body)).data);
    return Response.json(null);
  });
  try {
    const data = await createElectronData(bridge());
    const ended = vi.fn();
    const terminal = data.openTerminal!("thread", { cols: 80, rows: 24 }, () => {}, ended);
    const text = "a".repeat(65535) + "🌱한";
    terminal.write(text);
    terminal.write("last");
    await vi.waitFor(() => expect(writes.join("")).toBe(text + "last"));
    expect(writes.every((part) => Buffer.byteLength(part) <= 65536)).toBe(true);
    sessionStream.enqueue(new TextEncoder().encode('event: terminal\ndata: {"type":"exited"}\n\n'));
    await vi.waitFor(() => expect(ended).toHaveBeenCalledWith("exit"));
    terminal.write("after exit");
    await new Promise((resolve) => setImmediate(resolve));
    expect(writes.join("")).toBe(text + "last");
    terminal.close();
  } finally { sessionStream.close(); fetcher.mockRestore(); }
});
