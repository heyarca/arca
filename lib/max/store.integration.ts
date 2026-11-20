import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { startTestPostgres } from "../db/test-postgres.ts";
import { createMaxStore } from "./store.ts";
import { createMaxRoutes } from "./routes.ts";

let pg: Awaited<ReturnType<typeof startTestPostgres>>;
let store: ReturnType<typeof createMaxStore>;
let routes: ReturnType<typeof createMaxRoutes>;
const U1 = "00000000-0000-0000-0000-000000000001", U2 = "00000000-0000-0000-0000-000000000002";
const ORG = "00000000-0000-0000-0000-000000000003";
const ownerA = { userId: U1, deviceId: "synthetic-a" };
const ownerB = { userId: U2, deviceId: "synthetic-b" };
const siblingA = { userId: U1, deviceId: "synthetic-other-a" };
const proofBytes = Buffer.alloc(32, 7);
const proof = proofBytes.toString("base64url");
const hash = createHash("sha256").update(proofBytes).digest("hex");
const message = (text: string, clientId = "same-client-id") => ({ kind: "user_msg" as const, actor: "user", payload: { text }, clientId });
const reply = (forId: number, scope = "", kind: "ack" | "agent_msg" = "ack") => ({
  kind, actor: "coordinator", payload: { forId },
  clientId: `runner:${createHash("sha256").update(JSON.stringify([scope, forId, kind])).digest("hex").slice(0, 57)}`,
});
const runnerHeader = "x-arca-max-runner", proofHeader = "x-arca-max-runner-proof", scopeHeader = "x-arca-max-scope";
const deviceToken = "synthetic-tested-device-token";

function request(path: string, options: { token?: string; proof?: string; scope?: string; body?: unknown } = {}) {
  const headers = new Headers();
  if (options.token !== undefined) headers.set("authorization", `Bearer ${options.token}`);
  if (options.proof !== undefined) {
    headers.set(runnerHeader, "1");
    headers.set(proofHeader, options.proof);
  }
  if (options.scope !== undefined) headers.set(scopeHeader, options.scope);
  return new Request(`https://arca.example.test/api/arca/max/${path}`, {
    headers, method: options.body === undefined ? "GET" : "POST", body: JSON.stringify(options.body),
  });
}

before(async () => {
  pg = await startTestPostgres();
  const { client } = pg;
  await client.unsafe(`CREATE TABLE users (id uuid PRIMARY KEY);
    CREATE TABLE devices (id text PRIMARY KEY, user_id uuid REFERENCES users(id), organization_id uuid, claimed_at timestamptz);`);
  await client`INSERT INTO users (id) VALUES (${U1}), (${U2})`;
  await client`INSERT INTO devices (id, user_id, organization_id, claimed_at)
    VALUES (${ownerA.deviceId}, ${U1}, ${ORG}, now()), (${siblingA.deviceId}, ${U1}, ${ORG}, now()), (${ownerB.deviceId}, ${U2}, ${ORG}, now())`;
  await pg.apply("0009_arca_max");
  await client`INSERT INTO max_runners (id, user_id, caps) VALUES (${ownerA.deviceId}, ${U1}, '["existing"]')`;
  await pg.apply("0013_max_runner_credentials");
  store = createMaxStore(pg.database);
  routes = createMaxRoutes({
    store: () => store,
    // Inject a verifier for the one synthetic device token while resolving its real fixture claim.
    owner: async (req) => {
      if (req.headers.get("authorization") !== `Bearer ${deviceToken}`) return null;
      const [owner] = await client`SELECT user_id FROM devices WHERE id=${ownerA.deviceId}`;
      return { deviceId: ownerA.deviceId, userId: owner.user_id };
    },
  });
});

test("tenant event cursors and client IDs stay isolated; events are append-only", async () => {
  const a = await store.appendEvent(ownerA, message("first"));
  assert.ok(a);
  const again = await store.appendEvent(siblingA, message("retry is not stored"));
  assert.deepEqual(again, a);
  const b = await store.appendEvent(ownerB, message("other account"));
  assert.ok(b && b.id !== a.id);
  assert.deepEqual((await store.eventsAfter(ownerA, 0)).map((r) => r.payload.text), ["first"]);
  assert.deepEqual(await store.eventsAfter(ownerB, a.id), [b]);
  assert.deepEqual(await store.eventsAfter(ownerA, a.id), []);
  await assert.rejects(pg.client`UPDATE max_events SET kind='x' WHERE id=${a.id}`, /append-only/);
  await assert.rejects(pg.client`DELETE FROM max_events WHERE id=${a.id}`, /append-only/);
});

