import { mkdir, mkdtemp, realpath, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test } from "vitest";
import { accountState } from "./bundledChat";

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
afterEach(() => rm(home, { recursive: true, force: true }));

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
