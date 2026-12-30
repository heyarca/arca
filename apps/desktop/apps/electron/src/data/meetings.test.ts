import { expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { localCapture, localMeetings, meetingContext } from "./meetings";

it("shares the idle status poll and switches cadence as soon as recording starts", async () => {
  vi.useFakeTimers();
  try {
    let recording = false;
    const request = vi.fn(async (url: RequestInfo | URL) => {
      if (String(url).endsWith("/start")) recording = true;
      return Response.json({
        phase: recording ? "recording" : "idle", elapsedMs: 0, sessionId: null, recoverable: false,
      });
    });
    const capture = localCapture(new DaemonClient({ baseUrl: "http://localhost", fetch: request }), () => 0);
    const first = vi.fn(), second = vi.fn();
    const leave = await capture.subscribe(first);
    const stop = await capture.subscribe(second);
    await vi.advanceTimersByTimeAsync(4000);
    expect(request).toHaveBeenCalledTimes(1);
    expect(first).toHaveBeenCalledOnce();
    expect(second).toHaveBeenCalledOnce();
    leave();
    await capture.start(false);
    await vi.advanceTimersByTimeAsync(800);
    expect(request).toHaveBeenCalledTimes(3);
    expect(first).toHaveBeenCalledOnce();
    // "Starting" shows at once, before the daemon has an answer.
    expect(second.mock.calls.map(([state]) => state.phase)).toEqual(["idle", "starting", "recording", "recording"]);
    stop();
    await vi.advanceTimersByTimeAsync(4000);
    expect(request).toHaveBeenCalledTimes(3);
  } finally {
    vi.useRealTimers();
  }
});

it("asks for the microphone before the daemon records and never starts without it", async () => {
  const request = vi.fn<typeof fetch>(async (url) =>
    Response.json({ phase: String(url).endsWith("/start") ? "recording" : "idle", elapsedMs: 0, sessionId: null, recoverable: false }));
  const starts = () => request.mock.calls.filter(([url]) => String(url).endsWith("/start")).length;
  const client = new DaemonClient({ baseUrl: "http://localhost", fetch: request });
  const denied = localCapture(client, () => 0, async () => false);
  await expect(denied.start(false)).rejects.toEqual({ kind: "microphoneDenied" });
  expect(starts()).toBe(0);
  const allowed = localCapture(client, () => 0, async () => true);
  await expect(allowed.start(false)).resolves.toMatchObject({ phase: "recording" });
  expect(starts()).toBe(1);
});

it("serves meeting snapshots through the proxy address and deletes them with the meeting's route", async () => {
  const request = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async () => Response.json({ deleted: true }));
  const meetings = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request }), "http://127.0.0.1:9/p");
  expect(meetings.snapshotUrl!("0f8fad5b-d9cb-469f-a165-70867728950e", 65000.7))
    .toBe("http://127.0.0.1:9/p/v3/meetings/0f8fad5b-d9cb-469f-a165-70867728950e/snapshots/65000");
  await meetings.deleteSnapshots!("0f8fad5b-d9cb-469f-a165-70867728950e");
  expect(String(request.mock.calls[0]![0])).toBe("http://127.0.0.1:9/p/v3/meetings/0f8fad5b-d9cb-469f-a165-70867728950e/snapshots/delete");
  expect(request.mock.calls[0]![1]!.method).toBe("POST");
  // Without a proxy address there is nothing to load the images from: no gallery.
  expect(localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request })).snapshotUrl).toBeUndefined();
});


it("returns a local WAV URL only when listening metadata is available", async () => {
  const base = "http://127.0.0.1:9/p";
  const id = "0f8fad5b-d9cb-469f-a165-70867728950e";
  const envelope = { durationSeconds: 12.5, channelRangesSeconds: { mic: [{ start: 0, end: 12.5 }] }, peaks: [0, 0.1] };
  const request = vi.fn<typeof fetch>()
    .mockResolvedValueOnce(Response.json(envelope))
    .mockResolvedValueOnce(Response.json(null));
  const client = new DaemonClient({ baseUrl: base, fetch: request });
  const audio = localMeetings(client, base).getAudio!;
  const { signal } = new AbortController();
  await expect(audio(id, signal)).resolves.toEqual({ ...envelope, url: `${base}/v3/meetings/${id}/audio.wav` });
  expect(request).toHaveBeenCalledWith(`${base}/v3/meetings/${id}/audio`, expect.objectContaining({ signal }));
  await expect(audio(id)).resolves.toBeNull();
  expect(localMeetings(client).getAudio).toBeUndefined();
});

