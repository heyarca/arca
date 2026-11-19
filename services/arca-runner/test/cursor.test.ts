import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { consume, loadBacklog, scopedCursor } from "../src/cursor.ts";
import { Coordinator } from "../src/coordinator.ts";
import type { MaxEventInput, MaxEventRow } from "../src/types.ts";

const event = (id: number, kind: MaxEventRow["kind"] = "user_msg"): MaxEventRow =>
  ({ id, kind, actor: "test", projectId: null, payload: { text: "/status" }, refs: [], clientId: null, createdAt: "" });

function checkpoint(initial: number | null) {
  let current = initial;
  const saves: number[] = [];
  return { read: () => current, save: (id: number) => { current = id; saves.push(id); }, retire: () => { current = null; }, saves };
}

async function* batch(...rows: MaxEventRow[]) { yield* rows; }

test("bootstrap skips all historical pages before saving a cursor", async () => {
  const log = Array.from({ length: 401 }, (_, i) => event(i + 1));
  const requests: number[] = [];
  const remembered: number[] = [];
  const cursor = checkpoint(null);
  const after = await loadBacklog(async (id, wait) => {
    assert.equal(wait, 0);
    assert.equal(cursor.read(), null);
    requests.push(id);
    return log.slice(id, id + 200);
  }, cursor, 401, (e) => remembered.push(e.id));
  assert.equal(after, 401);
  assert.equal(remembered.length, 401);
  assert.deepEqual(requests, [0, 200, 400]);
  assert.deepEqual(cursor.saves, [401]);
});

test("restart hydrates only handled history and does not consume new inputs", async () => {
  const cursor = checkpoint(5);
  const received: number[] = [];
  const after = await loadBacklog(async (after) => [event(4), event(5), event(6)].filter((e) => e.id > after), cursor, 6, (e) => received.push(e.id));
  assert.equal(after, 5);
  assert.deepEqual(received, [4, 5]);
  assert.deepEqual(cursor.saves, []);
});

test("a reply failure leaves the input to be retried with the same idempotency keys", async () => {
  const cursor = checkpoint(3);
  const posted: MaxEventInput[] = [];
  let fail = true;
  const coordinator = new Coordinator({ scope: "claim", history: () => [], post: async (e) => {
    posted.push(e);
    if (fail && e.kind === "agent_msg") throw new Error("offline");
  } });
  const handle = (e: MaxEventRow) => coordinator.handle(e);
  const remembered: number[] = [];
  const remember = (e: MaxEventRow) => remembered.push(e.id);
  await assert.rejects(consume(batch(event(4), event(5, "worker_done")), cursor, handle, remember), /offline/);
  assert.deepEqual(cursor.saves, []);
  assert.deepEqual(remembered, []);
  fail = false;
  await consume(batch(event(4), event(5, "worker_done")), cursor, handle, remember);
  assert.deepEqual(cursor.saves, [4, 5]);
  assert.deepEqual(posted.slice(0, 2).map((e) => e.clientId), posted.slice(2).map((e) => e.clientId));
  assert.notEqual(posted[0].clientId, posted[1].clientId);
});

test("the on-disk cursor stays local to its endpoint and pairing", (t) => {
  const directory = mkdtempSync(join(tmpdir(), "arca-cursor-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const store = scopedCursor(directory, "https://relay.invalid", "synthetic-alpha");
  assert.equal(store.read(), null);
  store.save(42);
  assert.equal(scopedCursor(directory, "https://relay.invalid/", "synthetic-alpha").read(), 42);
  assert.equal(scopedCursor(directory, "https://relay.invalid", "synthetic-beta").read(), null);
  assert.equal(scopedCursor(directory, "https://different.invalid", "synthetic-alpha").read(), null);
  store.retire();
  assert.equal(store.read(), null);
});
