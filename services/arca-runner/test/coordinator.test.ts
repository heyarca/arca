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

const voice = (id: number, text: string) => ({ ...msg(id, text), payload: { text, source: "voice" } });
const routeTo = (mode: "work" | "answer") => async (p: string) => (p.includes("JSON 한 줄") ? `{"projectId":"research","confidence":0.9,"mode":"${mode}"}` : "정리했어요. 세부는 대화에 있어요.");
const base = { projects: () => [{ id: "research", name: "Research", aliases: [], summary: "" }], repoOf: () => "/repo", history: () => [], ledgerText: () => "" };

test("outward voice command: no worker, approval agent_msg, ledger line, no notify", async () => {
  const posted: any[] = [], ledger: string[] = [], notes: string[] = [];
  let started = 0;
  const c = new Coordinator({ ...base, post: async (e) => { posted.push(e); }, llm: routeTo("work"),
    engine: { start: async () => { started++; return { ok: true, worktree: "", branch: "", text: "" }; } },
    ledger: (l) => ledger.push(l), notify: async (t) => { notes.push(t); } });
  c.handle(voice(7, "체리 대표님께 슬랙 보내줘"));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(started, 0);
  const a = posted.find((p) => p.kind === "agent_msg");
  assert.equal(a.payload.forId, 7);
  assert.match(a.payload.text, /^결재가 필요해요/);
  assert.equal(a.payload.approval.status, "pending");
  assert.ok(!posted.some((p) => p.kind === "worker_started"));
  assert.equal(ledger.length, 1); assert.match(ledger[0], /결재 대기 \| event:7$/);
  assert.equal(notes.length, 0);
});

test("voice worker: one ledger line and one notify at worker_done", async () => {
  const ledger: string[] = [], notes: string[] = [];
  const c = new Coordinator({ ...base, post: async () => {}, llm: routeTo("work"),
    engine: { start: async () => ({ ok: true, worktree: "/w", branch: "max/x", text: "폴더 3개로 정리했어요" }) },
    ledger: (l) => ledger.push(l), notify: async (t) => { notes.push(t); } });
  c.handle(voice(8, "research 폴더 정리해줘"));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(ledger.length, 1); assert.match(ledger[0], /\| research \| 실행 \| research 폴더 정리해줘 → 완료: 폴더 3개로 정리했어요 \| event:8$/);
  assert.equal(notes.length, 1); assert.match(notes[0], /폴더 3개로 정리했어요/);
});

test("voice answer: ledger line; typed message: none", async () => {
  const ledger: string[] = [];
  const c = new Coordinator({ ...base, post: async () => {}, llm: routeTo("answer"),
    engine: { start: async () => ({ ok: true, worktree: "", branch: "", text: "" }) },
    ledger: (l) => ledger.push(l), notify: async () => {} });
  c.handle(voice(9, "리서치 몇 개야"));
  c.handle(msg(10, "리서치 몇 개야"));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(ledger.length, 1); assert.match(ledger[0], /→ 정리했어요\. 세부는 대화에 있어요\. \| event:9$/);
});

const slack = (id: number, text: string, extra: Record<string, unknown> = {}) => ({ ...msg(id, text), actor: "slack:U1", payload: { text, source: "slack", slack: { team: "T1", channel: "C1", threadTs: "1.0", msgTs: "1.0", user: "U1", userName: "박민성" }, ...extra } });

test("slack outward task without approval: blocked, no worker", async () => {
  let started = 0;
  const c = new Coordinator({ ...base, post: async () => {}, llm: routeTo("work"),
    engine: { start: async () => { started++; return { ok: true, worktree: "", branch: "", text: "" }; } }, ledger: () => {}, notify: async () => {} });
  c.handle(slack(11, "me@thezonebio.com으로 메일 보내줘"));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(started, 0);
});

test("slack task approved in Slack runs the worker; ledger names the asker and the thread; no Telegram notify", async () => {
  const ledger: string[] = [], notes: string[] = [];
  let started = 0;
  const c = new Coordinator({ ...base, post: async () => {}, llm: routeTo("work"),
    engine: { start: async () => { started++; return { ok: true, worktree: "/w", branch: "max/x", text: "보냈어요" }; } },
    ledger: (l) => ledger.push(l), notify: async (t) => { notes.push(t); } });
  c.handle(slack(12, "me@thezonebio.com으로 메일 보내줘", { approved: true, approvedBy: "U1" }));
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(started, 1);
  assert.equal(ledger.length, 1);
  assert.match(ledger[0], /\| Arca Max\(슬랙 박민성\) \| research \| 실행 \| .* → 완료: 보냈어요 \| event:12 slack:C1\/1\.0$/);
  assert.equal(notes.length, 0);
});

test("worker_done: one artifact per changed file, small text inlined", async () => {
  const posted: any[] = [];
  const c = new Coordinator({ ...base, post: async (e) => { posted.push(e); }, llm: routeTo("work"),
    engine: { start: async () => ({ ok: true, worktree: "/w", branch: "max/x", text: "커밋했어요", commit: "abc1234", files: [{ path: "/w/research/t.md", content: "hello" }, { path: "/w/big.bin" }] }) } });
  c.handle(slack(13, "research 폴더에 테스트 파일 만들고 커밋해"));
  await new Promise((r) => setTimeout(r, 30));
  const done = posted.find((p) => p.kind === "worker_done");
  assert.equal(done.payload.commit, "abc1234");
  assert.ok(!("files" in done.payload), "file contents ride on artifact events, not worker_done");
  const arts = posted.filter((p) => p.kind === "artifact").map((p) => p.payload);
  assert.deepEqual(arts.map((a) => [a.path, a.content]), [["/w/research/t.md", "hello"], ["/w/big.bin", undefined]]);
});
