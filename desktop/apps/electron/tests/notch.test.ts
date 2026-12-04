// The notch helper's launch and stop wiring against the fake-notch fixture: the bearer travels on
// stdin only, the helper's clicks are validated before the shell acts, a chat event reaches it,
// and closing the app stops it. Also the setting file and the drop reader.

import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { notchEnabled, readDroppedFiles, readNotchColor, readNotchMessage, resolveNotch, saveNotchEnabled, startNotch, type NotchMessage } from "../src/notch";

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
    await until(() => messages.length === 3);
    // Invalid ids, relative paths and junk lines never reach the shell.
    expect(messages).toEqual([{ type: "ready" }, { type: "open-thread", id: "a".repeat(64) }, { type: "toggle-window" }]);
    control.refresh();
    control.setLanguage("en");
    const seen = () => readFileSync(join(dir, "seen.jsonl"), "utf8").trim().split("\n").map((line) => JSON.parse(line));
    await until(() => seen().length === 4);
    const [launch, config, refresh, language] = seen();
    expect(launch).toEqual({ argv: [], leaked: false });
    expect(config).toEqual({ type: "config", port: 51234, bearer, art: dir, language: "ko" });
    expect(refresh).toEqual({ type: "refresh" });
    expect(language).toEqual({ type: "language", value: "en" });
    await control.stop(2000);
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
