import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, readFileSync, existsSync, mkdirSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

test("authenticated checkpoint routes restore the worktree, reject active runs, stale previews and foreign scopes", { timeout: 30000 }, async t => {
  const dir = mkdtempSync(join(tmpdir(), "arca-rewind-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const root = join(dir, "worktree"), project = join(dir, "project"), profile = join(dir, "profile");
  mkdirSync(project); mkdirSync(profile);
  const git = (cwd, ...args) => execFileSync("git", ["-C", cwd, ...args], { stdio: "pipe", encoding: "utf8" });
  const commit = (cwd, msg) => git(cwd, "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", "commit", "-m", msg);
  git(project, "init", "-b", "main");
  writeFileSync(join(project, "one.ts"), "original\n");
  git(project, "add", "."); commit(project, "baseline");
  git(project, "worktree", "add", "-b", "task", root);
  git(root, "update-ref", "refs/t3/test/0", "HEAD");
  writeFileSync(join(root, "one.ts"), "first turn\n");
  git(root, "add", "."); commit(root, "first");
  git(root, "update-ref", "refs/t3/test/1", "HEAD");
  writeFileSync(join(root, "two.ts"), "second turn\n");
  git(root, "add", "."); commit(root, "second");
  git(root, "update-ref", "refs/t3/test/2", "HEAD");
  const scenario = extra => writeFileSync(join(profile, "scenario.json"), JSON.stringify({ root, project, ...extra }));
  scenario({});
  const daemon = spawn(resolve(process.env.CARGO_TARGET_DIR ?? fileURLToPath(new URL("../target", import.meta.url)), "debug/arca-harnessd"),
    ["--desktop-chat", profile, fileURLToPath(new URL("fixtures/checkpoint-engine.mjs", import.meta.url)), "fixture"], { stdio: ["pipe", "pipe", "inherit"] });
  t.after(async () => { if (daemon.exitCode === null && daemon.signalCode === null) { const exited = once(daemon, "exit"); daemon.kill(); await exited; } });
  const ready = once(createInterface({ input: daemon.stdout }), "line");
  const bearer = "ac".repeat(32);
  daemon.stdin.end(bearer);
  const [line] = await ready;
  const base = "http://127.0.0.1:" + line.split(" ")[1] + "/v3/chat/threads/" + "a".repeat(64);
  const call = (path, body) => fetch(base + path, { method: body === undefined ? "GET" : "POST",
    headers: { authorization: "Bearer " + bearer, "content-type": "application/json" }, body: JSON.stringify(body) });
  const read = async path => { const r = await call(path); assert.equal(r.status, 200); return r.json(); };
  const revert = "/runs/run1/revert";
  const diff = await read("/runs/run2/diff");
  assert.match(diff.diff, /two.ts/); assert.doesNotMatch(diff.diff, /one.ts/);
  assert.match((await read("/diff")).diff, /one.ts/);
  const first = await read(revert);
  assert.deepEqual(first.files, ["one.ts", "two.ts"]);
  for (const extra of [{ busy: true }, { shared: true }]) {
    scenario(extra.shared ? { ...extra, scope: project } : extra);
    assert.equal((await call(revert, first)).status, 503);
  }
  const link = join(root, "scope-link"); symlinkSync(project, link);
  scenario({ scope: link });
  assert.equal((await call("/runs/run2/diff")).status, 503);
  assert.equal((await call(revert, first)).status, 503);
  rmSync(link); scenario({});
  assert.equal((await call(revert, { ...first, path: project })).status, 422);
  writeFileSync(join(root, "later.txt"), "later edit");
  assert.equal((await call(revert, first)).status, 503);
  writeFileSync(join(root, ".gitignore"), "scratch.log\n");
  writeFileSync(join(root, "scratch.log"), "discarded after rules change");
  const confirmed = await read(revert);
  assert.deepEqual(confirmed.possiblyCleaned, ["scratch.log"]);
  assert.deepEqual(confirmed.files, [".gitignore", "later.txt", "one.ts", "two.ts"]);
  const response = await call(revert, confirmed);
  assert.equal(response.status, 200);
  const { requestId } = await response.json();
  let status;
  for (let i = 0; i < 60; i++) {
    status = (await read(revert + "/" + requestId)).status;
    if (status !== "pending") break;
    await delay(50);
  }
  assert.equal(status, "restored");
  assert.equal(readFileSync(join(root, "one.ts"), "utf8"), "original\n");
  assert.equal(existsSync(join(root, "two.ts")), false);
  assert.equal(existsSync(join(root, "later.txt")), false);
  assert.equal(existsSync(join(root, "scratch.log")), false);
  assert.equal(git(project, "status", "--porcelain"), "");
  assert.deepEqual((await read("/diff")).diff, "");
});
