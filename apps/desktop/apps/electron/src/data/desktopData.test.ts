import { createServer } from "node:http";
import { once } from "node:events";
import { DaemonClient } from "./daemon";
import { describe, expect, it, vi } from "vitest";
import { electronDesktopData, electronRecordingData } from "./electronData";
import type { ElectronSignIn } from "./electronSignIn";
import type { SignInSnapshot } from "../../../desktop/src/data/contract";

const snapshot = (state: SignInSnapshot["state"]["status"]): SignInSnapshot => ({
  revision: 1,
  state: state === "linked"
    ? { status: "linked", identity: { userId: "u", organizationId: "o", email: "e@arca.test", name: null, plan: null, stats: null } }
    : { status: state } as SignInSnapshot["state"],
  error: null,
  relayGeneration: 5,
  relayConfigured: false,
  ownerGeneration: 7,
});

const signIn = (overrides: Partial<ElectronSignIn> = {}): ElectronSignIn => ({
  snapshot: () => snapshot("idle"),
  subscribe: () => () => undefined,
  start: async () => ({ status: "idle" }),
  checkAgain: async () => ({ status: "idle" }),
  cancel: () => ({ status: "idle" }),
  signOut: async () => ({ status: "idle" }),
  ownerGeneration: () => 7,
  relayGeneration: () => 5,
  ...overrides,
});