test("native requests still read/write human messages; old metadata cannot grant runner authority", async () => {
  const token = deviceToken;
  assert.equal((await routes.getEvents(request("events", { proof }))).status, 401);
  assert.equal((await routes.getEvents(request("events", { token, proof }))).status, 403);
  const markerOnly = request("events", { token });
  markerOnly.headers.set(runnerHeader, "1");
  assert.equal((await routes.getEvents(markerOnly)).status, 403);
  const singleHeader = request("events", { token });
  singleHeader.headers.set(runnerHeader, proof);
  assert.equal((await routes.getEvents(singleHeader)).status, 403);
  assert.equal((await routes.heartbeat(request("runners", { token, body: { caps: ["not-a-runner"] } }))).status, 403);
  assert.equal((await routes.postEvent(request("events", { token, body: reply(1) }))).status, 403);
  assert.equal((await routes.postEvent(request("events", { token, body: { ...message("wrong actor"), actor: "coordinator" } }))).status, 403);
  assert.equal((await routes.postEvent(request("events", { token, body: message("reserved", "runner:1:ack") }))).status, 403);
  assert.deepEqual(await store.runnersFor(siblingA), []);
  const response = await routes.postEvent(request("events", { token, body: message("native request", "native-id") }));
  assert.equal(response.status, 201);
  assert.equal(response.headers.get(scopeHeader), null);
  const { event } = await response.json();
  const native = await routes.getEvents(request("events?after=0", { token }));
  assert.ok((await native.json()).events.some((row: { id: number }) => row.id === event.id));
});

