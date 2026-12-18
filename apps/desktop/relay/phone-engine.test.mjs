import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { on, once } from "node:events";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import WebSocket from "ws";

const fixture = fileURLToPath(new URL("fixtures/phone-engine.mjs", import.meta.url));
const threadId = "a".repeat(64);

test("phone engine force-stop honors the optional run guard and interrupts matching work", { timeout: 8000 }, async t => {
  const profile = mkdtempSync(join(tmpdir(), "arca-force-stop-"));
  const engine = spawn(process.execPath, [fixture], { stdio: ["pipe", "pipe", "inherit"] });
  const exited = once(engine, "exit");
  let ws;
  t.after(async () => {
    ws?.terminate();
    engine.kill();
    try { await exited; } finally { rmSync(profile, { recursive: true, force: true }); }
  });
  const ready = once(createInterface({ input: engine.stdout }), "line", { signal: t.signal });
  engine.stdin.end(JSON.stringify({ port: 0, t3Home: profile }));
  const [port] = await ready;
  assert.match(port, /^\d+$/);

  ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
  const messages = on(ws, "message", { signal: t.signal, close: ["close"] });
  await once(ws, "open", { signal: t.signal });
  let nextId = 0;
  function send(tag, payload) {
    const id = String(++nextId);
    ws.send(JSON.stringify({ _tag: "Request", id, tag, payload, headers: [] }));
    return id;
  }
  async function readFrame(match) {
    for (let frame = await messages.next(); !frame.done; frame = await messages.next()) {
      const decoded = JSON.parse(frame.value[0]);
      if (match(decoded)) return decoded;
    }
    assert.fail("fixture closed before the expected frame");
  }
  async function rpc(tag, payload) {
    const id = send(tag, payload);
    return (await readFrame(f => f._tag === "Exit" && f.requestId === id)).exit;
  }
  const stop = payload => rpc("orchestration.forceStopThread", payload);
  const success = { _tag: "Success", value: { outcome: "released", sharedWithThreadIds: [] } };
  const failure = error => ({ _tag: "Failure", cause: [{ _tag: "Fail", error: {
    _tag: "OrchestrationV2ForceStopThreadError", ...error
  } }] });
  const missingThread = "c".repeat(64);
  assert.deepEqual(await stop({ threadId }), success, "an existing thread can have no active or settled run");
  assert.deepEqual(await stop({ threadId: missingThread }), failure({ threadId: missingThread }));

  const watch = send("orchestration.subscribeThread", { threadId, requestCompletionMarker: true });
  const chunk = match => readFrame(f => f._tag === "Chunk" && f.requestId === watch && f.values.some(match));
  await chunk(v => v.kind === "synchronized");
  const messageId = "fixture-question";
  const runId = "run:" + messageId;
  assert.equal((await rpc("orchestration.dispatchCommand", { type: "message.dispatch", threadId,
    messageId, text: "Ask a question", attachments: [], dispatchMode: { type: "start_immediately" } }))._tag, "Success");
  await chunk(v => v.event?.type === "runtime-request.updated" && v.event.payload.id === messageId + "-user_input");

  const projection = async () => {
    const response = await fetch(`http://127.0.0.1:${port}/api/orchestration/thread/${threadId}`, {
      headers: { Authorization: "Bearer fixture" }, signal: t.signal
    });
    assert.equal(response.status, 200);
    return (await response.json()).projection;
  };
  assert.deepEqual(await stop({ threadId, runId: "run:superseded" }), failure({ threadId, reason: "superseded" }));
  assert.equal((await projection()).runs[0].status, "running");

  // A stop settles the pending question and unblocks the execution waiting for it.
  // The next request on this socket runs after that continuation had a chance to finish.
  const stopId = send("orchestration.forceStopThread", { threadId, runId });
  await chunk(v => v.event?.type === "run.updated" && v.event.payload.id === runId && v.event.payload.status === "interrupted");
  assert.deepEqual((await readFrame(f => f._tag === "Exit" && f.requestId === stopId)).exit, success);
  assert.deepEqual(await stop({ threadId, runId }), success, "the interrupted run is the latest non-queued run");
  const settled = await projection();
  assert.deepEqual(settled.runs.map(r => [r.id, r.status]), [[runId, "interrupted"]]);
  assert.deepEqual(settled.runtimeRequests.map(r => [r.id, r.status]), [[messageId + "-user_input", "cancelled"]]);
  assert.equal(settled.messages.find(m => m.role === "assistant").text, "");
});
