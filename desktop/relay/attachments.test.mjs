import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { copyFileSync, linkSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const thread = "a".repeat(64);
const bearer = "ac".repeat(32);
// A 1x1 PNG: real image bytes, synthetic content.
const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");

test("the desktop daemon uploads attachments and dispatches them now and queued", { timeout: 60000 }, async t => {
  const profile = mkdtempSync(join(tmpdir(), "arca-attach-"));
  const target = JSON.parse(execFileSync("cargo", ["metadata", "--format-version=1", "--no-deps"], { cwd: here })).target_directory;
  writeFileSync(join(profile, "memory-thread"), "b".repeat(64));
  const binary = join(profile, "arca-harnessd");
  try { linkSync(join(target, "debug/arca-harnessd"), binary); }
  catch (e) { if (e.code !== "EXDEV") throw e; copyFileSync(join(target, "debug/arca-harnessd"), binary); }
  const daemon = spawn(binary, ["--desktop-chat", profile, join(here, "fixtures/phone-engine.mjs"), "fixture"], {
    env: { PATH: process.env.PATH, HOME: profile, TOKIO_WORKER_THREADS: "2" }, stdio: ["pipe", "pipe", "ignore"],
  });
  t.after(async () => {
    if (daemon.exitCode === null && daemon.signalCode === null) { const exited = once(daemon, "exit"); daemon.kill("SIGTERM"); await exited; }
    rmSync(profile, { recursive: true, force: true });
  });
  daemon.stdin.end(bearer);
  const [ready] = await once(createInterface({ input: daemon.stdout }), "line", { signal: AbortSignal.timeout(5000) });
  const origin = "http://127.0.0.1:" + /^listening (\d+)$/.exec(ready)[1];
  const call = (path, body, type = "application/json") => fetch(origin + path, {
    method: body === undefined ? "GET" : "POST", headers: { authorization: "Bearer " + bearer, "content-type": type },
    body: type === "application/json" && body !== undefined ? JSON.stringify(body) : body,
  });
  const upload = async (type, name, mimeType, bytes) => {
    const res = await call("/v3/chat/attachments?" + new URLSearchParams({ type, name, mimeType }), bytes, "application/octet-stream");
    assert.equal(res.status, 200, name);
    return res.json();
  };
  const path = "/v3/chat/threads/" + thread;
  const detail = async () => (await call(path)).json();

  // Over the T3 limits or with an unsupported type: refused before anything reaches the engine.
  assert.equal((await call("/v3/chat/attachments?type=image&name=a.heic&mimeType=image%2Fheic", png, "application/octet-stream")).status, 503);
  assert.equal((await call("/v3/chat/attachments?type=file&name=empty.txt&mimeType=text%2Fplain", Buffer.alloc(0), "application/octet-stream")).status, 503);
  assert.equal((await call("/v3/chat/attachments?type=file&name=big.bin&mimeType=application%2Foctet-stream", Buffer.alloc(50 * 1024 * 1024 + 1), "application/octet-stream")).status, 413);

  const image = await upload("image", "Screenshot.png", "image/png", png);
  assert.deepEqual({ ...image, id: undefined }, { type: "image", id: undefined, name: "Screenshot.png", mimeType: "image/png", sizeBytes: png.length });
  assert.match(image.id, /^pending-[0-9a-f-]{36}$/);
  // A stored or invented id is never dispatched.
  const forged = await call(path + "/messages", { text: "x", messageId: randomUUID(), attachments: [{ ...image, id: thread + "-" + randomUUID() }] });
  assert.equal(forged.status, 503);

  // Immediately: the image alone is a message.
  const first = randomUUID();
  const sent = await call(path + "/messages", { text: "", messageId: first, attachments: [image] });
  assert.equal(sent.status, 200);
  assert.match(await sent.text(), /event: done/);
  const stored = (await detail()).messages.find(m => m.id === first);
  assert.equal(stored.attachments.length, 1);
  assert.deepEqual({ ...stored.attachments[0], id: undefined }, { ...image, id: undefined });
  const served = await call(path + "/attachments/" + stored.attachments[0].id);
  assert.equal(served.status, 200);
  assert.equal(served.headers.get("content-type"), "image/png");
  assert.deepEqual(Buffer.from(await served.arrayBuffer()), png);
  assert.equal((await call(path + "/attachments/" + thread + "-missing")).status, 503);

  // Queued behind a running turn: the follow-up keeps its attachments.
  const active = randomUUID();
  const running = call(path + "/messages", { text: "Disconnect while a file is queued", messageId: active });
  for (let i = 0; i < 200 && (await detail()).activeRunId == null; i++) await delay(25);
  const note = await upload("file", "notes.md", "text/markdown", Buffer.from("# notes\n"));
  assert.match(note.id, /^pending-[0-9a-f-]{36}-md$/);
  const queued = randomUUID();
  const accepted = await call(path + "/messages", { text: "Then read this", messageId: queued, dispatchMode: { type: "queue_after_active" }, attachments: [note] });
  assert.equal(accepted.status, 202);
  const waiting = (await detail()).messages.find(m => m.id === queued);
  assert.equal(waiting.delivery, "queued");
  assert.deepEqual(waiting.attachments.map(a => [a.type, a.name, a.mimeType, a.sizeBytes]), [["file", "notes.md", "text/markdown", 8]]);
  // A file is not an image the daemon serves.
  assert.equal((await call(path + "/attachments/" + waiting.attachments[0].id)).status, 503);
  writeFileSync(join(profile, "engine/finish-" + active), "");
  await (await running).text();
});