describe("electronDesktopData", () => {
  it("sends Git actions to the authenticated chat endpoint for the selected thread", async () => {
    const transport = vi.fn<typeof fetch>(async () => Response.json(null));
    const data = electronDesktopData({ client: new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }),
      signIn: signIn(), shell: { openExternal: async () => undefined }, clipboard: { writeText: async () => undefined } });
    await data.threadGit!("a/b");
    await data.runGit!("a/b", { kind: "push", branch: "fix" });
    await data.threadBranches!("a/b");
    await data.runGit!("a/b", { kind: "switchBranch", branch: "fix", name: "main" });
    await data.projectBranches!("p/1");
    const calls = transport.mock.calls;
    expect(calls.map(([url, init]) => [String(url), init?.method])).toEqual([
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/git", "GET"],
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/git", "POST"],
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/git/branches", "GET"],
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/git", "POST"],
      ["http://127.0.0.1:1234/v3/chat/projects/p%2F1/branches", "GET"],
    ]);
    expect(JSON.parse(String(calls[1]?.[1]?.body))).toEqual({ kind: "push", branch: "fix" });
    expect(JSON.parse(String(calls[3]?.[1]?.body))).toEqual({ kind: "switchBranch", branch: "fix", name: "main" });
  });

  it("sends thread rename, pin, archive, archived list and message search to the chat endpoint", async () => {
    const transport = vi.fn<typeof fetch>(async () => Response.json([]));
    const data = electronDesktopData({ client: new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }),
      signIn: signIn(), shell: { openExternal: async () => undefined }, clipboard: { writeText: async () => undefined } });
    await data.manageChatThread!("a/b", { action: "rename", title: "Ship" });
    await data.manageChatThread!("a/b", { action: "pin" });
    await data.manageChatThread!("a/b", { action: "archive" });
    await data.listArchivedChatThreads!();
    await data.searchChatThreads!("release & notes");
    await data.deleteChatThread("a/b");
    const calls = transport.mock.calls;
    expect(calls.map(([url, init]) => [String(url), init?.method, init?.body ? JSON.parse(String(init.body)) : undefined])).toEqual([
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/manage", "POST", { action: "rename", title: "Ship" }],
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/manage", "POST", { action: "pin" }],
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/manage", "POST", { action: "archive" }],
      ["http://127.0.0.1:1234/v3/chat/archived", "GET", undefined],
      ["http://127.0.0.1:1234/v3/chat/search?q=release%20%26%20notes", "GET", undefined],
      ["http://127.0.0.1:1234/v3/chat/threads/a%2Fb/delete", "POST", {}],
    ]);
  });

  it("hands the main chat over and starts a split by the kind of work, without a model", async () => {
    const transport = vi.fn<typeof fetch>(async () => Response.json({ threadId: "main" }));
    const data = electronDesktopData({ client: new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }),
      signIn: signIn(), shell: { openExternal: async () => undefined }, clipboard: { writeText: async () => undefined } });
    expect(await data.claimMainChat!(null)).toEqual({ threadId: "main" });
    const pick = { provider: "claude", model: "claude-opus-5-5", allowMetered: true };
    await data.pickMainModel!(pick);
    const split = { id: "split-1", mainThreadId: "main", title: "Ship", tasks: [{ title: "Form", task: "Redo it", projectId: "p", kind: "ui" as const, after: [] }] };
    await data.startCaptainSplit!(split);
    expect(transport.mock.calls.map(([url, init]) => [String(url), init?.method, JSON.parse(String(init?.body))])).toEqual([
      ["http://127.0.0.1:1234/v3/chat/main", "POST", { threadId: null }],
      ["http://127.0.0.1:1234/v3/chat/main/model", "POST", pick],
      ["http://127.0.0.1:1234/v3/chat/captain/runs", "POST", split],
    ]);
  });

  it("delegates the sign-in commands to the controller", async () => {
    const start = vi.fn(async () => ({ status: "waiting" as const }));
    const signOut = vi.fn(async () => ({ status: "idle" as const }));
    const listeners: ((snapshot: SignInSnapshot) => void)[] = [];
    const data = electronDesktopData({
      signIn: signIn({
        start,
        signOut,
        subscribe: (listener) => {
          listeners.push(listener);
          return () => listeners.splice(listeners.indexOf(listener), 1);
        },
      }),
      shell: { openExternal: async () => undefined },
      clipboard: { writeText: async () => undefined },
    });
    await data.signInState();
    await data.startSignIn();
    await data.signOut();
    expect(start).toHaveBeenCalledExactlyOnceWith();
    expect(signOut).toHaveBeenCalledExactlyOnceWith();
    const unsubscribe = await data.subscribeSignIn(() => undefined);
    expect(listeners).toHaveLength(1);
    unsubscribe();
    expect(listeners).toHaveLength(0);
  });

  it("streams cumulative replies as deltas over HTTP and returns the persisted result", async () => {
    const server = createServer((_request, response) => {
      response.writeHead(200, { "content-type": "text/event-stream" });
      for (const [event, markdown] of [["reply", "Ar"], ["reply", "Arca"], ["done", "Arca"]]) {
        response.write(`event: ${event}\ndata: ${JSON.stringify({ id: "a", role: "assistant", markdown, createdAt: "2026-01-01" })}\n\n`);
      }
      response.end();
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    try {
      const address = server.address();
      if (!address || typeof address === "string") throw new Error("missing port");
      const data = electronDesktopData({
        client: new DaemonClient({ baseUrl: `http://127.0.0.1:${address.port}` }),
        signIn: signIn(),
        shell: { openExternal: async () => undefined },
        clipboard: { writeText: async () => undefined },
      });
      const deltas: string[] = [];
      const reply = await data.sendChatMessage("thread", "Hi", delta => deltas.push(delta));
      expect(deltas).toEqual(["Ar", "ca"]);
      expect(reply.markdown).toBe("Arca");
    } finally {
      await new Promise<void>(resolve => server.close(() => resolve()));
    }
  });

  it("streams full reply updates by id before the terminal frame", async () => {
    const encoder = new TextEncoder();
    let stream!: ReadableStreamDefaultController<Uint8Array>;
    const body = new ReadableStream<Uint8Array>({ start: controller => { stream = controller; } });
    const transport = vi.fn<typeof fetch>(async () => new Response(body, { headers: { "content-type": "text/event-stream" } }));
    const data = electronDesktopData({ client: new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }),
      signIn: signIn(), shell: { openExternal: async () => undefined }, clipboard: { writeText: async () => undefined } });
    const onReply = vi.fn();
    const onDelta = vi.fn();
    const settled = vi.fn();
    const turn = data.sendChatMessage("thread", "Hi", onDelta, { provider: "codex" }, undefined, undefined,
      "user", undefined, onReply).then(settled);
    function frame(event: "reply" | "done", id: string, markdown: string) {
      const message = { id, markdown, role: "assistant", createdAt: "2026-01-01", runId: "run" };
      stream.enqueue(encoder.encode(`event: ${event}\ndata: ${JSON.stringify(message)}\n\n`));
      return message;
    }
    const start = frame("reply", "progress-1", "Reading the repo");
    const revision = frame("reply", "progress-1", "I found the config");
    const next = frame("reply", "progress-2", "Running the tests");
    try {
      await vi.waitFor(() => expect(onReply.mock.calls).toEqual([[start], [revision], [next]]));
      expect(onDelta).not.toHaveBeenCalled();
      expect(settled).not.toHaveBeenCalled();
      expect(transport).toHaveBeenCalledTimes(1);
    } finally {
      const done = frame("done", "answer", "Tests passed");
      stream.close();
      await turn;
      expect(settled).toHaveBeenCalledExactlyOnceWith(done);
    }
    expect(onReply).toHaveBeenLastCalledWith(expect.objectContaining({ id: "answer", markdown: "Tests passed" }));
  });

  it("uploads each attachment's bytes, then names them on the message and follow-up", async () => {
    const calls: { url: string; type: string | null; body: unknown }[] = [];
    const transport = vi.fn<typeof fetch>(async (url, init) => {
      const path = String(url);
      const body = init?.body;
      calls.push({ url: path, type: new Headers(init?.headers).get("content-type"),
        body: body instanceof Blob ? new Uint8Array(await body.arrayBuffer()) : JSON.parse(String(body ?? "null")) });
      if (path.includes("/v3/chat/attachments")) {
        const q = new URL(path).searchParams;
        return Response.json({ id: "pending-" + q.get("name"), type: q.get("type"), name: q.get("name"), mimeType: q.get("mimeType"), sizeBytes: 3 });
      }
      return Response.json(null);
    });
    const data = electronDesktopData({ client: new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }), baseUrl: "http://127.0.0.1:9",
      signIn: signIn(), shell: { openExternal: async () => undefined }, clipboard: { writeText: async () => undefined } });
    const file = new Blob([new Uint8Array([1, 2, 3])], { type: "image/png" });
    await data.sendFollowUp!("t", "", { type: "queue_after_active" }, undefined, [{ type: "image", name: "Screenshot 1.png", mimeType: "image/png", file }]);
    expect(calls.map(c => [c.url, c.type])).toEqual([
      ["http://127.0.0.1:1234/v3/chat/attachments?type=image&name=Screenshot+1.png&mimeType=image%2Fpng", "application/octet-stream"],
      ["http://127.0.0.1:1234/v3/chat/threads/t/messages", "application/json"],
    ]);
    expect(calls[0]!.body).toEqual(new Uint8Array([1, 2, 3]));
    expect(calls[1]!.body).toMatchObject({ text: "", dispatchMode: { type: "queue_after_active" },
      attachments: [{ id: "pending-Screenshot 1.png", type: "image", name: "Screenshot 1.png", mimeType: "image/png", sizeBytes: 3 }] });
    // Without files the message body carries an empty list, as before.
    await data.sendFollowUp!("t", "hi", { type: "queue_after_active" });
    expect(calls.at(-1)!.body).toMatchObject({ text: "hi", attachments: [] });
    // A retried follow-up goes out under the id of its first submit, so the daemon never queues it twice.
    const id = "11111111-1111-4111-8111-111111111111";
    await data.sendFollowUp!("t", "again", { type: "queue_after_active" }, undefined, undefined, id);
    await data.sendFollowUp!("t", "again", { type: "queue_after_active" }, undefined, undefined, id);
    expect(calls.slice(-2).map(c => (c.body as { messageId: string }).messageId)).toEqual([id, id]);
    expect(data.attachmentUrl!("t", "t-1")).toBe("http://127.0.0.1:9/v3/chat/threads/t/attachments/t-1");
  });

  it("asks the daemon for composer files and commands in the open thread, else the chosen project", async () => {
    const urls: string[] = [];
    const transport = vi.fn<typeof fetch>(async (url) => { urls.push(String(url)); return Response.json({ entries: [], truncated: false }); });
    const data = electronDesktopData({ client: new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }),
      signIn: signIn(), shell: { openExternal: async () => undefined }, clipboard: { writeText: async () => undefined } });
    await data.composerFiles!({ threadId: "t", projectId: "ignored", provider: "codex" }, "src/a b");
    await data.composerFiles!({ projectId: "p" }, "");
    await data.composerCommands!({ threadId: null, projectId: null, provider: "claude" });
    expect(urls).toEqual([
      "http://127.0.0.1:1234/v3/chat/composer/files?threadId=t&provider=codex&query=src%2Fa+b",
      "http://127.0.0.1:1234/v3/chat/composer/files?projectId=p&query=",
      "http://127.0.0.1:1234/v3/chat/composer/commands?provider=claude",
    ]);
  });

  it("keeps chat threads empty like the native implementation", async () => {
    const data = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal: async () => undefined },
      clipboard: { writeText: async () => undefined },
    });
    await expect(data.listChatThreads()).resolves.toEqual([]);
  });

  it.each([
    (data: ReturnType<typeof electronDesktopData>) => data.restoreRelay(5),
    (data: ReturnType<typeof electronDesktopData>) => data.startRelayAuthorization(5),
    (data: ReturnType<typeof electronDesktopData>) => data.pollRelayAuthorization(5),
    (data: ReturnType<typeof electronDesktopData>) => data.cancelRelayAuthorization(5),
    (data: ReturnType<typeof electronDesktopData>) => data.listRepositories(),
    (data: ReturnType<typeof electronDesktopData>) => data.confirmRepository(5, "login", "owner/repo"),
    (data: ReturnType<typeof electronDesktopData>) => data.disconnectRelay(5),
  ])("refuses relay commands with notConfigured %#", async (action) => {
    const data = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal: async () => undefined },
      clipboard: { writeText: async () => undefined },
    });
    await expect(action(data)).rejects.toEqual({ kind: "notConfigured" });
  });

  it("reports meetings offline under the relay generation", async () => {
    const data = electronDesktopData({
      signIn: signIn({ relayGeneration: () => 5 }),
      shell: { openExternal: async () => undefined },
      clipboard: { writeText: async () => undefined },
    });
    await expect(data.listMeetings()).resolves.toEqual({
      generation: 5,
      value: { kind: "offline", meetings: null },
    });
    await expect(data.readMeeting("uid-1")).resolves.toEqual({
      generation: 5,
      value: { kind: "offline" },
    });
  });

  it("copies code through the clipboard port", async () => {
    const writeText = vi.fn(async () => undefined);
    const data = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal: async () => undefined },
      clipboard: { writeText },
    });
    await data.copyMarkdownCode("const a = 1;");
    expect(writeText).toHaveBeenCalledExactlyOnceWith("const a = 1;");
    const failing = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal: async () => undefined },
      clipboard: { writeText: async () => { throw new Error("denied"); } },
    });
    await expect(failing.copyMarkdownCode("x")).rejects.toEqual({ kind: "clipboardUnavailable" });
  });

  it.each([
    "javascript:alert(1)",
    "file:///tmp/test",
    "data:text/plain,hello",
    "//example.test",
    " https://example.test",
    "https:/example.test",
    "https:///example.test",
    "https://user@example.test",
    "https://bad_host.test",
    "https://example..test",
    "https://example.test/%%%",
    "mailto:name@example.test?subject=Notes",
    "mailto:name@localhost",
    "mailto:.name@example.test",
  ])("refuses the unsafe destination %s", async (destination) => {
    const openExternal = vi.fn(async () => undefined);
    const data = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal },
      clipboard: { writeText: async () => undefined },
    });
    await expect(data.openMarkdownLink(destination)).rejects.toEqual({ kind: "invalidLink" });
    expect(openExternal).not.toHaveBeenCalled();
  });

  it.each([
    "https://example.test/a%20b?q=%25#part",
    "http://127.0.0.1:8000/",
    "https://arca-the-zone-bio.vercel.app/api/arca/auth/google?flow=device&device=d1.a.b",
    "mailto:person+notes@example.test",
  ])("opens the safe destination %s through the shell", async (destination) => {
    const openExternal = vi.fn(async () => undefined);
    const data = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal },
      clipboard: { writeText: async () => undefined },
    });
    await data.openMarkdownLink(destination);
    expect(openExternal).toHaveBeenCalledExactlyOnceWith(destination);
  });

  it("reports a failed shell open", async () => {
    const data = electronDesktopData({
      signIn: signIn(),
      shell: { openExternal: async () => { throw new Error("no shell"); } },
      clipboard: { writeText: async () => undefined },
    });
    await expect(data.openMarkdownLink("https://example.test")).rejects
      .toEqual({ kind: "openExternalLink" });
  });
});

