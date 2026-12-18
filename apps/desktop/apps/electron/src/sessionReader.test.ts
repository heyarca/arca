import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { searchSessions, SUPPORTED_SESSION_SOURCES } from "./sessionReader";

let home: string;
beforeEach(() => { home = mkdtempSync(join(tmpdir(), "arca-sessions-")); });
afterEach(() => { rmSync(home, { recursive: true, force: true }); });
function put(path: string, lines: unknown[]) { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, lines.map(value => JSON.stringify(value)).join("\n")); }

describe("session reader", () => {
  it("limits itself to supported providers", () => expect(SUPPORTED_SESSION_SOURCES).toEqual(["codex", "claude", "prime", "pickle"]));
  it("reads assistant and user messages, never tool or reasoning records", async () => {
    put(join(home, ".codex/sessions/a/rollout-a.jsonl"), [
      { type: "response_item", payload: { type: "message", role: "assistant", content: [{ type: "output_text", text: "safe needle" }] } },
      { type: "response_item", payload: { type: "function_call", role: "assistant", arguments: "needle secret" } },
      { type: "response_item", payload: { type: "reasoning", summary: "needle secret" } },
    ]);
    await expect(searchSessions(home, "needle", ["codex"])).resolves.toEqual([{ source: "codex", title: "rollout-a", excerpt: "safe needle", date: "" }]);
  });
  it("reads Claude and Prime transcripts", async () => {
    put(join(home, ".claude/projects/p/a.jsonl"), [{ type: "user", message: { role: "user", content: "claude needle" }, timestamp: "2026-01-02" }]);
    put(join(home, ".prime/agent/sessions/p.jsonl"), [{ type: "message", message: { role: "assistant", content: [{ type: "text", text: "prime needle" }] }, timestamp: "2026-01-03" }]);
    const rows = await searchSessions(home, "needle", ["claude", "prime"]);
    expect(rows).toEqual(expect.arrayContaining([expect.objectContaining({ source: "claude", date: "2026-01-02" }), expect.objectContaining({ source: "prime", date: "2026-01-03" })]));
  });
  it("uses only Pickle's selected primary room, never its session credential", async () => {
    const cache = join(home, "Library/Application Support/openpickle/cache");
    mkdirSync(cache, { recursive: true });
    writeFileSync(join(cache, "room.json"), JSON.stringify("primary"));
    writeFileSync(join(cache, "session.json"), JSON.stringify({ token: "needle" }));
    put(join(cache, "room-primary.jsonl"), [{ t: "item", v: { id: "a", seq: 1, role: "assistant", at: 1_700_000_000, text: "pickle needle" } }, { t: "item", v: { id: "b", seq: 2, role: "subagent", at: 1_700_000_001, text: "needle task" } }]);
    put(join(cache, "room-other.jsonl"), [{ t: "item", v: { id: "c", seq: 3, role: "assistant", at: 1_700_000_002, text: "needle other room" } }]);
    await expect(searchSessions(home, "needle", ["pickle"])).resolves.toEqual([{ source: "pickle", title: "room-primary", excerpt: "pickle needle", date: "2023-11-14" }]);
  });
  it("does not follow a transcript symlink", async () => {
    const outside = join(home, "outside.jsonl"); writeFileSync(outside, JSON.stringify({ type: "user", message: { role: "user", content: "needle" } }));
    const root = join(home, ".claude/projects/p"); mkdirSync(root, { recursive: true }); symlinkSync(outside, join(root, "link.jsonl"));
    await expect(searchSessions(home, "needle", ["claude"])).resolves.toEqual([]);
  });
  it("finds recent input deep in a large rollout and centers the excerpt", async () => {
    put(join(home, ".codex/sessions/2026/12/17/rollout-large.jsonl"), [
      { type: "event_msg", payload: "x".repeat(2_100_000) },
      { type: "response_item", payload: { type: "message", role: "user", content: [
        { type: "input_text", text: "a".repeat(1000) + "needle" + "b".repeat(900) },
      ] } },
    ]);
    const [hit] = await searchSessions(home, "NEEDLE", ["codex"]);
    expect(hit?.excerpt).toContain("needle");
    expect(hit?.excerpt.length).toBeLessThanOrEqual(800);
  });
  it("rejects a symlinked provider root", async () => {
    const outside = join(home, "other");
    put(join(outside, "projects/p/a.jsonl"), [{ type: "user", message: { role: "user", content: "needle" } }]);
    symlinkSync(outside, join(home, ".claude"));
    expect(await searchSessions(home, "needle", ["claude"])).toEqual([]);
  });
});
