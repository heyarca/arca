import { test } from "node:test";
import assert from "node:assert/strict";
import { validateEvent, MAX_KINDS } from "./events.ts";

test("accepts a user message", () => {
  const r = validateEvent({ kind: "user_msg", actor: "user", payload: { text: "반지 어디까지?" }, clientId: "c1" });
  assert.equal(r.ok, true);
});

test("rejects unknown kind", () => {
  const r = validateEvent({ kind: "approval_request", actor: "user", payload: {} });
  assert.deepEqual(r, { ok: false, error: "kind" });
});

test("rejects empty user text and oversize payload", () => {
  assert.deepEqual(validateEvent({ kind: "user_msg", actor: "user", payload: { text: "  " } }), { ok: false, error: "text" });
  const big = "x".repeat(64_001);
  assert.deepEqual(validateEvent({ kind: "agent_msg", actor: "coordinator", payload: { text: big } }), { ok: false, error: "size" });
});

test("rejects payloads that look like secrets", () => {
  const r = validateEvent({ kind: "agent_msg", actor: "coordinator", payload: { text: "token sk-ant-abc123def456ghi789" } });
  assert.deepEqual(r, { ok: false, error: "secret" });
});

test("kinds list is exact", () => {
  assert.deepEqual(MAX_KINDS, ["user_msg","agent_msg","ack","route","worker_started","worker_step","worker_done","artifact","error"]);
});

test("rejects payload arrays before persisting data Swift must decode as an object", () => {
  for (const payload of [[], ["item"], null]) {
    assert.deepEqual(validateEvent({ kind: "agent_msg", actor: "coordinator", payload }), { ok: false, error: "payload" });
  }
});

test("counts serialized UTF-8 bytes, including JSON overhead", () => {
  const text = "한".repeat(21_329) + "aa";
  assert.equal(Buffer.byteLength(JSON.stringify({ text }), "utf8"), 64_000);
  const e = { kind: "agent_msg", actor: "coordinator", payload: { text } };
  assert.equal(validateEvent(e).ok, true);
  assert.deepEqual(validateEvent({ ...e, payload: { text: text + "a" } }), { ok: false, error: "size" });
});

test("checks the metadata that will actually be stored", () => {
  const synthetic = "sk-ant-" + "A".repeat(16);
  const e = { kind: "agent_msg", actor: "coordinator", payload: {} };
  for (const field of [{ actor: synthetic }, { projectId: synthetic }, { refs: [synthetic] }, { clientId: synthetic }]) {
    assert.deepEqual(validateEvent({ ...e, ...field }), { ok: false, error: "secret" });
  }
  assert.equal(validateEvent({ ...e, extra: synthetic }).ok, true);
});