describe("electronRecordingData", () => {
  it("refuses every command as not implemented", async () => {
    await expect(electronRecordingData.status()).rejects.toThrow(/not implemented.*recording\.status/);
    await expect(electronRecordingData.start(true)).rejects.toThrow(/not implemented/);
    await expect(electronRecordingData.pause()).rejects.toThrow(/not implemented/);
    await expect(electronRecordingData.resume()).rejects.toThrow(/not implemented/);
    await expect(electronRecordingData.stop()).rejects.toThrow(/not implemented/);
    await expect(electronRecordingData.recover()).rejects.toThrow(/not implemented/);
    const unsubscribe = await electronRecordingData.subscribe(() => {
      throw new Error("the recorder must never deliver state in this build");
    });
    expect(() => unsubscribe()).not.toThrow();
  });
});

describe("the cloud profile", () => {
  const saved = { displayName: "Junho", headline: "Founder", company: "Arca Labs", avatarUrl: "", companyUrl: null, sources: [] };
  const empty = { displayName: "", headline: "", company: "", avatarUrl: "", companyUrl: null, sources: [] };
  type ProfileCloudOption = Parameters<typeof electronDesktopData>[0]["profileCloud"];
  const data = (profileCloud?: ProfileCloudOption) => electronDesktopData({
    signIn: signIn(),
    shell: { openExternal: async () => undefined },
    clipboard: { writeText: async () => undefined },
    cloudOrigin: "https://arca.test",
    ...(profileCloud ? { profileCloud } : {}),
  });

  it("reads the saved row through the main-process client and fills absent fields", async () => {
    const profileCloud = vi.fn(async () => ({ kind: "ok" as const, status: 200, body: JSON.stringify({ profile: { displayName: "Junho", headline: "Founder", company: "Arca Labs" } }) }));
    const cloud = data(profileCloud);
    expect(await cloud.cloudProfile()).toEqual(saved);
    expect(profileCloud).toHaveBeenCalledWith("read", "https://arca.test");
  });

  it("maps null rows, server statuses, oversized replies and bad payloads to typed failures", async () => {
    const ok = (status: number, body: string) => vi.fn(async () => ({ kind: "ok" as const, status, body }));
    expect(await data(ok(200, JSON.stringify({ profile: null }))).cloudProfile()).toEqual(empty);
    await expect(data(ok(503, "")).cloudProfile()).rejects.toEqual({ kind: "cloud", error: { kind: "server", endpoint: "profile", status: 503 } });
    await expect(data(ok(200, "not json")).cloudProfile()).rejects.toEqual({ kind: "cloud", error: { kind: "invalidResponse", endpoint: "profile" } });
    // A sources field the cloud did not send reads as empty, like the Rust client's defaults.
    expect(await data(ok(200, JSON.stringify({ profile: { sources: "none" } }))).cloudProfile()).toEqual(empty);
    const notLinked = vi.fn(async () => ({ kind: "notLinked" as const }));
    await expect(data(notLinked).cloudProfile()).rejects.toEqual({ kind: "notLinked" });
    const tooLarge = vi.fn(async () => ({ kind: "tooLarge" as const }));
    await expect(data(tooLarge).cloudProfile()).rejects.toEqual({ kind: "cloud", error: { kind: "invalidResponse", endpoint: "profile" } });
  });

  it("saves the edited row and returns the row the server confirmed", async () => {
    const profileCloud = vi.fn(async () => ({ kind: "ok" as const, status: 200, body: JSON.stringify({ profile: { displayName: "Junho Yeo", headline: "", company: "Arca Labs" } }) }));
    const cloud = data(profileCloud);
    const confirmed = await cloud.saveCloudProfile!(saved);
    // The confirmed row is exactly what the server answered, headline normalized.
    expect(confirmed).toEqual({ ...saved, displayName: "Junho Yeo", headline: "" });
    expect(profileCloud).toHaveBeenCalledWith("save", "https://arca.test", saved);
  });

  it("stays not configured without the main-process client", async () => {
    const cloud = data();
    await expect(cloud.cloudProfile()).rejects.toEqual({ kind: "notConfigured" });
    expect(cloud.saveCloudProfile).toBeUndefined();
  });
});
