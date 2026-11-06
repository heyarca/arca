import { test } from "node:test";
import assert from "node:assert/strict";
import { longPoll } from "./longpoll.ts";

test("returns as soon as rows appear", async () => {
  let calls = 0, t = 0;
  const rows = await longPoll(async () => (++calls === 3 ? [1] : []), { waitMs: 10_000, stepMs: 300, now: () => t, sleep: async (ms) => { t += ms; } });
  assert.deepEqual(rows, [1]); assert.equal(calls, 3); assert.equal(t, 600);
});

test("gives up after waitMs with empty list", async () => {
  let t = 0;
  const rows = await longPoll(async () => [], { waitMs: 1000, stepMs: 300, now: () => t, sleep: async (ms) => { t += ms; } });
  assert.deepEqual(rows, []); assert.ok(t >= 1000);
});
