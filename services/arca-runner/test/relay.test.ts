import { test } from "node:test";
import assert from "node:assert/strict";
import { Relay, follow } from "../src/relay.ts";

test("follow yields new events in order and survives a network error", async () => {
  let n = 0;
  const fake: typeof fetch = async (url) => {
    n++;
    if (n === 1) throw new Error("offline");
    const after = Number(new URL(String(url)).searchParams.get("after"));
    const events = after < 2 ? [{ id: after + 1, kind: "user_msg", actor: "user", payload: { text: "a" }, projectId: null, refs: [], clientId: null, createdAt: "" }] : [];
    return new Response(JSON.stringify({ events }), { status: 200 });
  };
  const relay = new Relay("https://x", "tok", fake, { backoffMs: () => 1 });
  const got: number[] = [];
  for await (const e of follow(relay, 0)) { got.push(e.id); if (got.length === 2) break; }
  assert.deepEqual(got, [1, 2]);
});

test("post sends bearer token and returns the row", async () => {
  let auth = "";
  const fake: typeof fetch = async (_u, init) => { auth = String((init?.headers as Record<string,string>).authorization); return new Response(JSON.stringify({ event: { id: 9 } }), { status: 201 }); };
  const r = await new Relay("https://x", "tok", fake).post({ kind: "ack", actor: "coordinator", payload: {} });
  assert.equal(auth, "Bearer tok"); assert.equal(r.id, 9);
});
