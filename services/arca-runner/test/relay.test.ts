import { test } from "node:test";
import assert from "node:assert/strict";
import { Relay, follow, RelayScopeChanged } from "../src/relay.ts";

const PROOF = `${"x".repeat(42)}A`;
const SCOPE = `v1.${"a".repeat(64)}`;
const scopeHeaders = { "x-arca-max-scope": SCOPE };

test("follow yields new events in order and survives a network error", async () => {
  let n = 0;
  const fake: typeof fetch = async (url) => {
    n++;
    if (n === 1) throw new Error("offline");
    const after = Number(new URL(String(url)).searchParams.get("after"));
    const events = after < 2 ? [{ id: after + 1, kind: "user_msg", actor: "user", payload: { text: "a" }, projectId: null, refs: [], clientId: null, createdAt: "" }] : [];
    return new Response(JSON.stringify({ events }), { status: 200, headers: scopeHeaders });
  };
  const relay = new Relay("https://x", "tok", PROOF, fake, { backoffMs: () => 1 });
  const got: number[] = [];
  for await (const e of follow((after, wait) => relay.poll(SCOPE, after, wait), 0)) { got.push(e.id); if (got.length === 2) break; }
  assert.deepEqual(got, [1, 2]);
});

test("post sends bearer token and returns the row", async () => {
  let auth = "";
  const fake: typeof fetch = async (_u, init) => { auth = String((init?.headers as Record<string,string>).authorization); return new Response(JSON.stringify({ event: { id: 9, kind: "ack", actor: "coordinator", clientId: null, payload: {} } }), { status: 201, headers: scopeHeaders }); };
  const r = await new Relay("https://x", "tok", PROOF, fake).post(SCOPE, { kind: "ack", actor: "coordinator", payload: {} });
  assert.equal(auth, "Bearer tok"); assert.equal(r.id, 9);
});

test("idempotent replies retry transient failures but not permanent rejections", async () => {
  let posts = 0;
  const fake: typeof fetch = async (_url, init) => {
    assert.equal(init?.redirect, "error");
    assert.equal(JSON.parse(String(init?.body)).clientId, "test-id");
    return ++posts === 1 ? new Response(null, { status: 503 }) : new Response(null, { status: 401 });
  };
  const relay = new Relay("https://relay.invalid", "synthetic-token", PROOF, fake, { backoffMs: () => 0 });
  await assert.rejects(relay.post(SCOPE, { kind: "ack", actor: "coordinator", payload: {}, clientId: "test-id" }), /HTTP 401/);
  assert.equal(posts, 2);
});

test("a valid but conflicting receipt is not mistaken for acceptance", async () => {
  let posts = 0;
  const fake: typeof fetch = async () => {
    posts++;
    return new Response(JSON.stringify({ event: { id: 9, kind: "ack", actor: "coordinator", clientId: "test-id", payload: { forId: 7 } } }), { status: 201, headers: scopeHeaders });
  };
  const relay = new Relay("https://relay.invalid", "synthetic-token", PROOF, fake, { backoffMs: () => 0 });
  await assert.rejects(relay.post(SCOPE, { kind: "ack", actor: "coordinator", payload: { forId: 8 }, clientId: "test-id" }), /receipt conflicts/);
  assert.equal(posts, 1);
});

test("runner tokens are accepted only for an HTTPS relay origin", () => {
  assert.throws(() => new Relay("http://relay.invalid", "synthetic-token", PROOF), /HTTPS origin/);
  assert.throws(() => new Relay("https://relay.invalid/subpath", "synthetic-token", PROOF), /HTTPS origin/);
});

test("scope rejection is not retried, and a legacy server cannot establish a session", async () => {
  const old = new Relay("https://relay.invalid", "synthetic-token", PROOF, async () => new Response('{"events":[]}', { status: 200 }));
  await assert.rejects(old.discoverScope(), /matching runner scope/);
  let calls = 0;
  const relay = new Relay("https://relay.invalid", "synthetic-token", PROOF, async (_url, init) => {
    calls++;
    assert.equal(new Headers(init?.headers).get("x-arca-max-scope"), SCOPE);
    return new Response(null, { status: 412 });
  });
  await assert.rejects(relay.poll(SCOPE, 3, 25), RelayScopeChanged);
  await assert.rejects(relay.heartbeat(SCOPE, ["mac"]), RelayScopeChanged);
  assert.equal(calls, 2);
});

test("missing or revoked runner proof cannot fall back to app authentication", async () => {
  let calls = 0;
  const stub: typeof fetch = async (_url, init) => {
    calls++;
    const headers = new Headers(init?.headers);
    assert.equal(headers.get("x-arca-max-runner"), "1");
    assert.equal(headers.get("x-arca-max-runner-proof"), PROOF);
    return new Response(null, { status: 403 });
  };
  assert.throws(() => new Relay("https://relay.invalid", "synthetic-token", "", stub), /independently provisioned/);
  assert.equal(calls, 0);
  const relay = new Relay("https://relay.invalid", "synthetic-token", PROOF, stub);
  await assert.rejects(relay.discoverScope(), /HTTP 403/);
  assert.equal(calls, 1);
});
