import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createAgentSessions } from "./agentSessions";
import { searchSessions } from "./sessionReader";

vi.mock("./sessionReader", () => ({ searchSessions: vi.fn(async () => []) }));
let dir: string;
beforeEach(() => { dir = mkdtempSync(join(tmpdir(), "arca-reader-")); vi.clearAllMocks(); });
afterEach(() => rmSync(dir, { recursive: true, force: true }));

it("keeps permissions per profile, ignores corrupted choices and never reads disabled sources", async () => {
  const threads = vi.fn(async () => []);
  const open = () => createAgentSessions(dir, "/fixture", "1", threads);
  const reader = open();
  expect(await reader.search("hello")).toEqual([]);
  expect(searchSessions).not.toHaveBeenCalled();
  expect(threads).not.toHaveBeenCalled();
  await expect(reader.configure(["/tmp"])).rejects.toThrow();
  await reader.configure(["codex"]);
  await open().search("  hello  ");
  expect(searchSessions).toHaveBeenCalledWith("/fixture", "hello", ["codex"]);
  expect(threads).not.toHaveBeenCalled();
  writeFileSync(join(dir, "agent-session-sources.json"), "invalid");
  expect((await open().status()).sources).toEqual([]);
});

it("drops pending hits if access is revoked and excludes non-message matches", async () => {
  const threads = async () => [
    { threadId: "1", snippet: "project title" },
    { threadId: "2", title: "Release notes", snippet: "task", source: "assistant" as const },
  ];
  const reader = createAgentSessions(dir, "/fixture", "1", threads);
  await reader.configure(["arca"]);
  const pending = reader.search("task");
  await reader.configure([]);
  expect(await pending).toEqual([]);
  await reader.configure(["arca"]);
  expect(await reader.search("task")).toEqual([expect.objectContaining({ source: "arca", title: "Release notes", excerpt: "task" })]);
  expect(searchSessions).not.toHaveBeenCalled();
});
