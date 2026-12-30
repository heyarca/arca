import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, realpath, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { accountState, startBundledChat } from "./bundledChat";

let home = "";
let legacy = "";
let moved = "";

beforeEach(async () => {
  home = await realpath(await mkdtemp(join(tmpdir(), "arca-state-")));
  legacy = join(home, "profile", "chat", "a1");
  moved = join(home, ".arca", "u", "0", "state");
  await mkdir(join(home, "profile", "chat"), { recursive: true });
  await mkdir(moved, { recursive: true });
});
afterEach(async () => { vi.unstubAllEnvs(); await rm(home, { recursive: true, force: true }); });

test("a real or missing folder is used as it is", async () => {
  expect(await accountState(legacy, home)).toBe(legacy);
  await mkdir(legacy);
  expect(await accountState(legacy, home)).toBe(legacy);
});

test("a folder the beta moved is followed to where its data is", async () => {
  await writeFile(join(moved, ".moved-from"), JSON.stringify({ from: legacy, movedAt: "2026-12-07T00:00:00Z" }));
  await symlink(moved, legacy);
  expect(await accountState(legacy, home)).toBe(moved);
});

test("a link to another account's folder, or without the marker, is refused", async () => {
  await symlink(moved, legacy);
  await expect(accountState(legacy, home)).rejects.toThrow("a link Arca did not make");
  await writeFile(join(moved, ".moved-from"), JSON.stringify({ from: join(home, "profile", "chat", "b2") }));
  await expect(accountState(legacy, home)).rejects.toThrow("a link Arca did not make");
});

test("a link out of Arca's account folders is refused even with a marker", async () => {
  const outside = join(home, "elsewhere");
  await mkdir(outside);
  await writeFile(join(outside, ".moved-from"), JSON.stringify({ from: legacy }));
  await symlink(outside, legacy);
  await expect(accountState(legacy, home)).rejects.toThrow("a link Arca did not make");
});

test("an account folder that is itself a link is refused", async () => {
  const outside = join(home, "elsewhere", "state");
  await mkdir(outside, { recursive: true });
  await symlink(join(home, "elsewhere"), join(home, ".arca", "u", "1"));
  await writeFile(join(outside, ".moved-from"), JSON.stringify({ from: legacy }));
  await symlink(join(home, ".arca", "u", "1", "state"), legacy);
  await expect(accountState(legacy, home)).rejects.toThrow("a link Arca did not make");
});

test("the daemon gets the moved folder and the account's own folder", async () => {
  vi.stubEnv("HOME", home);
  const owner = { userId: "user-1", organizationId: "org-1" };
  const account = join(home, "profile", "chat", createHash("sha256").update(JSON.stringify(["org-1", "user-1"])).digest("hex"));
  await writeFile(join(moved, ".moved-from"), JSON.stringify({ from: account }));
  await symlink(moved, account);
  const resources = join(home, "resources");
  await mkdir(join(resources, "harnessd"), { recursive: true });
  await writeFile(join(resources, "harnessd", "arca-harnessd"), `#!/bin/sh\nprintf '%s\\n' "$@" > '${join(home, "args")}'\necho 'listening 1'\n`, { mode: 0o755 });
  const { state } = await startBundledChat(resources, join(home, "profile"), owner, () => {}, () => {}, () => {}, () => {});
  expect(state).toBe(moved);
  expect((await readFile(join(home, "args"), "utf8")).trim().split("\n"))
    .toEqual(["--desktop-chat", moved, join(resources, "engine", "t3"), "user-1", account]);
});
