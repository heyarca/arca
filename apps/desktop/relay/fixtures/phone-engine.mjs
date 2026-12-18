#!/usr/bin/env node
// Loopback T3 fixture. The daemon owns the real history projection, SSE mapper and relay client.
import { createHmac, randomUUID } from "node:crypto";
import { appendFileSync, mkdirSync, readFileSync, existsSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { WebSocketServer } from "ws";

const boot = JSON.parse(readFileSync(0, "utf8"));
const project = "project-private";
const visible = "a".repeat(64);
const hidden = "b".repeat(64);
const thread = id => ({ id, projectId: project, updatedAt: "2026-12-01T10:00:00.000Z", title: id === visible ? "Project chat" : "Arca memory",
  worktreePath: process.env.ARCA_FIXTURE_WORKTREE ?? "/private/test-worktree", modelSelection: { instanceId: "fixture", model: "fixture" },
  runtimeMode: "approval-required" });
const state = new Map([visible, hidden].map(id => [id, { thread: thread(id), runs: [], messages: [],
  turnItems: [], checkpoints: [] }]));
const view = state.get(visible);
view.messages.push({ id: "spoken", role: "user", text: "A transcribed Talk turn" });
view.turnItems.push({ id: "tool", type: "command_execution", input: "cat private-file",
  output: "private file contents", status: "completed" });
view.checkpoints.push({ status: "ready", files: [{ path: "private-file", additions: 4, deletions: 1 }] });

// T3's signed attachment upload: createUploadUrl issues a pending id, the POST stores its bytes,
// and message.dispatch claims them into the thread's attachment store.
const uploads = new Map();
const uploaded = new Map();
function claim(threadId, attachments) {
  return attachments.map(a => {
    const bytes = uploaded.get(a.id);
    if (!a.id.startsWith("pending-") || bytes?.length !== a.sizeBytes) throw new Error("unclaimable attachment " + a.id);
    const id = a.id.replace(/^pending/, threadId);
    const dir = join(boot.t3Home, "userdata/attachments");
    mkdirSync(dir, { recursive: true });
    const ext = a.type === "image" ? { "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp" }[a.mimeType] : "bin";
    writeFileSync(join(dir, id + "." + ext), bytes);
    return { ...a, id };
  });
}

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://fixture");
  if (url.pathname === "/.well-known/t3/desktop-readiness") {
    return res.end(createHmac("sha256", boot.desktopReadinessSecret)
      .update("t3-desktop-readiness:" + url.searchParams.get("challenge")).digest("hex"));
  }
  if (url.pathname === "/oauth/token") return res.end(JSON.stringify({ access_token: "fixture" }));
  if (req.headers.authorization !== "Bearer fixture") { res.writeHead(401); return res.end(); }
  if (req.method === "POST" && url.pathname.startsWith("/api/attachments/upload/")) {
    const claims = uploads.get(url.pathname.split("/").pop());
    const parts = [];
    req.on("data", part => parts.push(part));
    req.on("end", () => {
      const body = Buffer.concat(parts);
      if (!claims || body.length !== claims.sizeBytes) { res.writeHead(400); return res.end(); }
      uploaded.set(claims.attachmentId, body);
      res.writeHead(204).end();
    });
    return;
  }
  if (url.pathname === "/api/orchestration/shell") {
    return res.end(JSON.stringify({ projects: [{ id: project, title: "Fixture project" }], threads: [...state.values()].map(p => p.thread) }));
  }
  const projection = state.get(url.pathname.split("/").pop());
  if (!projection) res.writeHead(404);
  res.end(JSON.stringify({ projection }));
});
const wss = new WebSocketServer({ server, path: "/ws" });
let sequence = 0;
wss.on("connection", ws => {
  const subscriptions = new Map();
  const send = message => ws.send(JSON.stringify(message));
  const chunk = (requestId, values) => send({ _tag: "Chunk", requestId, values });
  const responseWaiters = new Map();
  function publish(threadId, type, payload, runId) {
    const event = { kind: "event", sequence: ++sequence,
      event: { id: "event-" + sequence, threadId, runId, occurredAt: new Date().toISOString(), type, payload } };
    for (const [id, target] of subscriptions) if (target === threadId) chunk(id, [event]);
  }
  function dispatch(command) {
    const { threadId, messageId, text, dispatchMode, deliveryIntent } = command;
    if (threadId === hidden) throw new Error("Memory extraction must decline before dispatch");
    const projection = state.get(threadId);
    const attachments = claim(threadId, command.attachments);
    const active = projection.runs.find(run => run.status === "running");
    // The fixture models a running provider turn that supports active steering.
    if (deliveryIntent === "auto" && active) {
      if (dispatchMode.type !== "queue_after_active") throw new Error("expected a queue fallback for auto steer");
      projection.messages.push({ id: messageId, role: "user", text, runId: active.id, attachments });
      const item = { id: "item-" + messageId, type: "user_message", inputIntent: "steer", messageId, runId: active.id };
      projection.turnItems.push(item);
      publish(threadId, "turn-item.updated", item);
      return;
    }
    if (!["queue_after_active", "start_immediately"].includes(dispatchMode.type) ||
      (active && dispatchMode.type !== "queue_after_active")) throw new Error("unexpected dispatch mode");
    const run = { id: "run:" + messageId, userMessageId: messageId, status: active ? "queued" : "running", startedAt: null };
    projection.runs.push(run);
    projection.messages.push({ id: messageId, role: "user", text, runId: run.id, attachments });
    publish(threadId, "run.created", run);
    if (!active) void execute(threadId, run);
  }
  async function execute(threadId, run) {
    const projection = state.get(threadId);
    const messageId = run.userMessageId;
    const text = projection.messages.find(m => m.id === messageId).text;
    run.status = "running";
    run.startedAt = new Date().toISOString();
    publish(threadId, "run.updated", run);
    const reply = { id: "answer-" + messageId, role: "assistant", runId: run.id, text: "" };
    projection.messages.push(reply);
    const final = "A".repeat(59) + "!";
    if (text === "Ask a question") {
      projection.runtimeRequests = [];
      for (const kind of ["user_input", "command", "file-change"]) {
        const id = messageId + "-" + kind;
        const r = { id, kind, runId: run.id, status: "pending", responseCapability: { type: "live", providerSessionId: "session" } };
        projection.runtimeRequests.push(r);
        const answered = new Promise(resolve => responseWaiters.set(id, resolve));
        publish(threadId, "runtime-request.updated", r, run.id);
        if (kind === "user_input") {
          const item = { id: "question-item", runId: run.id, requestId: id, type: "user_input_request",
            questions: [{ id: "scope", header: "Scope", question: "Which scope?", options: [{ label: "All", value: "all" }] }] };
          projection.turnItems.push(item);
          publish(threadId, "turn-item.updated", item, run.id);
        }
        const response = await answered;
        if (run.status !== "running") return;
        if (kind === "user_input" ? response.answers?.scope !== "custom scope" || "decision" in response
          : response.decision !== "decline" || "answers" in response) throw new Error("Unexpected runtime response");
        r.status = "resolved";
        publish(threadId, "runtime-request.updated", r, run.id);
      }
    }
    for (let i = 1; i <= final.length; i++) {
      reply.text = final.slice(0, i);
      publish(threadId, "message.updated", reply);
      if (i === 1 && text.startsWith("Disconnect")) {
        // The controller releases this turn only after observing the real phone socket close.
        while (run.status === "running" && !existsSync(join(boot.t3Home, "finish-" + messageId))) await delay(20);
        if (run.status !== "running") return;
      }
    }
    publish(threadId, "turn-item.updated", { ...view.turnItems[0], runId: run.id });
    run.status = "completed";
    publish(threadId, "run.updated", run);
    advanceQueue(threadId, projection);
  }
  function advanceQueue(threadId, projection) {
    const next = projection.runs.find(r => r.status === "queued" && !r.queueHeld);
    if (next) void execute(threadId, next);
  }
  function interruptRun(threadId, projection, run) {
    run.status = "interrupted";
    for (const request of projection.runtimeRequests ?? []) {
      if (request.runId !== run.id || request.status !== "pending") continue;
      request.status = "cancelled";
      request.responseCapability = { type: "not_resumable", reason: "The run was interrupted." };
      publish(threadId, "runtime-request.updated", request, run.id);
      responseWaiters.get(request.id)?.();
      responseWaiters.delete(request.id);
    }
    publish(threadId, "run.updated", run);
    advanceQueue(threadId, projection);
  }
  ws.on("message", data => {
    const { _tag, tag, id, payload, requestId } = JSON.parse(data);
    if (_tag === "Interrupt") subscriptions.delete(requestId);
    if (_tag !== "Request") return;
    appendFileSync(join(boot.t3Home, "rpc-calls.jsonl"), JSON.stringify({ tag, payload }) + "\n");
    const success = value => send({ _tag: "Exit", requestId: id, exit: { _tag: "Success", value } });
    if (tag === "server.getConfig") return success({ providers: [{ instanceId: "fixture",
      driver: "codex", enabled: true, installed: true, status: "ready",
      auth: { type: "chatgpt", status: "authenticated", subscriptionSharing: true },
      models: [{ slug: "fixture" }] }, {
      instanceId: "codex", driver: "codex", enabled: true, installed: true,
      auth: { type: "chatgpt", status: "authenticated", subscriptionSharing: true },
      models: [{ slug: "gpt-6-luna", capabilities: { optionDescriptors: [
        { id: "effort", options: [{ id: "low" }] }
      ] } }]
    }] });
    if (tag === "orchestration.forceStopThread") {
      const { threadId, runId } = payload;
      const reject = fields => send({ _tag: "Exit", requestId: id, exit: { _tag: "Failure",
        cause: [{ _tag: "Fail", error: { _tag: "OrchestrationV2ForceStopThreadError", threadId, ...fields } }] } });
      const projection = state.get(threadId);
      if (!projection) return reject({});
      const active = projection.runs.findLast(run => run.status === "running");
      const target = active ?? projection.runs.findLast(run => run.status !== "queued");
      if (runId !== undefined && runId !== target?.id) return reject({ reason: "superseded" });
      if (active) interruptRun(threadId, projection, active);
      return success({ outcome: "released", sharedWithThreadIds: [] });
    }
    if (tag === "orchestration.getTurnItem") {
      const item = state.get(payload.threadId)?.turnItems.find(item => item.id === payload.itemId);
      return success({ item });
    }
    if (tag === "projects.ensureScratch") {
      // Chat detail checks the scratch ID to suppress file changes only for plain chats.
      return success({ projectId: "project-scratch" });
    }
    // The composer menus. The search also returns an entry that climbs out of the folder, which
    // the daemon must drop; the provider scan reports one snapshot for the asked folder.
    if (tag === "projects.searchEntries") {
      const names = Array.from({ length: 60 }, (_, i) => ({ path: "src/file" + i + ".ts", kind: "file" }));
      const entries = [{ path: "../outside.txt", kind: "file" }, ...names].filter(e => e.path.includes(payload.query));
      if (payload.cwd !== process.env.ARCA_FIXTURE_WORKTREE) throw new Error("search outside the thread folder");
      return success({ entries: entries.slice(0, payload.limit), truncated: entries.length > payload.limit });
    }
    if (tag === "server.refreshProviders") {
      if (!payload.workspaceSnapshotsOnDemand || payload.instanceId !== "codex") throw new Error("unexpected provider scan");
      return success({ providers: [{ instanceId: "codex", workspaceSnapshots: [{ cwd: payload.cwd, checkedAt: new Date().toISOString(),
        slashCommands: [{ name: "review", description: "Review " + payload.cwd }],
        skills: [{ name: "deploy", displayName: "Deploy", enabled: true, path: "/skills/deploy" },
          { name: "agent-only", enabled: true, userInvocable: false, path: "/skills/agent" }] }] }] });
    }
    if (tag === "attachments.createUploadUrl") {
      const token = "t" + randomUUID();
      const attachmentId = "pending-" + randomUUID() + (payload.type === "file" ? "-" + payload.name.split(".").pop() : "");
      uploads.set(token, { ...payload, attachmentId });
      return success({ attachmentId, relativeUrl: "/api/attachments/upload/" + token, expiresAt: Date.now() + 60000 });
    }
    if (tag === "orchestration.subscribeThread") {
      subscriptions.set(id, payload.threadId);
      return chunk(id, [{ kind: "synchronized" }]);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "message.dispatch") {
      success(null);
      dispatch(payload);
      return;
    }
    if (tag === "orchestration.dispatchCommand" && ["queued-run.edit", "queued-run.cancel"].includes(payload.type)) {
      const projection = state.get(payload.threadId);
      const run = projection.runs.find(r => r.id === payload.runId && r.status === "queued");
      if (!run) throw new Error("expected queued run");
      if (payload.type === "queued-run.edit") projection.messages.find(m => m.id === run.userMessageId).text = payload.text;
      else { run.status = "cancelled"; publish(payload.threadId, "run.updated", run); }
      return success(null);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "runtime-request.respond") {
      responseWaiters.get(payload.requestId)(payload);
      responseWaiters.delete(payload.requestId);
      return success(null);
    }
    throw new Error("Unexpected fixture RPC: " + tag);
  });
});
server.listen(boot.port, "127.0.0.1", () => {
  if (boot.port === 0) console.log(server.address().port);
});