it("reads a meeting conversation without dispatching and uses separate explicit mutation paths", async () => {
  const fetch = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async (url) =>
    Response.json(String(url).endsWith("/resummarize") ? true : { turns: [] }));
  const api = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch }));
  const id = "synthetic-id";
  await api.conversation!.read(id);
  const body = { id: "0f8fad5b-d9cb-469f-a165-70867728950e", after: null, question: "A synthetic question" };
  await api.conversation!.ask(id, body);
  await expect(api.resummarize!(id, { expectedRevision: "prior-revision", expectedNoteModel: null })).resolves.toBe(true);
  expect(fetch.mock.calls.map(([url, init]) => [new URL(String(url)).pathname, init?.method, init?.body])).toEqual([
    ["/p/v3/meetings/synthetic-id/conversation", "GET", undefined],
    ["/p/v3/meetings/synthetic-id/conversation", "POST", JSON.stringify(body)],
    ["/p/v3/meetings/synthetic-id/resummarize", "POST", JSON.stringify({ expectedRevision: "prior-revision", expectedNoteModel: null })],
  ]);
});

it("keeps the exact note model and grants usage billing only in the explicit settings POST", async () => {
  const fetch = vi.fn<typeof globalThis.fetch>()
    .mockResolvedValueOnce(Response.json(null))
    .mockResolvedValueOnce(Response.json({ provider: "codex", model: "gpt" }))
    .mockResolvedValueOnce(Response.json({ provider: "local-codex", model: "gpt", allowMetered: true }))
    .mockResolvedValueOnce(Response.json("synthetic-id"))
    .mockResolvedValueOnce(Response.json(null))
    .mockResolvedValueOnce(Response.json(null));
  const api = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch }));
  const subscription = { provider: "codex", model: "gpt" };
  const metered = { provider: "local-codex", model: "gpt", allowMetered: true } as const;
  const retry = { expectedRevision: "prior-revision", expectedNoteModel: metered };
  await expect(api.model!()).resolves.toBeNull();
  await expect(api.setModel!(subscription)).resolves.toEqual(subscription);
  await expect(api.setModel!(metered)).resolves.toEqual(metered);
  await expect(api.retry("synthetic-id", retry)).resolves.toBe("synthetic-id");
  await expect(api.setModel!(null)).resolves.toBeNull();
  await expect(api.model!()).resolves.toBeNull();
  expect(fetch.mock.calls.map(([url, init]) => [new URL(String(url)).pathname, init?.method, init?.body])).toEqual([
    ["/p/v3/meetings/model", "GET", undefined],
    ["/p/v3/meetings/model", "POST", JSON.stringify(subscription)],
    ["/p/v3/meetings/model", "POST", JSON.stringify(metered)],
    ["/p/v3/meetings/synthetic-id/retry", "POST", JSON.stringify(retry)],
    ["/p/v3/meetings/model", "POST", "null"],
    ["/p/v3/meetings/model", "GET", undefined],
  ]);
});

it("keeps paired iPhone management and one-time transfers off the general meeting sync route", async () => {
  const request = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async () => Response.json({}));
  const transfer = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request })).deviceTransfer!;
  await transfer.list();
  await transfer.start("Test iPhone");
  await transfer.revoke("old-device");
  await transfer.allowOnce({ meeting: "synthetic", id: "paired-device", kind: "draftSync" });
  expect(request.mock.calls.map(([url, init]) => [new URL(String(url)).pathname, init?.method, init?.body])).toEqual([
    ["/p/v3/meetings/devices", "GET", undefined],
    ["/p/v3/meetings/devices", "POST", JSON.stringify({ op: "start", label: "Test iPhone" })],
    ["/p/v3/meetings/devices", "POST", JSON.stringify({ op: "revoke", id: "old-device" })],
    ["/p/v3/meetings/devices/once", "POST", JSON.stringify({ meeting: "synthetic", id: "paired-device", kind: "draftSync" })],
  ]);
});