test("runner transport binds discovery, polling, writes and heartbeat to the same claim and proof", async () => {
  const token = deviceToken;
  const h = { token, proof };
  await pg.client`UPDATE max_runners SET credential_hash=${hash} WHERE id=${ownerA.deviceId}`;
  const wrongProof = Buffer.alloc(32, 8).toString("base64url");
  assert.equal((await routes.getEvents(request("events", { ...h, proof: wrongProof }))).status, 403);
  const discover = async () => {
    const response = await routes.getEvents(request("events?after=0&wait=0", h));
    assert.equal(response.status, 200);
    const scope = response.headers.get(scopeHeader);
    assert.ok(scope?.match(/^v1\.[a-f0-9]{64}$/));
    const { after, events } = await response.json();
    assert.deepEqual(events, []);
    return { scope: scope!, after: after as number };
  };
  const a = await discover();
  assert.ok(a.after > 0);
  const aBound = { ...h, scope: a.scope };
  const [epoch] = await pg.client`SELECT max_claim_epoch AS epoch FROM devices WHERE id=${ownerA.deviceId}`;
  assert.equal((await routes.heartbeat(request("runners", { ...h, body: { caps: [] } }))).status, 412);
  const heartbeat = await routes.heartbeat(request("runners", { ...aBound, body: { caps: ["old caps"] } }));
  assert.equal(heartbeat.status, 204);
  assert.equal(heartbeat.headers.get(scopeHeader), a.scope);
  const [afterHeartbeat] = await pg.client`SELECT max_claim_epoch AS epoch FROM devices WHERE id=${ownerA.deviceId}`;
  assert.equal(afterHeartbeat.epoch, epoch.epoch);
  assert.deepEqual((await store.runnersFor(siblingA)).map((r) => r.caps), [["old caps"]]);

  const freshA = await store.appendEvent(ownerA, message("after discovery", "a-new"));
  assert.ok(freshA);
  const poll = await routes.getEvents(request(`events?after=${a.after}&wait=0`, aBound));
  assert.equal(poll.headers.get(scopeHeader), a.scope);
  assert.deepEqual((await poll.json()).events, [freshA]);
  assert.equal((await routes.postEvent(request("events", { ...aBound, body: message("runner pretending human") }))).status, 403);
  assert.equal((await routes.postEvent(request("events", { ...aBound, body: { ...reply(freshA.id, a.scope), actor: "user" } }))).status, 403);
  const ack = await routes.postEvent(request("events", { ...aBound, body: reply(freshA.id, a.scope) }));
  assert.equal(ack.status, 201);
  assert.equal(ack.headers.get(scopeHeader), a.scope);
  assert.deepEqual(await (await routes.postEvent(request("events", { ...aBound, body: reply(freshA.id, a.scope) }))).json(), await ack.json());

  // The same verified device token now points at B. A's one-owner operation context is stale.
  await pg.client`UPDATE devices SET user_id=${U2}, claimed_at=clock_timestamp() WHERE id=${ownerA.deviceId}`;
  assert.deepEqual(await store.runnersFor(siblingA), []);
  assert.deepEqual(await store.runnersFor(ownerB), []);
  assert.equal(await store.appendEvent(ownerA, message("stale native request")), null);
  assert.deepEqual(await store.eventsAfter(ownerA, 0), []);
  assert.equal((await routes.getEvents(request("events?after=0", aBound))).status, 412);
  assert.equal((await routes.heartbeat(request("runners", { ...aBound, body: { caps: [] } }))).status, 412);
  assert.equal((await routes.postEvent(request("events", { ...aBound, body: reply(freshA.id, a.scope, "agent_msg") }))).status, 412);

  const b = await discover();
  assert.notEqual(b.scope, a.scope);
  assert.ok(b.after > 0 && b.after < a.after);
  const bBound = { ...h, scope: b.scope };
  assert.equal((await routes.postEvent(request("events", { ...bBound, body: reply(freshA.id, b.scope, "agent_msg") }))).status, 400);
  const bFresh = await store.appendEvent(ownerB, message("new B message", "b-new"));
  assert.ok(bFresh);
  assert.deepEqual((await (await routes.getEvents(request(`events?after=${b.after}`, bBound))).json()).events, [bFresh]);
  assert.equal((await routes.heartbeat(request("runners", { ...bBound, body: { caps: ["current caps"] } }))).status, 204);
  assert.deepEqual((await store.runnersFor(ownerB)).map((r) => r.caps), [["current caps"]]);
  assert.equal((await routes.postEvent(request("events", { ...bBound, body: reply(bFresh.id, b.scope, "agent_msg") }))).status, 201);

  await pg.client`UPDATE devices SET user_id=${U1}, claimed_at=clock_timestamp() WHERE id=${ownerA.deviceId}`;
  const aAgain = await discover();
  assert.notEqual(aAgain.scope, a.scope);
  assert.equal((await routes.getEvents(request("events", aBound))).status, 412);
  await pg.client`UPDATE max_runners SET credential_hash=NULL WHERE id=${ownerA.deviceId}`;
  const aAgainBound = { ...h, scope: aAgain.scope };
  assert.equal((await routes.getEvents(request("events", aAgainBound))).status, 403);
  assert.equal((await routes.heartbeat(request("runners", { ...aAgainBound, body: { caps: [] } }))).status, 403);
  await pg.client`UPDATE max_runners SET credential_hash=${hash} WHERE id=${ownerA.deviceId}`;
  assert.equal((await routes.getEvents(request("events", aAgainBound))).status, 412);
  assert.notEqual((await discover()).scope, aAgain.scope);
});

test("forward key migration keeps a populated project and scopes identical slugs per user", async () => {
  await pg.client`INSERT INTO max_projects (id, user_id, name) VALUES ('ring', ${U1}, 'First project')`;
  await pg.apply("0011_max_project_keys");
  await pg.client`INSERT INTO max_projects (id, user_id, name) VALUES ('ring', ${U2}, 'Second project')`;
  const rows = await pg.client`SELECT id, user_id, name FROM max_projects ORDER BY user_id`;
  assert.deepEqual([...rows], [
    { id: "ring", user_id: U1, name: "First project" },
    { id: "ring", user_id: U2, name: "Second project" },
  ]);
  await assert.rejects(pg.client`INSERT INTO max_projects (id, user_id, name) VALUES ('ring', ${U1}, 'Duplicate')`, /max_projects_pkey/);
});

test("a fresh Max schema applies the forward key migration before its first project", async (t) => {
  const fresh = await startTestPostgres();
  t.after(() => fresh.close());
  await fresh.client.unsafe("CREATE TABLE users (id uuid PRIMARY KEY)");
  await fresh.apply("0009_arca_max");
  await fresh.apply("0011_max_project_keys");
  await fresh.client`INSERT INTO users (id) VALUES (${U1}), (${U2})`;
  await fresh.client`INSERT INTO max_projects (id, user_id, name) VALUES ('ring', ${U1}, 'First'), ('ring', ${U2}, 'Second')`;
  const projects = await fresh.client`SELECT id FROM max_projects`;
  assert.equal(projects.length, 2);
});

after(async () => { await pg?.close(); });
