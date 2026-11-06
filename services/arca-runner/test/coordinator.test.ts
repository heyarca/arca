import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.ts";

const msg = (id: number, text: string) => ({ id, kind: "user_msg", actor: "user", projectId: null, payload: { text }, refs: [], clientId: null, createdAt: "" }) as any;

test("acks before routing, and a slow worker does not delay the next ack", async () => {
  const posted: { kind: string; t: number }[] = [];
  const t0 = Date.now();
  let release!: () => void;
  const slow = new Promise<void>((r) => (release = r));
  const c = new Coordinator({
    post: async (e) => { posted.push({ kind: e.kind, t: Date.now() - t0 }); },
    llm: async (p) => (p.includes("JSON 한 줄") ? (p.includes("빌드") ? '{"projectId":"ring","confidence":0.9,"mode":"work"}' : '{"projectId":null,"confidence":0.2,"mode":"answer"}') : "답"),
    engine: { start: async (_t, onStep) => { onStep({ kind: "init", model: "s" }); await slow; onStep({ kind: "result", ok: true, text: "끝 /tmp/a.pdf" }); return { ok: true, worktree: "/w", branch: "max/x", text: "끝 /tmp/a.pdf" }; } },
    projects: () => [{ id: "ring", name: "Arca Ring", aliases: ["반지"], summary: "" }],
    repoOf: () => "/repo", history: () => [], ledgerText: () => "",
  });
  c.handle(msg(1, "반지 펌웨어 빌드해줘"));
  await new Promise((r) => setTimeout(r, 20));
  c.handle(msg(2, "점심 뭐 먹지"));
  await new Promise((r) => setTimeout(r, 50));
  const kinds = posted.map((p) => p.kind);
  assert.deepEqual(kinds.slice(0, 1), ["ack"]);
  assert.ok(kinds.filter((k) => k === "ack").length === 2, "second message acked while worker runs");
  assert.ok(kinds.includes("agent_msg"), "second message answered while worker runs");
  release(); await new Promise((r) => setTimeout(r, 20));
  assert.ok(posted.some((p) => p.kind === "worker_done") && posted.some((p) => p.kind === "artifact"));
  const k = posted.map((p) => p.kind);
  assert.ok(k.lastIndexOf("worker_step") < k.indexOf("worker_done"), "steps post before worker_done");
});

test("exceptions become an error event", async () => {
  const posted: string[] = [];
  const c = new Coordinator({
    post: async (e) => { posted.push(e.kind); },
    llm: async () => { throw new Error("boom"); },
    engine: { start: async () => ({ ok: true, worktree: "", branch: "", text: "" }) },
    projects: () => [], repoOf: () => null, history: () => [], ledgerText: () => "",
  });
  c.handle(msg(1, "hi"));
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(posted, ["ack", "error"]);
});

test("a path in a plain answer (even in backticks) becomes an artifact event", async () => {
  const posted: any[] = [];
  const c = new Coordinator({
    post: async (e) => { posted.push(e); },
    llm: async (p) => (p.includes("JSON 한 줄") ? '{"projectId":null,"confidence":0.9,"mode":"answer"}' : "경로는 `/tmp/x/index.html`입니다"),
    engine: { start: async () => ({ ok: true, worktree: "", branch: "", text: "" }) },
    projects: () => [], repoOf: () => null, history: () => [], ledgerText: () => "",
  });
  c.handle(msg(9, "경로 알려줘"));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(posted.find((p) => p.kind === "artifact")?.payload.path, "/tmp/x/index.html");
});
