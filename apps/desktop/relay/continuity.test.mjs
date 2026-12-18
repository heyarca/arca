import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync, randomUUID } from "node:crypto";
import { once } from "node:events";
import { copyFileSync, linkSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { Miniflare } from "miniflare";
import WebSocket from "ws";

const here = dirname(fileURLToPath(import.meta.url));
const thread = "a".repeat(64);
const memory = "b".repeat(64);
const final = "A".repeat(59) + "!";
const bearer = "ac".repeat(32);

async function until(label, fn) {
  const end = Date.now() + 12000;
  while (Date.now() < end) {
    const value = await fn();
    if (value) return value;
    await delay(25);
  }
  throw new Error("Timed out waiting for " + label);
}

test("real desktop daemon continues a project chat across a lost Mac connection", { timeout: 60000 }, async t => {
  const profile = mkdtempSync(join(tmpdir(), "arca-phone-"));
  const meter = [];
  const pushes = [];
  const sockets = [];
  let daemon;
  const relay = new Miniflare({
    host: "127.0.0.1", modules: true, modulesRoot: here, scriptPath: join(here, "fixtures/metered-worker.mjs"),
    modulesRules: [{ type: "ESModule", include: ["**/*.mjs"] }], compatibilityDate: "2026-02-01",
    durableObjects: { ACCOUNTS: { className: "Account", useSQLite: true }, INSTALLS: { className: "Install", useSQLite: true } },
    bindings: { IDENTITY_ORIGIN: "https://identity.invalid", APNS_TOPIC: "fixture", APNS_TEAM_ID: "test", APNS_KEY_ID: "test",
      APNS_PRIVATE_KEY: generateKeyPairSync("ec", { namedCurve: "prime256v1" }).privateKey.export({ type: "pkcs8", format: "pem" }) },
    serviceBindings: { METER: req => { meter.push(new URL(req.url).pathname); return new Response(); } },
    outboundService: async req => {
      if (req.url === "https://identity.invalid/api/arca/me") {
        const device = ["phone", "mac"].find(id => req.headers.get("x-arca-device") === "d1." + id + ".sig");
        return device ? Response.json({ linked: true, userId: "fixture", deviceId: device }) : new Response(null, { status: 401 });
      }
      assert.equal(req.url, "https://api.sandbox.push.apple.com/3/device/" + "ab".repeat(32));
      pushes.push(await req.json());
      return new Response(null, { headers: { "apns-id": "stub" } });
    }
  });
  t.after(async () => {
    for (const ws of sockets) ws.terminate();
    if (daemon && daemon.exitCode === null && daemon.signalCode === null) {
      const exited = once(daemon, "exit");
      daemon.kill("SIGTERM");
      await exited;
    }
    try { await relay.dispose(); } finally { rmSync(profile, { recursive: true, force: true }); }
  });

  const origin = (await relay.ready).origin;
  const wsBase = origin.replace(/^http:/, "ws:");
  const target = JSON.parse(execFileSync("cargo", ["metadata", "--format-version=1", "--no-deps"], { cwd: here })).target_directory;
  writeFileSync(join(profile, "memory-thread"), memory);
  const binary = join(profile, "arca-harnessd");
  try {
    linkSync(join(target, "debug/arca-harnessd"), binary);
  } catch (e) {
    if (e.code !== "EXDEV") throw e;
    copyFileSync(join(target, "debug/arca-harnessd"), binary);
  }
  // Talk resolves its helper beside the daemon. Stage only test binaries in this profile.
  copyFileSync(join(here, "fixtures/voice-helper.mjs"), join(profile, "arca-talk-model"));
  daemon = spawn(binary, ["--desktop-chat", profile, join(here, "fixtures/phone-engine.mjs"), "fixture"], {
    env: { PATH: process.env.PATH, HOME: profile, ARCA_PHONE_RELAY_WSS: wsBase + "/host", TOKIO_WORKER_THREADS: "2" },
    stdio: ["pipe", "pipe", "pipe"]
  });
  let skippedExtractions = 0;
  createInterface({ input: daemon.stderr }).on("line", line => {
    if (line === "Arca memory: extraction skipped (this engine cannot run memory jobs with all tools disabled)") {
      skippedExtractions++;
    } else if (/Arca chat stream interrupted|Unexpected fixture RPC/.test(line)) {
      t.diagnostic(line);
    }
  });
  daemon.stdin.end(bearer);
  const lines = createInterface({ input: daemon.stdout });
  const desktopAlerts = [];
  lines.on("line", line => { if (line.startsWith("chat-event ")) desktopAlerts.push(JSON.parse(line.slice(11))); });
  const [ready] = await once(lines, "line", { signal: AbortSignal.timeout(5000) });
  const port = /^listening (\d+)$/.exec(ready)?.[1];
  assert.ok(port);
  const localResponse = async (path, body) => {
    const response = await fetch("http://127.0.0.1:" + port + path, {
      method: body === undefined ? "GET" : "POST",
      headers: { authorization: "Bearer " + bearer, "content-type": "application/json" }, body: JSON.stringify(body)
    });
    assert.ok(response.ok, path + " " + response.status);
    return response;
  };
  const local = async (path, body) => {
    const response = await localResponse(path, body);
    return response.status === 204 ? null : response.json();
  };
  const phoneHeaders = { "x-arca-device": "d1.phone.sig" };
  const http = (path, options) => fetch(origin + path, { headers: phoneHeaders, ...options });
  const namespace = await relay.getDurableObjectNamespace("ACCOUNTS");
  const object = namespace.get(namespace.idFromName("fixture"));
  const jobs = async () => (await object.fetch("http://test/test/jobs")).json();
  const count = path => meter.filter(entry => entry === path).length;
  const report = (label, start) => {
    const entries = meter.slice(start);
    const upgrades = entries.filter(entry => entry.startsWith("/upgrade/")).length;
    const frames = entries.filter(entry => entry.startsWith("/frame/")).length;
    t.diagnostic(`${label}: ${upgrades} upgrades + ${frames} inbound WS frames / 20 = ${upgrades + frames / 20} DO requests (WS only)`);
    const http = entries.filter(entry => entry.startsWith("/http/")).length;
    const installs = entries.filter(entry => entry.startsWith("/install/")).length;
    const alarms = entries.filter(entry => entry === "/alarm").length;
    t.diagnostic(`  + ${http} Account HTTP + ${installs} Install calls + ${alarms} alarms = ${upgrades + frames / 20 + http + installs + alarms} DO requests before job expiry`);
    return entries;
  };
  async function connect() {
    const ws = new WebSocket(wsBase + "/phone?host=mac", { headers: phoneHeaders });
    sockets.push(ws);
    const frames = [];
    ws.on("message", data => frames.push(JSON.parse(data)));
    await once(ws, "open", { signal: AbortSignal.timeout(5000) });
    return {
      ws,
      send(type, body = {}) {
        const request = randomUUID();
        ws.send(JSON.stringify({ type, request, ...body }));
        return request;
      },
      read: async (request, type) => until(type, () => {
        const index = frames.findIndex(f => f.request === request);
        if (index < 0) return;
        const [frame] = frames.splice(index, 1);
        assert.equal(frame.type, type);
        return frame;
      })
    };
  }

  // Older list caches can predate creation of the memory-thread marker.
  writeFileSync(join(profile, "thread-list.json"), JSON.stringify([
    { id: thread, title: "Project chat" }, { id: memory, title: "Arca memory" }
  ]));
  assert.deepEqual(await local("/v3/chat/threads"), [{ id: thread, title: "Project chat" }]);

  // Prove the fixture actually populates each desktop projection before checking the phone allowlist.
  await local("/v3/gestures", { kind: "reaction", commandId: "fixture-like", collectionId: "chat",
    target: { threadId: thread, messageId: "spoken" }, operation: "add", emoji: "like" });
  const desktop = await local("/v3/chat/threads/" + thread);
  assert.equal(desktop.projectId, "project-private");
  assert.equal(desktop.worktreePath, "/private/test-worktree");
  assert.equal(desktop.activity[0].hasOutput, true);
  assert.equal(desktop.activity[0].output, undefined, "the snapshot omits private command output");
  const work = await local("/v3/chat/threads/" + thread + "/work/tool");
  assert.equal(work.output, "private file contents");
  assert.equal(desktop.changes[0].path, "private-file");
  assert.equal(desktop.reactions.spoken, "like");

  await local("/phone-link/session", { account: "fixture", token: "d1.mac.sig" });
  await until("Mac upgrade", () => count("/upgrade/host"));
  assert.deepEqual(await (await http("/hosts")).json(), ["mac"]);
  assert.equal((await http("/push", { method: "PUT", body: JSON.stringify({ token: "ab".repeat(32), sandbox: true }) })).status, 200);
  const talk = await local("/v3/chat/talk/sessions", {});
  assert.match(talk.id, /^[a-f0-9]{64}$/);
  const talkPath = "/v3/chat/talk/sessions/" + talk.id;
  const voiceReply = await (await localResponse(talkPath + "/messages", { text: "Private voice utterance" })).text();
  assert.match(voiceReply, /event: text\ndata: "Private voice reply"/);
  assert.match(voiceReply, /event: done/);
  await local(talkPath + "/close", {});
  assert.deepEqual(desktopAlerts, [], "Talk must not emit desktop notifications");
  let phone = await connect();
  const list = await phone.read(phone.send("list", { details: true }), "threads");
  assert.deepEqual(list.threads, [{ id: thread, title: "Project chat", projectId: "project-private",
    projectTitle: "Fixture project", updatedAt: "2026-12-01T10:00:00.000Z", status: null, tier: 3,
    pinned: false, main: false, provider: "fixture", model: "fixture" }]);
  // The iPhone opens a fresh socket when the selection changes from the list to a thread.
  const leftList = once(phone.ws, "close", { signal: AbortSignal.timeout(5000) });
  phone.ws.close(1000);
  await leftList;
  phone = await connect();
  let id = phone.send("open", { thread });
  const first = await phone.read(id, "snapshot");
  assert.notEqual(first.channel, list.channel);
  assert.deepEqual(first, { channel: first.channel, request: id, type: "snapshot",
    messages: [{ id: "spoken", role: "user", text: "A transcribed Talk turn" }] });
  assert.deepEqual(await jobs(), []);
  assert.equal(count("/frame/mac/event"), 0);
  assert.deepEqual(pushes, []);
  report("discover, connect, list, open", 0);

  const expectedPush = { aps: { alert: { title: "Arca · Run finished" }, sound: "default" }, host: "mac", thread, account: "fixture" };
  const finish = async (request, total) => {
    await until("memory tool policy applied", () => skippedExtractions === total);
    await until("APNs alert", () => pushes.length >= total);
    const actual = await jobs();
    assert.ok(actual.includes("job:mac:run:" + request));
    assert.equal(actual.length, total, "a hidden extraction must not enqueue a second job");
    assert.deepEqual(pushes, Array(total).fill(expectedPush));
  };
  let start = meter.length;
  id = phone.send("send", { thread, text: "Connected turn", details: true });
  await phone.read(id, "accepted");
  assert.equal((await phone.read(id, "reply")).text, "A");
  assert.equal((await phone.read(id, "reply")).text, final);
  await phone.read(id, "done");
  await phone.read(phone.send("open", { thread, details: true }), "snapshot");
  await finish(id, 1);
  const live = report("connected turn (60 engine revisions)", start);
  assert.deepEqual(live.filter(p => p.startsWith("/frame/mac/")).sort(),
    ["/frame/mac/accepted", "/frame/mac/done", "/frame/mac/event", "/frame/mac/reply", "/frame/mac/reply", "/frame/mac/snapshot"]);

  start = meter.length;
  id = phone.send("send", { thread, text: "Disconnect this turn" });
  await phone.read(id, "accepted");
  assert.equal((await phone.read(id, "reply")).text, "A");
  const closed = once(phone.ws, "close", { signal: AbortSignal.timeout(5000) });
  await object.fetch("http://test/test/cut");
  const [code, reason] = await closed;
  assert.equal(code, 1001);
  assert.equal(reason.toString(), "Mac offline");
  assert.deepEqual(await (await http("/hosts")).json(), []);
  writeFileSync(join(profile, "engine/finish-" + id), "");
  await until("offline turn persisted and extraction declined", () => skippedExtractions === 2);
  await until("Mac reconnect", () => count("/upgrade/host") === 2);
  phone = await connect();
  const recovered = await phone.read(phone.send("open", { thread }), "snapshot");
  assert.deepEqual(recovered.messages.slice(-2), [
    { id, role: "user", text: "Disconnect this turn" }, { id: "answer-" + id, role: "assistant", text: final }
  ]);
  assert.equal(recovered.messages.length, 5, "recovery reopens the thread without resending");
  await finish(id, 2);
  report("interrupted turn and recovery (60 engine revisions)", start);

  start = meter.length;
  id = phone.send("send", { thread, text: "Disconnect until reopened" });
  await phone.read(id, "accepted");
  assert.equal((await phone.read(id, "reply")).text, "A");
  const lost = once(phone.ws, "close", { signal: AbortSignal.timeout(5000) });
  await object.fetch("http://test/test/cut");
  assert.equal((await lost)[1].toString(), "Mac offline");
  await until("second Mac reconnect", () => count("/upgrade/host") === 3);
  phone = await connect();
  const reopened = phone.send("open", { thread });
  assert.equal((await phone.read(reopened, "snapshot")).messages.at(-1).text, "A");
  writeFileSync(join(profile, "engine/finish-" + id), "");
  const complete = await phone.read(reopened, "snapshot");
  assert.equal(complete.messages.at(-1).text, final);
  assert.equal(complete.messages.length, 7);
  await finish(id, 3);
  report("reopen before completion (60 engine revisions)", start);

  start = meter.length;
  for (const type of ["open", "send"]) {
    const hiddenRequest = phone.send(type, { thread: memory, text: "private" });
    const denied = await phone.read(hiddenRequest, "error");
    assert.deepEqual(Object.keys(denied).sort(), ["channel", "request", "type"]);
  }
  report("hidden thread read and send denied", start);
  assert.equal(desktopAlerts.length, 3);
  assert.ok(desktopAlerts.every(a => a.kind === "finished" && a.thread === thread));

  const active = phone.send("send", { thread, text: "Disconnect only after follow-ups" });
  await phone.read(active, "accepted");
  assert.equal((await phone.read(active, "reply")).text, "A");
  const path = "/v3/chat/threads/" + thread;
  const followUp = async (text, dispatchMode) => {
    const messageId = randomUUID();
    const res = await localResponse(path + "/messages", { messageId, text, dispatchMode });
    assert.equal(res.status, 202);
    return messageId;
  };
  const queued = await followUp("Next instruction", { type: "queue_after_active" });
  const cancel = await followUp("Remove this one", { type: "queue_after_active" });
  const steer = await followUp("Adjust the current instruction", { type: "steer_active", targetRunId: "run:" + active });
  const before = await local(path);
  assert.equal(before.activeRunId, "run:" + active);
  assert.equal(before.messages.find(m => m.id === queued).delivery, "queued");
  assert.equal(before.messages.find(m => m.id === steer).delivery, "steered");
  await local(path + "/queue/run:" + queued, { type: "edit", text: "Edited next instruction" });
  await local(path + "/queue/run:" + cancel, { type: "cancel" });
  const queuedPhone = await phone.read(phone.send("open", { thread }), "snapshot");
  assert.deepEqual(queuedPhone.messages.find(m => m.id === queued), { id: queued, role: "user", text: "Edited next instruction" });
  assert.ok(!queuedPhone.messages.some(m => m.id === cancel));
  assert.deepEqual(queuedPhone.messages.find(m => m.id === steer), { id: steer, role: "user", text: "Adjust the current instruction" });
  writeFileSync(join(profile, "engine/finish-" + active), "");
  await phone.read(active, "reply");
  await phone.read(active, "done");
  const after = await until("queued run automatically completed", async () => {
    const snapshot = await local(path);
    return snapshot.messages.some(m => m.id === "answer-" + queued && m.markdown === final) && snapshot;
  });
  assert.equal(after.messages.find(m => m.id === queued).delivery, undefined);
  assert.equal(after.messages.filter(m => m.id === "answer-" + steer || m.id === "answer-" + cancel).length, 0);
  assert.equal(after.activeRunId, null);

  // Use the enhanced iOS wire format on an already open thread, including side requests
  // that must not cancel the subscription while a question is pending.
  await until("queue completion notifications", async () => (await jobs()).length === pushes.length);
  const watch = phone.send("open", { thread, details: true });
  assert.deepEqual((await phone.read(watch, "snapshot")).pendingQuestions, []);
  const messageId = randomUUID();
  const reply = (await localResponse(path + "/messages", { messageId, text: "Ask a question" })).text();
  const [question] = (await phone.read(watch, "questions")).pendingQuestions;
  assert.equal(question.requestId, messageId + "-user_input");
  assert.equal(question.questions[0].options[0].value, "all");
  const answer = { question: question.requestId, answers: { scope: "custom scope" } };
  for (const [op, body] of [
    ["answer", { ...answer, thread: memory }],
    ["answer", { ...answer, thread, question: messageId + "-command" }],
    ["answer", { ...answer, thread, answers: {} }],
    ["thumbnail", { thread, file: "unknown" }],
  ]) await phone.read(phone.send(op, body), "error");
  // Reopening the thread recovers the unanswered card without re-dispatch.
  const opened = phone.send("open", { thread, details: true });
  assert.deepEqual((await phone.read(opened, "snapshot")).pendingQuestions, [question]);
  await phone.read(phone.send("answer", { thread, ...answer }), "answered");
  // Desktop starts wait for explicit approval. The older phone send below still auto-declines.
  for (const kind of ["command", "file-change"]) {
    const requestId = messageId + "-" + kind;
    await until("desktop " + kind + " approval", () => desktopAlerts.some(event =>
      event.kind === "approval" && event.thread === thread && event.id === requestId));
    const { pendingApprovals } = await local(path);
    assert.deepEqual(pendingApprovals.map(card => [card.requestId, card.kind]), [[requestId, kind]]);
    await local(path + "/approvals/" + requestId, { decision: "decline" });
  }
  assert.match(await reply, /event: done/);
  await phone.read(phone.send("answer", { thread, ...answer }), "error");
  assert.deepEqual((await local(path)).pendingQuestions, []);
  assert.ok(desktopAlerts.some(a => a.kind === "question" && a.id === question.requestId));

  // The other entry point is a turn started from the phone. Measure until all
  // four synthetic alerts (input, command, file-change, finish) have reached the stub.
  await until("settled question pushes", async () => (await jobs()).includes("job:mac:run:" + messageId) && (await jobs()).length === pushes.length);
  const beforePushes = pushes.length;
  start = meter.length;
  const phoneTurn = phone.send("send", { thread, text: "Ask a question", details: true });
  await phone.read(phoneTurn, "accepted");
  const card = (await phone.read(phoneTurn, "questions")).pendingQuestions[0];
  await phone.read(phone.send("answer", { thread, question: card.requestId, answers: answer.answers }), "answered");
  await until("phone-initiated question run completes", async () => (await local(path)).messages.some(m => m.id === "answer-" + phoneTurn && m.markdown === final));
  await until("four fixture push deliveries", () => pushes.length === beforePushes + 4);
  const resync = phone.send("open", { thread, details: true });
  assert.deepEqual((await phone.read(resync, "snapshot")).pendingQuestions, []);
  report("phone question turn, answer, final reopen and four alerts", start);

  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGN44CQOAAM/ATqq4RAGAAAAAElFTkSuQmCC", "base64");
  const upload = await fetch("http://127.0.0.1:" + port + "/v3/chat/attachments?type=image&name=Photo.png&mimeType=image%2Fpng", {
    method: "POST", headers: { authorization: "Bearer " + bearer, "content-type": "application/octet-stream" }, body: png
  });
  assert.equal(upload.status, 200);
  const photo = randomUUID();
  assert.match(await (await localResponse(path + "/messages", { messageId: photo, text: "", attachments: [await upload.json()] })).text(), /event: done/);
  const photoRow = (await phone.read(phone.send("open", { thread, details: true }), "snapshot")).messages.find(m => m.id === photo);
  assert.equal(photoRow.text, "");
  assert.equal(photoRow.attachments[0].name, "Photo.png");
  const file = photoRow.attachments[0].id;
  await phone.read(phone.send("thumbnail", { thread: memory, file }), "error");
  await until("photo alert delivered", async () => (await jobs()).includes("job:mac:run:" + photo) && (await jobs()).length === pushes.length);
  start = meter.length;
  const thumb = await phone.read(phone.send("thumbnail", { thread, file }), "thumbnail");
  assert.ok(Buffer.byteLength(JSON.stringify(thumb)) <= 64 * 1024);
  assert.deepEqual([...Buffer.from(thumb.data, "base64").subarray(0, 3)], [255, 216, 255]);
  const thumbEntries = report("one thumbnail", start);
  assert.equal(thumbEntries.filter(e => e.startsWith("/frame/")).length, 2);

  start = meter.length;
  const revoked = once(phone.ws, "close", { signal: AbortSignal.timeout(5000) });
  assert.equal((await http("/revoke?device=mac", { method: "DELETE" })).status, 200);
  const [revokedCode, revokedReason] = await revoked;
  assert.equal(revokedCode, 1001);
  assert.equal(revokedReason.toString(), "Mac offline");
  assert.deepEqual(await (await http("/hosts")).json(), []);
  // Both transports have closed. Probe with the same credential without waiting for host jitter.
  await until("revoked host closed", () => meter.filter(path => path.startsWith("/closed/mac/")).length === 3);
  const deniedUpgrade = await relay.dispatchFetch(origin + "/host", {
    headers: { Upgrade: "websocket", "x-arca-device": "d1.mac.sig" }
  });
  assert.equal(deniedUpgrade.status, 403);
  report("revoke", start);
  const rpcCalls = readFileSync(join(profile, "engine/rpc-calls.jsonl"), "utf8").trimEnd().split("\n").map(line => JSON.parse(line));
  assert.deepEqual(rpcCalls.filter(call => call.tag === "orchestration.forceStopThread"), [],
    "relay disconnects and ordinary queue operations must not force-stop engine runs");
  t.diagnostic("Desktop queue, edit, cancel and steer preserved the phone snapshot and active reply stream.");
});