it("routes note corrections, roster corrections and due edits to their own endpoints", async () => {
  const request = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async () =>
    Response.json({ revision: "rev2", changed: true, seq: 8, status: "open", dueAt: null, dueLocalDate: "2026-12-18", dueTimezone: "UTC" }));
  const api = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request }));
  await api.correctNote!("id1", { expectedRevision: "rev1", request: "say this month" });
  await api.applyNoteCorrection!("id1", { revision: "rev1", edits: {} });
  await api.undoNoteCorrection!("id1", { expectedRevision: "rev2" });
  await api.editParticipant!("id2", { revision: "rev1", from: { name: "Kim", email: "kim@a" }, to: { name: "Kim Park", email: "kim@a" } });
  await api.removeParticipant!("id2", { revision: "rev1", from: { name: "Kim" } });
  await api.editPromiseDue!("id3", { receipt: "p-1", due: null, expectedSeq: 7, editId: "edit-1" });
  const calls = request.mock.calls.map(([url, init]) => [new URL(String(url)).pathname, init?.body]);
  expect(calls).toEqual([
    ["/p/v3/meetings/id1/notes/correct", JSON.stringify({ expectedRevision: "rev1", request: "say this month" })],
    ["/p/v3/meetings/id1/notes/apply", JSON.stringify({ revision: "rev1", edits: {} })],
    ["/p/v3/meetings/id1/notes/undo", JSON.stringify({ expectedRevision: "rev2" })],
    ["/p/v3/meetings/id2/participants/edit", JSON.stringify({ revision: "rev1", from: { name: "Kim", email: "kim@a" }, to: { name: "Kim Park", email: "kim@a" } })],
    ["/p/v3/meetings/id2/participants/remove", JSON.stringify({ revision: "rev1", from: { name: "Kim" } })],
    ["/p/v3/meetings/id3/promises/due", JSON.stringify({ receipt: "p-1", due: null, expectedSeq: 7, editId: "edit-1" })],
  ]);
  expect(request.mock.calls.every(([, init]) => init?.method === "POST")).toBe(true);
});

it("passes the recorder's source state and live projection through the status poll", async () => {
  const live = { active: true, lines: [{ channel: "mic", startMs: 0, endMs: 12000, text: "hello" }], provisional: [] };
  const request = vi.fn(async () => Response.json({
    phase: "recording", elapsedMs: 12500, sessionId: "a", recoverable: false, systemAudio: false, microphoneSilent: true, live,
  }));
  const capture = localCapture(new DaemonClient({ baseUrl: "http://localhost", fetch: request }), () => 1);
  const seen: unknown[] = [];
  const leave = await capture.subscribe((state) => seen.push(state));
  await capture.status();
  leave();
  expect(seen[0]).toMatchObject({ systemAudio: false, microphoneSilent: true, live });
});

it("reads and saves the per-recording draft with the typed-notes opt-in", async () => {
  const request = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async (_url, init) =>
    init?.method === "POST"
      ? Response.json({ text: JSON.parse(String(init.body)).text, includeInNotes: false, updatedAt: 5 })
      : Response.json({ text: "", includeInNotes: false, updatedAt: null }));
  const meetings = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request }));
  const id = "0f8fad5b-d9cb-469f-a165-70867728950e";
  await expect(meetings.draft!.read(id)).resolves.toEqual({ text: "", includeInNotes: false, updatedAt: null });
  await expect(meetings.draft!.save(id, "first recording", true)).resolves.toEqual({ text: "first recording", includeInNotes: false, updatedAt: 5 });
  expect(request.mock.calls.map(([url, init]) => [new URL(String(url)).pathname, init?.method, init?.body])).toEqual([
    ["/p/v3/meetings/" + id + "/draft", "GET", undefined],
    ["/p/v3/meetings/" + id + "/draft", "POST", JSON.stringify({ text: "first recording", includeInNotes: true })],
  ]);
});

it("sends speaker edits and reruns through the private meeting routes", async () => {
  const request = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async () => Response.json({ status: "noVoices" }));
  const meetings = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request }));
  await meetings.renameSpeaker!("m/1", "v1", "voice:a", "Rae");
  await meetings.correctSpeakerLine!("m/1", "v1", 2, "source:system", "Rae");
  await meetings.correctSpeakerLine!("m/1", "v1", 2, "turn:a", null);
  await meetings.resplitSpeakers!("m/1", "v2");
  expect(request.mock.calls.map(([url, init]) => [String(url), init?.body])).toEqual([
    ["http://127.0.0.1:9/p/v3/meetings/m%2F1/speakers/rename", JSON.stringify({ revision: "v1", speakerId: "voice:a", name: "Rae" })],
    ["http://127.0.0.1:9/p/v3/meetings/m%2F1/speakers/turn", JSON.stringify({ revision: "v1", segment: 2, speakerId: "source:system", choice: { name: "Rae" } })],
    ["http://127.0.0.1:9/p/v3/meetings/m%2F1/speakers/turn", JSON.stringify({ revision: "v1", segment: 2, speakerId: "turn:a", choice: null })],
    ["http://127.0.0.1:9/p/v3/meetings/m%2F1/speakers/resplit", JSON.stringify({ revision: "v2" })],
  ]);
});

