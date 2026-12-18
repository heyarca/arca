import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, expect, it } from "vitest";
import { createLogs, redact } from "../src/logs";

const dirs: string[] = [];
afterEach(() => { for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true }); });
const temp = () => { const dir = mkdtempSync(join(tmpdir(), "arca-logs-")); dirs.push(dir); return dir; };

it("appends timestamped lines, keeps the file private and rotates past 5 MiB", () => {
  const dir = temp();
  const logs = createLogs(join(dir, "Arca"), () => new Date("2026-12-03T10:00:00Z"));
  logs.write("main.log", "one");
  logs.write("main.log", "two");
  const path = join(dir, "Arca", "main.log");
  expect(readFileSync(path, "utf8")).toBe("2026-12-03T10:00:00.000Z one\n2026-12-03T10:00:00.000Z two\n");
  expect(statSync(path).mode & 0o777).toBe(0o600);
  writeFileSync(path, "x".repeat(5 * 1024 * 1024 + 1));
  const fresh = createLogs(join(dir, "Arca"));
  fresh.write("main.log", "after");
  expect(statSync(path + ".1").size).toBeGreaterThan(5 * 1024 * 1024);
  expect(readFileSync(path, "utf8")).toContain("after");
  expect(statSync(path).size).toBeLessThan(200);
});

it("never writes a token and survives an unwritable folder", () => {
  expect(redact("auth d1.abcdefgh.ijklmnop and Bearer abcdefghijklmnopqrstuv and sk-ant-abcdefghijklmnop1234")).toBe("auth <redacted> and <redacted> and <redacted>");
  expect(redact("a".repeat(9000)).length).toBe(4000);
  expect(() => createLogs("/proc/arca-nope/logs").write("x.log", "line")).not.toThrow();
});
