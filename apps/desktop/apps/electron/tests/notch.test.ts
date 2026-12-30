// The notch helper's launch and stop wiring against the fake-notch fixture: the bearer travels on
// stdin only, the helper's clicks are validated before the shell acts, a chat event reaches it,
// and closing the app stops it. Also the setting file and the drop reader.

import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { isNotchTalkPhase, notchEnabled, notchRecord, readDroppedFiles, readNotchColor, readNotchMessage, resolveNotch, saveNotchEnabled, startNotch, type NotchMessage } from "../src/notch";

const fixture = join(import.meta.dirname, "fixtures/fake-notch.mjs");
const bearer = "f".repeat(64);
let dir = "";
afterEach(() => { if (dir) rmSync(dir, { recursive: true, force: true }); dir = ""; });

async function until(check: () => boolean, ms = 5000) {
  const deadline = Date.now() + ms;
  while (!check()) {
    if (Date.now() > deadline) throw new Error("timed out");
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

describe("the notch helper", () => {
  it("gets the daemon address on stdin, never argv or env, and stops when the shell closes it", async () => {
    dir = mkdtempSync(join(tmpdir(), "arca-notch-"));
    const messages: NotchMessage[] = [];
    const control = startNotch({ binary: fixture, art: dir, target: { port: 51234 }, bearer, language: "ko",
      onMessage: (message) => messages.push(message), log: () => {} });
    await until(() => messages.length === 5);
    // Invalid ids, relative paths and junk lines never reach the shell.
    expect(messages).toEqual([{ type: "ready" }, { type: "open-thread", id: "a".repeat(64) }, { type: "toggle-window" },
      { type: "record", action: "start" }, { type: "start-talk" }]);
    control.refresh();
    control.setLanguage("en");
    control.setMain("b".repeat(64));
    control.setMain(null);
    control.setTalk("listening");
    control.recordAnswered("microphoneBusy");
    control.setAskMeetings(false);
    control.setOfferSend(false);
    const seen = () => readFileSync(join(dir, "seen.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line));
    await until(() => seen().length === 10);
    const [launch, config, refresh, language, main, noMain, talk, failed, ask, offer] = seen();
    expect(launch).toEqual({ argv: [], leaked: false });
    expect(config).toEqual({ type: "config", port: 51234, bearer, art: dir, language: "ko" });
    expect(refresh).toEqual({ type: "refresh" });
    expect(language).toEqual({ type: "language", value: "en" });
    expect(main).toEqual({ type: "main", id: "b".repeat(64) });
    expect(noMain).toEqual({ type: "main", id: null });
    expect(talk).toEqual({ type: "talk", phase: "listening" });
    expect(failed).toEqual({ type: "record-answered", refusal: "microphoneBusy" });
    expect(ask).toEqual({ type: "ask-meetings", value: false });
    expect(offer).toEqual({ type: "offer-send", value: false });
    control.setOfferSend(true);
    await control.stop(2000);
    expect(seen().slice(10)).toEqual([{ type: "offer-send", value: true }, { type: "refresh" }]);
    expect(control.child.exitCode).toBe(0);
    // Stopping twice is harmless.
    await control.stop();
  });

  it("accepts only well-formed clicks", () => {
    expect(readNotchMessage('{"type":"open-meeting","id":"0f8fad5b-d9cb-469f-a165-70867728950e"}')).toEqual({ type: "open-meeting", id: "0f8fad5b-d9cb-469f-a165-70867728950e" });
    expect(readNotchMessage('{"type":"open-meeting","id":"x"}')).toBeNull();
    expect(readNotchMessage('{"type":"open-thread","id":"import:codex:abc-1"}')).toEqual({ type: "open-thread", id: "import:codex:abc-1" });
    expect(readNotchMessage('{"type":"attach","paths":["/tmp/a.png"]}')).toEqual({ type: "attach", paths: ["/tmp/a.png"] });
    expect(readNotchMessage('{"type":"attach","paths":[]}')).toBeNull();
    expect(readNotchMessage(JSON.stringify({ type: "attach", paths: Array.from({ length: 11 }, (_, i) => `/tmp/${i}`) }))).toBeNull();
    expect(readNotchMessage('{"type":"quit"}')).toBeNull();
  });

  it("tells the helper when the meeting prompt is off, and leaves the default (on) unsaid", async () => {
    dir = mkdtempSync(join(tmpdir(), "arca-notch-"));
    const off = startNotch({ binary: fixture, art: dir, target: { port: 51234 }, bearer, language: "ko", askMeetings: false,
      onMessage: () => {}, log: () => {} });
    const seen = () => { try { return readFileSync(join(dir, "seen.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line)); } catch { return []; } };
    await until(() => seen().length === 2);
    expect(seen()[1]).toMatchObject({ type: "config", askMeetings: false });
    await off.stop(2000);
    rmSync(join(dir, "seen.jsonl"));
    const on = startNotch({ binary: fixture, art: dir, target: { port: 51234 }, bearer, language: "ko", askMeetings: true,
      onMessage: () => {}, log: () => {} });
    await until(() => seen().length === 2);
    expect(seen()[1]).not.toHaveProperty("askMeetings");
    await on.stop(2000);
    // The "Listen" answer arrives as the Record button's own click.
    expect(readNotchMessage('{"type":"record","action":"start"}')).toEqual({ type: "record", action: "start" });
  });

  it("tells the helper when the send popup is off, and leaves the default (on) unsaid", async () => {
    dir = mkdtempSync(join(tmpdir(), "arca-notch-"));
    const off = startNotch({ binary: fixture, art: dir, target: { port: 51234 }, bearer, language: "ko", offerSend: false,
      onMessage: () => {}, log: () => {} });
    const seen = () => { try { return readFileSync(join(dir, "seen.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line)); } catch { return []; } };
    await until(() => seen().length === 2);
    expect(seen()[1]).toMatchObject({ type: "config", offerSend: false });
    await off.stop(2000);
    rmSync(join(dir, "seen.jsonl"));
    const on = startNotch({ binary: fixture, art: dir, target: { port: 51234 }, bearer, language: "ko", offerSend: true,
      onMessage: () => {}, log: () => {} });
    await until(() => seen().length === 2);
    expect(seen()[1]).not.toHaveProperty("offerSend");
    await on.stop(2000);
  });

  it("sends the saved character color with the config and when it changes, and drops a bad one", async () => {
    dir = mkdtempSync(join(tmpdir(), "arca-notch-"));
    const control = startNotch({ binary: fixture, art: dir, target: { port: 51234 }, bearer, language: "en", color: "#4a8af7",
      onMessage: () => {}, log: () => {} });
    control.setCharacter(null);
    const seen = () => { try { return readFileSync(join(dir, "seen.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line)); } catch { return []; } };
    await until(() => seen().length === 3);
    expect(seen()[1]).toMatchObject({ type: "config", color: "#4a8af7" });
    expect(seen()[2]).toEqual({ type: "character", color: null });
    expect(readNotchColor("#4A8AF7")).toBe("#4a8af7");
    expect(readNotchColor(null)).toBeNull();
    expect(readNotchColor("blue")).toBeUndefined();
    expect(readNotchColor(5)).toBeUndefined();
    await control.stop(2000);
  });

  it("accepts the hub's Record, Talk and Actions clicks and nothing near them", () => {
    expect(readNotchMessage('{"type":"record","action":"start"}')).toEqual({ type: "record", action: "start" });
    expect(readNotchMessage('{"type":"record","action":"stop"}')).toEqual({ type: "record", action: "stop" });
    expect(readNotchMessage('{"type":"record","action":"pause"}')).toBeNull();
    expect(readNotchMessage('{"type":"record"}')).toBeNull();
    expect(readNotchMessage('{"type":"start-talk"}')).toEqual({ type: "start-talk" });
    expect(readNotchMessage('{"type":"stop-talk","extra":1}')).toEqual({ type: "stop-talk" });
    expect(readNotchMessage('{"type":"open-actions"}')).toEqual({ type: "open-actions" });
    expect(isNotchTalkPhase("speaking")).toBe(true);
    expect(isNotchTalkPhase("singing")).toBe(false);
    expect(isNotchTalkPhase(3)).toBe(false);
  });

  it("starts and stops a recording on the daemon with the bearer, today's date and zone", async () => {
    const calls: { url: string; init: RequestInit }[] = [];
    const fetcher = (async (url: string, init: RequestInit) => { calls.push({ url, init }); return new Response("{}", { status: url.endsWith("/stop") ? 400 : 200 }); }) as unknown as typeof fetch;
    expect(await notchRecord({ port: 4321 }, bearer, "start", undefined, fetcher)).toBeNull();
    expect(await notchRecord({ port: 4321 }, bearer, "stop", undefined, fetcher)).toBe("operationFailed");
    expect(calls.map((call) => call.url)).toEqual(["http://127.0.0.1:4321/v3/meetings/capture/start", "http://127.0.0.1:4321/v3/meetings/capture/stop"]);
    expect(calls[0]!.init.method).toBe("POST");
    expect((calls[0]!.init.headers as Record<string, string>).authorization).toBe(`Bearer ${bearer}`);
    const body = JSON.parse(String(calls[0]!.init.body));
    expect(body.date).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(typeof body.timezone).toBe("string");
    const offline = (async () => { throw new Error("ECONNREFUSED"); }) as unknown as typeof fetch;
    expect(await notchRecord({ port: 4321 }, bearer, "start", undefined, offline)).toBe("startFailed");
  });

  it("says why the daemon refused, and hangs up on a start that is cancelled", async () => {
    const refusing = (message: string) => (async () => Response.json({ code: "unavailable", message }, { status: 503 })) as unknown as typeof fetch;
    const start = (fetcher: typeof fetch, cancel?: AbortSignal) => notchRecord({ port: 4321 }, bearer, "start", cancel, fetcher);
    expect(await start(refusing("no microphone is available"))).toBe("microphoneMissing");
    expect(await start(refusing("the microphone is in use by another app"))).toBe("microphoneBusy");
    expect(await start(refusing("microphone access is denied"))).toBe("microphoneDenied");
    expect(await start(refusing("a recording is already active"))).toBe("alreadyRecording");
    const cancel = new AbortController();
    const waiting = start(((_url: string, init: RequestInit) => new Promise((_, reject) => {
      init.signal!.addEventListener("abort", () => reject(init.signal!.reason));
    })) as unknown as typeof fetch, cancel.signal);
    cancel.abort();
    expect(await waiting).toBe("cancelled");
  });

  it("is on by default and remembers being turned off", () => {
    dir = mkdtempSync(join(tmpdir(), "arca-notch-"));
    const file = join(dir, "notch");
    expect(notchEnabled(file)).toBe(true);
    saveNotchEnabled(file, false);
    expect(notchEnabled(file)).toBe(false);
    saveNotchEnabled(file, true);
    expect(notchEnabled(file)).toBe(true);
  });

  it("finds the packaged helper and its art in Resources", () => {
    expect(resolveNotch({ isPackaged: true, resourcesPath: "/A.app/Contents/Resources", env: {}, appPath: "/x" }))
      .toEqual({ binary: "/A.app/Contents/Resources/notch/arca-notch", art: "/A.app/Contents/Resources/notch" });
    expect(resolveNotch({ isPackaged: false, env: { ARCA_NOTCH_BIN: "/nope/arca-notch" }, appPath: "/x" })).toBeNull();
  });

  it("reads only regular, non-empty dropped files", () => {
    dir = mkdtempSync(join(tmpdir(), "arca-notch-"));
    writeFileSync(join(dir, "shot.png"), "png");
    writeFileSync(join(dir, "empty.txt"), "");
    mkdirSync(join(dir, "folder"));
    const files = readDroppedFiles([join(dir, "shot.png"), join(dir, "empty.txt"), join(dir, "folder"), join(dir, "missing")]);
    expect(files.map((file) => [file.name, Buffer.from(file.bytes).toString()])).toEqual([["shot.png", "png"]]);
    expect(readDroppedFiles([join(dir, "shot.png")], 2)).toEqual([]);
  });
});