it("reads and saves the meeting notes gateway through the daemon route", async () => {
  const request = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(
    async () => Response.json({ origin: "http://studio.local:8787", custom: true, hasToken: true }));
  const meetings = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request }));
  await meetings.gateway!();
  await meetings.setGateway!({ origin: "http://studio.local:8787", token: "fixture-token" });
  expect(String(request.mock.calls[0]![0])).toBe("http://127.0.0.1:9/p/v3/meetings/gateway");
  expect(request.mock.calls[0]![1]!.method).toBe("GET");
  expect(String(request.mock.calls[1]![0])).toBe("http://127.0.0.1:9/p/v3/meetings/gateway");
  expect(request.mock.calls[1]![1]!.method).toBe("POST");
  expect(JSON.parse(String(request.mock.calls[1]![1]!.body))).toEqual({ origin: "http://studio.local:8787", token: "fixture-token" });
});

it("reads Scribe availability separately from the recurring approval", async () => {
  const fetch = vi.fn<(url: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(async () =>
    Response.json({ disabled: false, audioRetentionDays: 0, scribe: { scope: "fixture-scope", automatic: false } }));
  const api = localMeetings(new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch }));
  await expect(api.scribe!()).resolves.toEqual({ scope: "fixture-scope", automatic: false });
  expect(new URL(String(fetch.mock.calls[0]![0])).pathname).toBe("/p/v3/meetings/settings");
});

it("passes the one-time transcription choice only to the requested capture or import", async () => {
  const request = vi.fn<typeof fetch>(async () => Response.json("fixture-id"));
  const client = new DaemonClient({ baseUrl: "http://127.0.0.1:9/p", fetch: request });
  const capture = localCapture(client, () => 0);
  const meeting = localMeetings(client);
  const once = { transcription: "allowOnce", scribeScope: "fixture-scope" } as const;
  await capture.start(true, once);
  await capture.stop({ transcription: "local" });
  const file = new File(["dummy audio"], "dummy.wav", { type: "audio/wav" });
  await meeting.import(file, once);
  await meeting.import(file);
  expect(JSON.parse(String(request.mock.calls[0]?.[1]?.body))).toMatchObject(once);
  expect(JSON.parse(String(request.mock.calls[1]?.[1]?.body))).toMatchObject({ transcription: "local" });
  expect(new URL(String(request.mock.calls[3]?.[0])).searchParams.get("scribeScope")).toBe("fixture-scope");
  expect(new URL(String(request.mock.calls[4]?.[0])).searchParams.has("transcription")).toBe(false);
});

it("reads and saves the transcription language without touching the other settings", async () => {
  const json = vi.fn(async (method: string, _path: string, body?: unknown) =>
    method === "GET" ? { disabled: true, transcriptionLanguages: ["ko", "en"] } : { disabled: true, ...(body as { transcriptionLanguage: string | null }).transcriptionLanguage ? body as object : {} });
  const api = localMeetings({ json } as unknown as DaemonClient);
  expect(await api.language!()).toEqual({ choice: null, languages: ["ko", "en"] });
  expect(await api.setLanguage!("ko")).toBe("ko");
  expect(await api.setLanguage!(null)).toBeNull();
  expect(json.mock.calls.slice(1).map(call => call[2])).toEqual([{ transcriptionLanguage: "ko" }, { transcriptionLanguage: null }]);
});

it("reports Arca's language and the owner's name once each, and again after a failure", async () => {
  const json = vi.fn<(method: string, path: string, body?: unknown) => Promise<unknown>>(async () => ({}));
  const root = { lang: "en" };
  let changed = () => {};
  const disconnect = vi.fn();
  vi.stubGlobal("MutationObserver", class { constructor(run: () => void) { changed = run; } observe() {} disconnect = disconnect; });
  const context = meetingContext({ json } as unknown as DaemonClient, root as HTMLElement);
  const sent = () => json.mock.calls.map(call => call[2]);
  // The page's own default is not the person's choice.
  expect(sent()).toEqual([]);
  root.lang = "ko";
  changed();
  changed();
  expect(sent()).toEqual([{ appLanguage: "ko" }]);
  json.mockRejectedValueOnce(new Error("starting"));
  context.ownerName(" 박민성 ");
  await new Promise(resolve => setTimeout(resolve));
  context.ownerName("박민성");
  context.ownerName("박민성");
  context.ownerName(null);
  expect(sent().slice(1)).toEqual([{ ownerName: "박민성" }, { ownerName: "박민성" }]);
  context.dispose();
  expect(disconnect).toHaveBeenCalledOnce();
  vi.unstubAllGlobals();
});
