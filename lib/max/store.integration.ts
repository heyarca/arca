import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { startTestPostgres } from "../db/test-postgres.ts";
import { createMaxStore } from "./store.ts";

let pg: Awaited<ReturnType<typeof startTestPostgres>>;
let store: ReturnType<typeof createMaxStore>;
const U1 = "00000000-0000-0000-0000-000000000001", U2 = "00000000-0000-0000-0000-000000000002";
const ownerA = { userId: U1, deviceId: "synthetic-a" };
const ownerB = { userId: U2, deviceId: "synthetic-b" };
const siblingA = { userId: U1, deviceId: "synthetic-other-a" };
const message = (text: string) => ({ kind: "user_msg" as const, actor: "user", payload: { text }, clientId: "same-client-id" });

before(async () => {
  pg = await startTestPostgres();
  const { client } = pg;
  await client.unsafe(`CREATE TABLE users (id uuid PRIMARY KEY);
    CREATE TABLE devices (id text PRIMARY KEY, user_id uuid REFERENCES users(id));`);
  await client`INSERT INTO users (id) VALUES (${U1}), (${U2})`;
  await client`INSERT INTO devices (id, user_id) VALUES (${ownerA.deviceId}, ${U1}), (${siblingA.deviceId}, ${U1}), (${ownerB.deviceId}, ${U2})`;
  await pg.apply("0009_arca_max");
  store = createMaxStore(pg.database);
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

test("relink hides the previous owner's runner and refuses stale access", async () => {
  assert.equal(await store.heartbeat(ownerA, ["old caps"]), true);
  assert.deepEqual((await store.runnersFor(siblingA)).map((r) => r.caps), [["old caps"]]);
  await pg.client`UPDATE devices SET user_id=${U2} WHERE id=${ownerA.deviceId}`;
  const relinked = { ...ownerA, userId: U2 };

  assert.deepEqual(await store.runnersFor(siblingA), []);
  assert.deepEqual(await store.runnersFor(ownerB), []);
  assert.equal(await store.heartbeat(ownerA, ["stale caps"]), false);
  assert.equal(await store.appendEvent(ownerA, message("stale request")), null);
  assert.deepEqual(await store.eventsAfter(ownerA, 0), []);
  assert.deepEqual((await store.eventsAfter(siblingA, 0)).map((r) => r.payload.text), ["first"]);

  assert.equal(await store.heartbeat(relinked, ["current caps"]), true);
  assert.deepEqual((await store.runnersFor(ownerB)).map(({ id, caps }) => ({ id, caps })), [
    { id: ownerA.deviceId, caps: ["current caps"] },
  ]);
  assert.deepEqual(await store.runnersFor(siblingA), []);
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
