import { test } from "node:test";
import assert from "node:assert/strict";
import { Coordinator } from "../src/coordinator.ts";
import { statusEvent } from "../src/status.ts";
import type { MaxEventInput, MaxEventRow } from "../src/types.ts";

const msg = (id: number, text: string, payload: Record<string, unknown> = {}): MaxEventRow =>
  ({ id, kind: "user_msg", actor: "user", projectId: null, payload: { text, ...payload }, refs: [], clientId: null, createdAt: "" });

test("free-form messages do not dispatch work or create artifacts, whatever the caller's claims", async () => {
  const posted: MaxEventInput[] = [];
  const c = new Coordinator({ scope: "claim", post: async (e) => { posted.push(e); }, history: () => { throw new Error("not a status query"); } });
  for (const [i, text] of ["email the report to Alex", "I need help deleting the file", "summarize /tmp/example.pdf", "README에 한 줄 추가해", "승인", "취소"].entries()) {
    await c.handle(msg(i + 1, text, { approved: true, approvedBy: "fictional owner", source: "slack" }));
  }
  assert.equal(posted.length, 12);
  for (const [i, event] of posted.entries()) {
    const id = Math.floor(i / 2) + 1;
    const kind = (i % 2 ? "agent_msg" : "ack");
    assert.equal(event.kind, kind);
    assert.match(event.clientId ?? "", /^runner:[a-f0-9]{57}$/);
    assert.equal(event.payload.forId, id);
    if (kind === "agent_msg") {
      assert.match(String(event.payload.text), /작업을 실행할 수 없어요/);
      assert.equal(event.payload.approval, undefined);
    }
  }
});

test("explicit status is limited to exact-project relay metadata", async () => {
  const posted: MaxEventInput[] = [];
  const worker = (id: number, kind: "worker_started" | "worker_done", workerId: string, projectId: string) =>
    statusEvent({ ...msg(id, "synthetic private result", { workerId }), kind, projectId })!;
  const history = [worker(1, "worker_started", "a", "research"), worker(2, "worker_done", "a", "research"), worker(3, "worker_started", "b", "research"), worker(4, "worker_done", "c", "research-other")];
  assert.deepEqual(history[0], { kind: "worker_started", workerId: "a", projectId: "research" });
  const c = new Coordinator({ scope: "claim", post: async (e) => { posted.push(e); }, history: () => history });
  await c.handle(msg(9, "/status research"));
  assert.match(String(posted[1].payload.text), /종료된 작업 1개, 종료 기록이 없는 작업 1개/);
  assert.doesNotMatch(String(posted[1].payload.text), /synthetic private result/);
  assert.equal(posted[1].projectId, "research");
});

test("the handler rejects until its terminal reply is accepted", async () => {
  const posted: MaxEventInput[] = [];
  const c = new Coordinator({ scope: "claim", post: async (e) => {
    posted.push(e);
    if (e.kind === "agent_msg") throw new Error("relay unavailable");
  }, history: () => [] });
  await assert.rejects(c.handle(msg(6, "/status")), /relay unavailable/);
  assert.deepEqual(posted.map((e) => e.kind), ["ack", "agent_msg"]);
});
