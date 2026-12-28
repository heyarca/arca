// Recording from the window's side: what it shows while the daemon starts, what it says when the
// daemon refuses, how a cancel takes a start back, and how it learns of a recording from the notch.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it, vi } from "vitest";
import type { LiveRecordingStatus } from "../../../desktop/src/data/recording";
import { RECORDING_REFUSALS } from "../recordingRefusal";
import { DaemonClient } from "./daemon";
import { localCapture } from "./meetings";

const idle = { phase: "idle", elapsedMs: 0, sessionId: null, recoverable: false };
const running = { ...idle, phase: "recording", sessionId: "from-the-notch", elapsedMs: 4000, systemAudio: true };

/** The daemon as the window sees it: one status, and an answer per command. */
function daemon(answers: Partial<Record<string, (signal?: AbortSignal | null) => Response | Promise<Response>>> = {}) {
  const state = { status: idle as object };
  const asked: string[] = [];
  let changed = () => {};
  const fetch = vi.fn<typeof globalThis.fetch>(async (url, init) => {
    const action = String(url).split("/").pop()!;
    asked.push(action);
    return answers[action]?.(init?.signal) ?? Response.json(state.status);
  });
  const capture = localCapture(new DaemonClient({ baseUrl: "http://localhost", fetch }), () => 0, async () => true,
    (listener) => { changed = listener; return () => { changed = () => {}; }; });
  return { capture, state, asked, changed: () => changed() };
}
const refuse = (message: string) => () => Response.json({ code: "unavailable", message }, { status: 503 });
const phases = (seen: LiveRecordingStatus[]) => seen.map(({ phase }) => phase);

it("knows every answer the daemon refuses a recording with", () => {
  const source = readFileSync(join(import.meta.dirname, "../../../../crates/arca-harnessd/src/desktop_chat/meetings/capture.rs"), "utf8");
  const production = source.slice(0, source.indexOf("mod tests {"));
  for (const message of Object.keys(RECORDING_REFUSALS)) expect(production).toContain(`"${message}"`);
  const answers = production.slice(production.indexOf("fn refusal("), production.indexOf("async fn command_http(")).match(/=> "[^"]+"/g)!;
  expect(answers).toHaveLength(5);
  for (const answer of answers) expect(RECORDING_REFUSALS).toHaveProperty([answer.slice(4, -1)]);
});

it.each([
  ["microphone access is denied", "microphoneDenied"],
  ["no microphone is available", "microphoneMissing"],
  ["the microphone is in use by another app", "microphoneBusy"],
  ["microphone could not start", "startFailed"],
  ["something this version does not know", "startFailed"],
])("explains %j as %s and goes back to idle", async (message, kind) => {
  const { capture } = daemon({ start: refuse(message) });
  const seen: LiveRecordingStatus[] = [];
  const leave = await capture.subscribe((state) => seen.push(state));
  await expect(capture.start(true)).rejects.toEqual({ kind });
  expect(phases(seen)).toEqual(["starting", "idle"]);
  leave();
});

it("does not go on showing a start when the daemon is gone", async () => {
  const gone = () => { throw new TypeError("fetch failed"); };
  const { capture } = daemon({ start: gone, status: gone });
  const seen: LiveRecordingStatus[] = [];
  const leave = await capture.subscribe((state) => seen.push(state));
  await expect(capture.start(true)).rejects.toEqual({ kind: "startFailed" });
  expect(phases(seen)).toEqual(["starting", "idle"]);
  leave();
});

it("brings up the running recording instead of an error", async () => {
  const { capture, state } = daemon({ start: refuse("a recording is already active") });
  state.status = running;
  const seen: LiveRecordingStatus[] = [];
  const leave = await capture.subscribe((value) => seen.push(value));
  await expect(capture.start(true)).resolves.toMatchObject(running);
  expect(seen.at(-1)).toMatchObject(running);
  // "Keep this one on this Mac" was asked of a new recording, and must not seem to hold for this one.
  await expect(capture.start(true, { transcription: "local" })).rejects.toEqual({ kind: "alreadyRecording" });
  leave();
});

it("shows a recording the notch started at once, not at the next poll", async () => {
  vi.useFakeTimers();
  try {
    const { capture, state, asked, changed } = daemon();
    const seen: LiveRecordingStatus[] = [];
    const leave = await capture.subscribe((value) => seen.push(value));
    await capture.status();
    state.status = running;
    changed();
    await vi.advanceTimersByTimeAsync(1);
    expect(seen.at(-1)).toMatchObject(running);
    expect(asked).toEqual(["status", "status"]);
    // Nobody listens any more, so nothing is asked.
    leave();
    changed();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(asked).toHaveLength(2);
  } finally { vi.useRealTimers(); }
});

it("cancels a start by hanging up on it, and says nothing went wrong", async () => {
  let hungUp = false;
  const { capture, asked } = daemon({
    start: (signal) => new Promise((_, reject) => signal!.addEventListener("abort", () => { hungUp = true; reject(signal!.reason); })),
    stop: () => Response.json(null),
  });
  const seen: LiveRecordingStatus[] = [];
  const leave = await capture.subscribe((state) => seen.push(state));
  const starting = capture.start(true);
  await vi.waitFor(() => expect(asked).toContain("start"));
  // A poll that answers "idle" meanwhile is older than this start.
  await capture.status();
  expect(phases(seen)).toEqual(["starting"]);
  await expect(capture.stop()).resolves.toBeNull();
  await expect(starting).resolves.toMatchObject({ phase: "idle" });
  expect(hungUp).toBe(true);
  expect(seen.at(-1)).toMatchObject({ phase: "idle" });
  leave();
});

it("never starts when it was cancelled while macOS still asked for the microphone", async () => {
  let answer!: (allowed: boolean) => void;
  const asked: string[] = [];
  const fetch = vi.fn<typeof globalThis.fetch>(async (url) => {
    const action = String(url).split("/").pop()!;
    asked.push(action);
    return action === "stop" ? refuse("no active recording")() : Response.json(idle);
  });
  const capture = localCapture(new DaemonClient({ baseUrl: "http://localhost", fetch }), () => 0, () => new Promise((resolve) => { answer = resolve; }));
  const starting = capture.start(true);
  await expect(capture.stop()).resolves.toBeNull();
  answer(true);
  await expect(starting).resolves.toMatchObject({ phase: "idle" });
  expect(asked).not.toContain("start");
});

it("keeps a saved recording saved when only the status after it fails", async () => {
  const { capture } = daemon({ stop: () => Response.json("saved-id"), status: () => { throw new TypeError("fetch failed"); } });
  await expect(capture.stop()).resolves.toBe("saved-id");
});

it.each([
  ["stop", "the recording could not be saved", "operationFailed"],
  ["stop", "no active recording", "noRecording"],
  ["pause", "the recording could not be paused", "operationFailed"],
  ["resume", "no microphone is available", "microphoneMissing"],
  ["recover", "no recoverable recording", "nothingToRecover"],
] as const)("explains a refused %s (%s) and shows what is left", async (action, message, kind) => {
  const { capture, state } = daemon({ [action]: refuse(message) });
  state.status = running;
  const seen: LiveRecordingStatus[] = [];
  const leave = await capture.subscribe((value) => seen.push(value));
  await expect(capture[action]()).rejects.toEqual({ kind });
  expect(seen.at(-1)).toMatchObject(running);
  leave();
});
