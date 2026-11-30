import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, linkSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const thread = "a".repeat(64);
const hidden = "b".repeat(64);
const bearer = "cd".repeat(32);

test("the composer menus search only the thread's folder and list its provider commands", { timeout: 60000 }, async t => {
  const profile = mkdtempSync(join(tmpdir(), "arca-composer-"));
  const worktree = join(profile, "worktree");
  mkdirSync(join(worktree, "src"), { recursive: true });
  for (let i = 0; i < 60; i++) writeFileSync(join(worktree, "src/file" + i + ".ts"), "");
  writeFileSync(join(profile, "outside.txt"), "not in the worktree");
  const target = JSON.parse(execFileSync("cargo", ["metadata", "--format-version=1", "--no-deps"], { cwd: here })).target_directory;
  writeFileSync(join(profile, "memory-thread"), hidden);
  const binary = join(profile, "arca-harnessd");
  try { linkSync(join(target, "debug/arca-harnessd"), binary); }
  catch (e) { if (e.code !== "EXDEV") throw e; copyFileSync(join(target, "debug/arca-harnessd"), binary); }
  const daemon = spawn(binary, ["--desktop-chat", profile, join(here, "fixtures/phone-engine.mjs"), "fixture"], {
    env: { PATH: process.env.PATH, HOME: profile, TOKIO_WORKER_THREADS: "2", ARCA_FIXTURE_WORKTREE: realpathSync(worktree) },
    stdio: ["pipe", "pipe", "ignore"],
  });
  t.after(async () => {
    if (daemon.exitCode === null && daemon.signalCode === null) { const exited = once(daemon, "exit"); daemon.kill("SIGTERM"); await exited; }
    rmSync(profile, { recursive: true, force: true });
  });
  daemon.stdin.end(bearer);
  const [ready] = await once(createInterface({ input: daemon.stdout }), "line", { signal: AbortSignal.timeout(5000) });
  const origin = "http://127.0.0.1:" + /^listening (\d+)$/.exec(ready)[1];
  const get = (path, query) => fetch(origin + path + "?" + new URLSearchParams(query), { headers: { authorization: "Bearer " + bearer } });

  // Scoped and capped: the engine searched the thread's worktree, the climbing entry is gone,
  // and 60 matches come back as 50 with `truncated`.
  const all = await get("/v3/chat/composer/files", { threadId: thread, query: "" });
  assert.equal(all.status, 200);
  const found = await all.json();
  assert.equal(found.entries.length, 50);
  assert.equal(found.truncated, true);
  assert.ok(found.entries.every(e => e.path.startsWith("src/file") && e.kind === "file"));
  const one = await (await get("/v3/chat/composer/files", { threadId: thread, query: "file42" })).json();
  assert.deepEqual(one, { entries: [{ path: "src/file42.ts", kind: "file" }], truncated: false });
  assert.deepEqual((await (await get("/v3/chat/composer/files", { threadId: thread, query: "outside" })).json()).entries, []);

  // A path outside the folder is refused before the engine is asked; so is the hidden memory thread.
  for (const query of ["../outside.txt", "/etc/passwd", "src/../../outside.txt", "~/.ssh"]) {
    assert.equal((await get("/v3/chat/composer/files", { threadId: thread, query })).status, 503, query);
  }
  assert.equal((await get("/v3/chat/composer/files", { threadId: hidden, query: "" })).status, 503);
  // A new chat without a project has no folder to name files in.
  assert.deepEqual(await (await get("/v3/chat/composer/files", { query: "" })).json(), { entries: [], truncated: false });

  // The provider's commands and person-invocable skills, scanned for this thread's folder.
  const commands = await (await get("/v3/chat/composer/commands", { threadId: thread, provider: "codex" })).json();
  assert.deepEqual(commands, { provider: "codex", driver: "codex",
    commands: [{ name: "review", description: "Review " + realpathSync(worktree), hint: null }],
    skills: [{ name: "deploy", label: "Deploy", description: null }] });
});
