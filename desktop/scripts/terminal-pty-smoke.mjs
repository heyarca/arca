// Run with the packaged daemon and engine paths. No provider or account is required.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { randomBytes } from "node:crypto";
import { createInterface } from "node:readline";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";

const [daemon, engine] = process.argv.slice(2);
if (!daemon || !engine) throw new Error("Usage: node scripts/terminal-pty-smoke.mjs <daemon> <engine>");
const profile = await mkdtemp(join(tmpdir(), "arca-terminal-test-"));
const workspace = join(profile, "project");
const userHome = join(profile, "home");
await mkdir(workspace);
await mkdir(userHome);
const child = spawn(resolve(daemon), ["--desktop-chat", profile, resolve(engine), "local"], {
  env: { HOME: userHome, ZDOTDIR: userHome, PATH: "/usr/bin:/bin:/usr/sbin:/opt/homebrew/bin", SHELL: "/bin/sh", LANG: "en_US.UTF-8" },
  detached: true, stdio: ["pipe", "pipe", "inherit"],
});
const stopped = once(child, "exit");
const headers = { authorization: "Bearer " + randomBytes(32).toString("hex"), "content-type": "application/json" };
const sessions = [];
try {
  const ready = once(createInterface({ input: child.stdout }), "line", { signal: AbortSignal.timeout(20000) });
  child.stdin.end(headers.authorization.slice(7));
  const [line] = await ready;
  assert.match(line, /^listening \d+$/);
  const base = "http://127.0.0.1:" + line.split(" ")[1] + "/v3/chat";
  const post = async (path, data) => {
    const r = await fetch(base + path, { method: "POST", headers, body: JSON.stringify(data), signal: AbortSignal.timeout(60000) });
    assert.equal(r.status, 200, path);
    return r.json();
  };
  const project = await post("/projects", { path: workspace });
  const path = "/terminal/" + encodeURIComponent("project:" + project.id);
  const attach = async (slot, resume = false) => {
    const cancel = new AbortController();
    sessions.push(cancel);
    const response = await fetch(base + path + "/stream?cols=80&rows=24&slot=" + slot + "&resume=" + resume, {
      headers, signal: AbortSignal.any([cancel.signal, AbortSignal.timeout(60000)]),
    });
    assert.equal(response.status, 200);
    const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
    let buffer = "";
    const next = async predicate => {
      for (;;) {
        const boundary = buffer.indexOf("\n\n");
        if (boundary < 0) {
          const { value, done } = await reader.read();
          assert.ok(!done, "terminal stream ended early");
          buffer += value || "";
          continue;
        }
        const event = buffer.slice(0, boundary);
        buffer = buffer.slice(boundary + 2);
        const data = event.split("\n").find(row => row.startsWith("data: "));
        if (!data) continue;
        const frame = JSON.parse(data.slice(6));
        if (predicate(frame)) return frame;
      }
    };
    const { snapshot } = await next(frame => frame.snapshot?.status === "running");
    assert.equal(snapshot.cwd.replace(/^\/private\/var\//, "/var/"), workspace.replace(/^\/private\/var\//, "/var/"));
    assert.ok(snapshot.pid > 1);
    return { pid: snapshot.pid, next, cancel };
  };
  const first = await attach(0);
  const second = await attach(1);
  assert.notEqual(first.pid, second.pid);
  const ninth = await fetch(base + path + "/stream?cols=80&rows=24&slot=8", { headers });
  assert.ok(!ninth.ok);
  first.cancel.abort();
  const restored = await attach(0, true);
  assert.equal(restored.pid, first.pid);
  await post(path + "/close", { slot: 1 });
  for (let i = 0; i < 100; i++) {
    try { process.kill(second.pid, 0); } catch (e) { if (e.code === "ESRCH") break; throw e; }
    await delay(30);
  }
  assert.throws(() => process.kill(second.pid, 0), { code: "ESRCH" });
  process.kill(first.pid, 0);
  await post(path + "/write", { slot: 0, data: "printf '\\101\\122\\103\\101\\012'\n" });
  await restored.next(frame => frame.type === "output" && frame.data.includes("ARCA"));
  const replacement = await attach(1);
  assert.notEqual(replacement.pid, second.pid);
  await post(path + "/close", { slot: 1 });
  await post(path + "/close", { slot: 0 });
  console.log("PASS: independent PTYs, project cwd, slot cap, reattach, close, surviving sibling, slot reuse");
} finally {
  for (const session of sessions) session.abort();
  try { process.kill(-child.pid, "SIGTERM"); } catch (e) { if (e.code !== "ESRCH") throw e; }
  await stopped;
  await rm(profile, { recursive: true, force: true, maxRetries: 12, retryDelay: 200 });
}
