#!/usr/bin/env node
// Loopback T3 fixture. The daemon owns the real history projection, SSE mapper and relay client.
import { createHmac } from "node:crypto";
import { readFileSync, existsSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { WebSocketServer } from "ws";

const boot = JSON.parse(readFileSync(0, "utf8"));
const project = "project-private";
const visible = "a".repeat(64);
const hidden = "b".repeat(64);
const thread = id => ({ id, projectId: project, title: id === visible ? "Project chat" : "Arca memory",
  worktreePath: "/private/test-worktree", modelSelection: { instanceId: "fixture", model: "fixture" },
  runtimeMode: "approval-required" });
const state = new Map([visible, hidden].map(id => [id, { thread: thread(id), runs: [], messages: [],
  turnItems: [], checkpoints: [] }]));
const view = state.get(visible);
view.messages.push({ id: "spoken", role: "user", text: "A transcribed Talk turn" });
view.turnItems.push({ id: "tool", type: "command_execution", input: "cat private-file",
  output: "private file contents", status: "completed" });
view.checkpoints.push({ status: "ready", files: [{ path: "private-file", additions: 4, deletions: 1 }] });

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://fixture");
  if (url.pathname === "/.well-known/t3/desktop-readiness") {
    return res.end(createHmac("sha256", boot.desktopReadinessSecret)
      .update("t3-desktop-readiness:" + url.searchParams.get("challenge")).digest("hex"));
  }
  if (url.pathname === "/oauth/token") return res.end(JSON.stringify({ access_token: "fixture" }));
  if (req.headers.authorization !== "Bearer fixture") { res.writeHead(401); return res.end(); }
  if (url.pathname === "/api/orchestration/shell") {
    return res.end(JSON.stringify({ threads: [...state.values()].map(p => p.thread) }));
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
  async function turn(command) {
    const { threadId, messageId, text } = command;
    if (threadId === hidden) throw new Error("Memory extraction must decline before dispatch");
    const projection = state.get(threadId);
    const request = subscriptions.get(threadId);
    const event = (type, payload) => ({ kind: "event", sequence: ++sequence,
      event: { id: "event-" + sequence, threadId, occurredAt: new Date().toISOString(), type, payload } });
    const run = { id: "run:" + messageId, userMessageId: messageId, status: "running" };
    projection.runs.push(run);
    projection.messages.push({ id: messageId, role: "user", text });
    const reply = { id: "answer-" + messageId, role: "assistant", runId: run.id, text: "" };
    projection.messages.push(reply);
    const final = "A".repeat(59) + "!";
    chunk(request, [event("run.created", run)]);
    for (let i = 1; i <= final.length; i++) {
      reply.text = final.slice(0, i);
      chunk(request, [event("message.updated", reply)]);
      if (i === 1 && text.startsWith("Disconnect")) {
        // The controller releases this turn only after observing the real phone socket close.
        while (!existsSync(join(boot.t3Home, "finish-" + messageId))) await delay(20);
      }
    }
    chunk(request, [event("turn-item.updated", { ...view.turnItems[0], runId: run.id })]);
    run.status = "completed";
    chunk(request, [event("run.updated", run)]);
  }
  ws.on("message", data => {
    const { _tag, tag, id, payload } = JSON.parse(data);
    if (_tag !== "Request") return;
    const success = value => send({ _tag: "Exit", requestId: id, exit: { _tag: "Success", value } });
    if (tag === "server.getConfig") return success({ providers: [{ instanceId: "fixture",
      enabled: true, installed: true, status: "ready", models: [{ slug: "fixture" }] }, {
      instanceId: "codex", driver: "codex", enabled: true, installed: true,
      auth: { type: "chatgpt", status: "authenticated", subscriptionSharing: true },
      models: [{ slug: "gpt-6-luna", capabilities: { optionDescriptors: [
        { id: "effort", options: [{ id: "low" }] }
      ] } }]
    }] });
    if (tag === "orchestration.subscribeThread") {
      subscriptions.set(payload.threadId, id);
      return chunk(id, [{ kind: "synchronized" }]);
    }
    if (tag === "orchestration.dispatchCommand" && payload.type === "message.dispatch") {
      success(null);
      void turn(payload);
      return;
    }
    throw new Error("Unexpected fixture RPC: " + tag);
  });
});
server.listen(boot.port, "127.0.0.1");
