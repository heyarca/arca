import assert from "node:assert/strict";
import { randomBytes, randomUUID } from "node:crypto";
import { after, before, beforeEach, mock, test } from "node:test";
import { issueDeviceToken } from "../arca/device.ts";
import { issueSession } from "../arca/session.ts";
import { startTestPostgres } from "../db/test-postgres.ts";

delete process.env.DATABASE_URL;
process.env.ARCA_SESSION_SECRET = "fixture-session";
process.env.ARCA_DEVICE_SECRET = "fixture-device";
process.env.ARCA_BETA_SIGNING_SECRET = "fixture-invite";
const master = randomBytes(32).toString("base64");
const a = randomUUID(), b = randomUUID(), org = randomUUID();
const owner = "user:" + a;
const mac = issueDeviceToken(), phone = issueDeviceToken(), other = issueDeviceToken();
const web = await issueSession({ userId: a, organizationId: org, email: "one@example.test" });

// Substitute only the connection pool. Real credentials, handlers and transactions
// use the same Unix-socket cluster, including parallel calls on separate connections.
let pg: Awaited<ReturnType<typeof startTestPostgres>>;
mock.module(new URL("../db/client.ts", import.meta.url), {
  namedExports: { db: () => pg.database, hasDatabase: () => true },
});
const root = await import("../../app/api/memory/route.ts");
const routes = {
  status: root.GET, enable: root.PUT, erase: root.DELETE,
  sync: (await import("../../app/api/memory/sync/route.ts")).POST,
  records: (await import("../../app/api/memory/records/route.ts")).GET,
  answers: (await import("../../app/api/memory/answers/route.ts")).POST,
  export: (await import("../../app/api/memory/export/route.ts")).GET,
  reads: (await import("../../app/api/memory/reads/route.ts")).GET,
};
type Route = keyof typeof routes;
const methods = { status: "GET", enable: "PUT", erase: "DELETE", records: "GET", sync: "POST", answers: "POST", export: "GET", reads: "GET" };

before(async () => {
  pg = await startTestPostgres();
  for (const name of ["0000_aromatic_shen", "0001_married_namora", "0002_late_human_fly", "0003_dashing_tattoo",
    "0006_commitment_loop", "0008_people", "0015_cloud_memory"]) await pg.apply(name);
  // Organization sharing columns predate 0015 and live in the existing bootstrap.
  await (await import("../commitments/schema-bootstrap.ts")).ensureCommitmentSchema();
  await pg.client`INSERT INTO organizations (id, name) VALUES (${org}, 'Fixture')`;
  await pg.client`INSERT INTO users (id, organization_id, email)
    VALUES (${a}, ${org}, 'one@example.test'), (${b}, ${org}, 'two@example.test')`;
  await pg.client`INSERT INTO devices (id, user_id, organization_id)
    VALUES (${mac.deviceId}, ${a}, ${org}), (${phone.deviceId}, ${a}, ${org}), (${other.deviceId}, ${b}, ${org})`;
});
after(async () => { await pg?.close(); });
beforeEach(async () => {
  process.env.ARCA_MEMORY_KEY = master;
  await pg.client`TRUNCATE memory_keys, memory_records, memory_answers, memory_reads, memory_entries, memory_pages,
    memory_runs, memory_views, people, encounters, person_identities, memory_entry_people, commitments, commitment_nodes, feedback_events`;
});

async function call(name: Route, token: string, input?: unknown, status = 200) {
  const method = methods[name];
  const url = new URL("https://arca.test/api/memory" + (["status", "enable", "erase"].includes(name) ? "" : "/" + name));
  const headers = new Headers();
  if (token) headers.set("authorization", "Bearer " + token);
  if (method === "GET" && input) {
    for (const [k, v] of Object.entries(input)) url.searchParams.set(k, String(v));
  }
  const body = method === "GET" ? undefined : JSON.stringify(input);
  const res = await routes[name](new Request(url, { method, headers, body }));
  assert.equal(res.headers.get("cache-control"), "no-store");
  const content = await res.text();
  assert.equal(res.status, status, name + " " + content.slice(0, 120));
  if (name === "export" && status === 200) {
    assert.match(res.headers.get("content-disposition")!, /^attachment/);
    if (res.headers.get("content-type")?.startsWith("text/markdown")) return content;
  }
  return JSON.parse(content);
}

const enable = async (token = mac.token): Promise<string> => (await call("enable", token)).epoch;
const sync = (epoch: string, records: unknown[] = [], status = 200, token = mac.token, acked: string[] = []) =>
  call("sync", token, { epoch, records, acked }, status);
const person = (id: string, revision = 1, name = "ZeldaFixture") =>
  ({ kind: "person", id, revision, body: { name, aliases: ["QuasarFixture"] } });
const promise = { kind: "promise", id: "p", revision: 1, wakeAt: "2027-01-04T00:00:00Z", body: {
  action: "DeliverFixture", promisor: "me", status: "open", quote: "QuoteFixture",
  due: { day: "2027-01-05", timezone: "Asia/Seoul" }, source: { title: "TitleFixture", at: 1000 },
} };
const answer = { id: "reply", promiseId: "p", action: "snooze", until: 1900000000000 };
const erase = { confirm: "delete" };

test("all routes require accounts, refuse conflicting credentials and fail closed without a master key", async () => {
  const unlinked = issueDeviceToken();
  for (const name of Object.keys(routes) as Route[]) {
    await call(name, "", undefined, 401);
    await call(name, unlinked.token, undefined, 403);
    const conflict = await routes[name](new Request("https://arca.test", { method: methods[name],
      headers: { authorization: "Bearer " + web, "x-arca-device": other.token } }));
    assert.equal(conflict.status, 403);
    assert.equal(conflict.headers.get("cache-control"), "no-store");
    delete process.env.ARCA_MEMORY_KEY;
    await call(name, mac.token, undefined, 503);
    process.env.ARCA_MEMORY_KEY = master;
  }
  for (const bad of ["oops", master.slice(0, -1) + "!", Buffer.alloc(31).toString("base64")]) {
    process.env.ARCA_MEMORY_KEY = bad;
    await call("enable", mac.token, {}, 503);
  }
  assert.equal((await pg.client`SELECT * FROM memory_keys`).length, 0);
});

test("explicit enable, one writer, takeover and deletion fence late uploads", async () => {
  assert.equal((await sync(randomUUID(), [promise], 409)).error, "off");
  await call("enable", web, {}, 403);
  const epoch = await enable();
  assert.equal(await enable(), epoch);
  await sync(epoch, [promise]);
  await call("answers", phone.token, answer);
  assert.equal((await call("status", mac.token)).writer, "this");
  assert.equal((await call("status", phone.token)).writer, "other");
  assert.equal((await call("enable", phone.token, {}, 409)).error, "otherMac");
  assert.equal((await sync(epoch, [], 409, phone.token)).error, "otherMac");
  await sync(epoch, [], 409, web);
  const next = (await call("enable", phone.token, { takeover: true })).epoch;
  assert.notEqual(next, epoch);
  assert.equal((await call("records", web, { epoch }, 409)).error, "epoch");
  assert.equal((await sync(epoch, [promise], 409, phone.token)).error, "epoch");
  assert.deepEqual(await sync(next, [], 200, phone.token), { stored: 0, stale: 0, change: 0, answers: [] });
  await call("erase", web, { confirm: true }, 400);
  await call("erase", web, erase);
  assert.equal((await sync(next, [promise], 409, phone.token)).error, "off");
  assert.deepEqual(await call("status", web), { on: false, writer: null, records: 0, updatedAt: null });
  assert.notEqual(await enable(phone.token), next);
  assert.equal((await sync(next, [promise], 409, phone.token)).error, "epoch");
});

test("stale uploads cannot overwrite newer bodies or bring tombstones back", async () => {
  const epoch = await enable();
  const records = [person("a", 3), promise,
    { kind: "claim", id: "a", revision: 2, body: { subject: "a", text: "A claim", validFrom: 1234 } },
    { kind: "encounter", id: "e", revision: 5, body: { at: 1234, people: ["a"], via: "meeting" } }];
  assert.equal((await sync(epoch, records)).stored, 4);
  assert.deepEqual(await sync(epoch, records), { stored: 0, stale: 4, change: 4, answers: [] });
  assert.equal((await sync(epoch, [person("a", 2, "Late")])).stale, 1);
  assert.deepEqual((await call("records", phone.token, { epoch })).records[0], records[0]);
  const tombstone = { kind: "promise", id: "p", revision: 2, deleted: true };
  assert.equal((await sync(epoch, [tombstone])).change, 5);
  assert.equal((await sync(epoch, [promise])).stale, 1);
  assert.deepEqual(await call("records", phone.token, { epoch, after: 4 }), { records: [tombstone], change: 5, more: false });
  assert.equal((await call("status", web)).records, 3);
  const [row] = await pg.client`SELECT body, wake_at FROM memory_records WHERE id = 'p'`;
  assert.deepEqual(row, { body: null, wake_at: null });
  await call("answers", phone.token, answer, 404);
});

test("strict input bounds, including streamed payload size, reject the entire batch without a read", async () => {
  const epoch = await enable();
  for (const bad of [
    { ...promise, body: { ...promise.body, quote: "q".repeat(201) } },
    { ...promise, body: { ...promise.body, source: { ...promise.body.source, transcript: "private-text" } } },
    { ...promise, body: { ...promise.body, due: { day: "2026-02-30", timezone: "UTC" } } },
    { ...person("x"), owner: "user:" + b }, person("../x"), person("x", -1),
    { kind: "claim", id: "y", revision: 1, body: { subject: "p", text: "x".repeat(501) } },
    { kind: "person", id: "x", revision: 1, deleted: true, body: { name: "private-text" } },
  ]) assert.deepEqual(await sync(epoch, [person("valid"), bad], 400), { error: "invalid" });
  await sync(epoch, Array.from({ length: 201 }, (_, i) => person(String(i))), 400);
  await sync(epoch, [person("x", 1, "x".repeat(1024 * 1024))], 413);
  await call("records", phone.token, { epoch, limit: -1 }, 400);
  await call("enable", mac.token, { owner: "user:" + b }, 400);
  assert.equal((await call("status", web)).records, 0);
  assert.deepEqual(await call("reads", web), { reads: [] });
  assert.equal((await sync(epoch, Array.from({ length: 200 }, (_, i) => person(String(i))))).stored, 200);
});

test("answers are scoped, idempotent, conflict checked and redelivered until acknowledged", async () => {
  const epoch = await enable(), second = await enable(other.token);
  await sync(epoch, [promise]);
  await call("answers", other.token, answer, 404);
  await sync(second, [promise], 200, other.token);
  const drop = { id: "reply", promiseId: "p", action: "drop" };
  await call("answers", other.token, drop);
  await call("answers", phone.token, answer);
  await call("answers", phone.token, { ...answer });
  await call("answers", phone.token, drop, 409);
  await call("answers", phone.token, { ...drop, action: "snooze" }, 400);
  for (let i = 0; i < 2; i++) assert.deepEqual((await sync(epoch)).answers, [answer]);
  assert.deepEqual((await sync(epoch, [], 200, mac.token, ["reply"])).answers, []);
  assert.deepEqual((await sync(epoch)).answers, []);
  assert.deepEqual((await sync(second, [], 200, other.token)).answers, [drop]);
  await sync(epoch, [{ ...promise, revision: 2, body: { ...promise.body, status: "done" } }]);
  await call("answers", phone.token, drop, 409);
});

test("four private tables have no cleartext content and RLS hides even granted rows", async () => {
  const epoch = await enable();
  await sync(epoch, [promise, person("a")]);
  await call("answers", phone.token, answer);
  await call("records", phone.token, { epoch });
  const tables = ["memory_keys", "memory_records", "memory_answers", "memory_reads"];
  await pg.client`CREATE ROLE limited_reader NOLOGIN NOBYPASSRLS`;
  for (const table of tables) {
    const rows = await pg.client`SELECT * FROM ${pg.client(table)}`;
    assert.ok(rows.length);
    assert.doesNotMatch(JSON.stringify(rows), /ZeldaFixture|QuasarFixture|DeliverFixture|QuoteFixture|TitleFixture|snooze|1900000000000/);
    await pg.client`GRANT SELECT ON ${pg.client(table)} TO limited_reader`;
  }
  await pg.client.begin(async tx => {
    await tx`SET LOCAL ROLE limited_reader`;
    for (const table of tables) assert.equal((await tx`SELECT * FROM ${tx(table)}`).length, 0);
  });
});

test("row, owner and epoch substitution, damaged answers and wrong master fail closed", async () => {
  const epoch = await enable(), second = await enable(other.token);
  await sync(epoch, [person("one"), person("two"), promise]);
  await sync(second, [person("one", 1, "Different")], 200, other.token);
  await call("answers", phone.token, answer);
  const [{ body }] = await pg.client`SELECT body FROM memory_records WHERE owner = ${owner} AND id = 'one'`;
  const [{ wrapped_key }] = await pg.client`SELECT wrapped_key FROM memory_keys WHERE owner = ${owner}`;
  const before = await call("reads", web);
  process.env.ARCA_MEMORY_KEY = randomBytes(32).toString("base64");
  await call("records", web, { epoch }, 503);
  await sync(epoch, [person("never")], 503);
  process.env.ARCA_MEMORY_KEY = master;
  await pg.client`UPDATE memory_records SET body = ${body} WHERE owner = ${owner} AND id = 'two'`;
  await call("records", web, { epoch }, 503);
  await call("export", web, {}, 503);
  await pg.client`UPDATE memory_records SET body = ${body} WHERE owner <> ${owner} AND id = 'one'`;
  await call("records", other.token, { epoch: second }, 503);
  await pg.client`UPDATE memory_keys SET wrapped_key = ${wrapped_key} WHERE owner <> ${owner}`;
  await call("export", other.token, {}, 503);
  await pg.client`UPDATE memory_answers SET id = 'moved' WHERE owner = ${owner}`;
  await sync(epoch, [person("rollback")], 503);
  assert.equal((await call("status", web)).records, 3);
  assert.deepEqual(await call("reads", web), before);
  const next = (await call("enable", phone.token, { takeover: true })).epoch;
  await sync(next, [person("one")], 200, phone.token);
  await pg.client`UPDATE memory_records SET body = ${body} WHERE owner = ${owner}`;
  await call("records", web, { epoch: next }, 503);
  await pg.client`UPDATE memory_keys SET wrapped_key = ${wrapped_key} WHERE owner = ${owner}`;
  await sync(next, [], 503, phone.token);
});

test("paging across concurrent writes follows commit order even for unrelated Mac revisions", async () => {
  const epoch = await enable();
  const batch = (prefix: string) => Array.from({ length: 12 }, (_, i) => person(prefix + i, 99 - i));
  const first = batch("a"), second = batch("b"), third = batch("c");
  await sync(epoch, first);
  const page = (after: number) => call("records", phone.token, { epoch, after, limit: 3 });
  const start = await page(0);
  assert.equal(start.more, true);
  const [left, right, concurrent] = await Promise.all([sync(epoch, second), sync(epoch, third), page(start.change)]);
  assert.deepEqual([left.change, right.change].sort((x, y) => x - y), [24, 36]);
  const seen = [...start.records];
  let result = concurrent;
  for (;;) {
    seen.push(...result.records);
    if (!result.more) break;
    assert.ok(seen.length < 36);
    result = await page(result.change);
  }
  assert.equal(result.change, 36);
  assert.deepEqual(seen.map(r => r.id).sort(), [...first, ...second, ...third].map(r => r.id).sort());
});

test("audit counts, retention and failure roll back writes, acks and reads", async () => {
  const epoch = await enable();
  await pg.client`INSERT INTO memory_reads (owner, at, who, why, count)
    VALUES (${owner}, now() - interval '91 days', 'web', 'export', 666)`;
  assert.deepEqual(await call("reads", web), { reads: [] });
  await sync(epoch, [promise, person("x")]);
  await call("answers", phone.token, answer);
  await sync(epoch);
  await call("records", phone.token, { epoch, limit: 1 });
  await call("records", web, { epoch, after: 2 });
  await call("export", web, { format: "md" });
  await call("records", web, { epoch: randomUUID() }, 409);
  await call("answers", phone.token, { ...answer, id: "missing", promiseId: "x" }, 404);
  const { reads } = await call("reads", web);
  assert.deepEqual(reads.map(({ who, why, count }: {who: string; why: string; count: number}) => [who, why, count]), [
    ["web", "export", 3], ["device", "phone", 1], ["mac", "sync", 1],
  ]);
  assert.equal((await pg.client`SELECT * FROM memory_reads`).length, 3);
  await pg.client`ALTER TABLE memory_reads ADD CONSTRAINT block_reads CHECK (false) NOT VALID`;
  try {
    await call("answers", phone.token, { ...answer, id: "second" });
    await sync(epoch, [person("uncommitted")], 503, mac.token, [answer.id]);
    await call("records", web, { epoch }, 503);
    await call("export", web, {}, 503);
    assert.equal((await call("status", web)).records, 2);
    assert.deepEqual(await call("reads", web), { reads });
  } finally {
    await pg.client`ALTER TABLE memory_reads DROP CONSTRAINT block_reads`;
  }
  assert.deepEqual((await sync(epoch)).answers, [answer, { ...answer, id: "second" }]);
});

async function legacy(user: string, device: string, marker: string) {
  const owner = "user:" + user, old = "device:" + device;
  const sql = pg.client;
  const [{ id: person }] = await sql`INSERT INTO people (owner, slug, name) VALUES (${old}, 'someone', ${marker}) RETURNING id`;
  await sql`INSERT INTO person_identities (owner, kind, value, person_id) VALUES (${old}, 'handle', ${marker}, ${person})`;
  await sql`INSERT INTO encounters (owner, person_id, at, via, source, note)
    VALUES (${old}, ${person}, now(), 'meeting', 'manual', ${marker})`;
  const [{ id: entry }] = await sql`INSERT INTO memory_entries (owner, text) VALUES (${owner}, ${marker}) RETURNING id`;
  await sql`INSERT INTO memory_entry_people (entry_id, person_id) VALUES (${entry}, ${person})`;
  await sql`INSERT INTO memory_pages (owner, slug, title, summary, body, person_id)
    VALUES (${old}, 'notes', ${marker}, 'summary', ${marker}, ${person})`;
  await sql`INSERT INTO memory_views (owner, name, body) VALUES (${owner}, 'work', ${marker})`;
  await sql`INSERT INTO memory_runs (owner, error) VALUES (${old}, ${marker})`;
  const [{ id: personal }] = await sql`INSERT INTO commitments (user_id, title, outcome, person_id)
    VALUES (${user}, ${marker}, 'outcome', ${person}) RETURNING id`;
  const [{ id: shared }] = await sql`INSERT INTO commitments (user_id, organization_id, title, outcome, person_id)
    VALUES (${user}, ${org}, 'TeamFixture', 'shared', ${person}) RETURNING id`;
  const [{ id: node }] = await sql`INSERT INTO commitment_nodes (commitment_id, position, title, kind, evidence)
    VALUES (${personal}, 1, 'step', 'verify', ${marker}) RETURNING id`;
  await sql`INSERT INTO feedback_events (user_id, node_id, rail, value, note) VALUES (${user}, ${node}, 'step', 'ok', ${marker})`;
  await sql`INSERT INTO feedback_events (user_id, commitment_id, rail, value) VALUES (${user}, ${shared}, 'shared', 'keep')`;
  return shared;
}

test("same IDs across accounts, device remnants, both exports and full deletion with shared commitments", async () => {
  const shared = await legacy(a, phone.deviceId, "LegacyAlpha");
  await legacy(b, other.deviceId, "LegacyBeta");
  const epoch = await enable(), second = await enable(other.token);
  await sync(epoch, [promise, person("one", 1, "CloudAlpha")]);
  await sync(second, [{ ...promise, body: { ...promise.body, action: "CloudBeta" } }], 200, other.token);
  await call("answers", phone.token, answer);
  await call("answers", other.token, { id: answer.id, promiseId: "p", action: "done" });
  assert.equal((await call("status", other.token)).records, 1);
  assert.equal((await call("status", web)).records, 2);
  for (const [token, cursor, mine, theirs] of [
    [web, epoch, "Alpha", "Beta"], [other.token, second, "Beta", "Alpha"],
  ]) {
    const page = await call("records", token, { epoch: cursor });
    assert.match(JSON.stringify(page), new RegExp("Cloud" + mine));
    assert.doesNotMatch(JSON.stringify(page), new RegExp(theirs));
    const json = await call("export", token);
    const md = await call("export", token, { format: "md" });
    for (const text of [JSON.stringify(json), md]) {
      assert.match(text, new RegExp("Legacy" + mine));
      assert.match(text, new RegExp("Cloud" + mine));
      assert.doesNotMatch(text, new RegExp(theirs + "|TeamFixture"));
    }
    for (const field of ["memory_entries", "memory_views", "memory_pages", "memory_entry_people", "people", "person_identities",
      "encounters", "commitments", "commitment_nodes", "feedback_events", "answers"]) assert.equal(json[field].length, 1, field);
    assert.equal(json.answers[0].action, token === web ? "snooze" : "done");
    assert.equal((await call("reads", token)).reads[0].count, 11 + page.records.length);
  }
  const before = await call("reads", other.token);
  await call("erase", web, erase);
  assert.deepEqual(await call("reads", web), { reads: [] });
  assert.deepEqual(await call("reads", other.token), before);
  const [{ person_id, title }] = await pg.client`SELECT person_id, title FROM commitments WHERE id = ${shared}`;
  assert.equal(person_id, null);
  assert.equal(title, "TeamFixture");
  assert.equal((await pg.client`SELECT * FROM feedback_events WHERE commitment_id = ${shared}`).length, 1);
  assert.equal((await pg.client`SELECT * FROM memory_runs WHERE error = 'LegacyAlpha'`).length, 0);
  assert.equal((await pg.client`SELECT * FROM memory_runs WHERE error = 'LegacyBeta'`).length, 1);
  await call("records", phone.token, { epoch }, 409);
  await call("answers", phone.token, answer, 409);
  assert.equal((await sync(epoch, [promise], 409)).error, "off");
  for (const rows of Object.values(await call("export", web))) assert.deepEqual(rows, []);
  assert.doesNotMatch(await call("export", web, { format: "md" }), /Alpha|Beta|TeamFixture/);
  assert.match(JSON.stringify(await call("export", other.token)), /LegacyBeta/);
  assert.equal((await sync(second, [], 200, other.token)).answers[0].action, "done");
  await call("erase", other.token, erase);
  for (const rows of Object.values(await call("export", other.token))) assert.deepEqual(rows, []);
});

test("legacy export and erase also work before opt-in and roll back on a foreign key failure", async () => {
  await legacy(a, phone.deviceId, "LegacyOnly");
  assert.match(JSON.stringify(await call("export", web)), /LegacyOnly/);
  await pg.client`CREATE TABLE fixture_reference (id uuid REFERENCES people(id))`;
  try {
    await pg.client`INSERT INTO fixture_reference SELECT id FROM people`;
    await call("erase", web, erase, 503);
    assert.equal((await call("reads", web)).reads.length, 1);
    assert.equal((await call("export", web)).commitment_nodes.length, 1);
  } finally {
    await pg.client`DROP TABLE fixture_reference`;
  }
  await call("erase", web, erase);
  assert.deepEqual(await call("reads", web), { reads: [] });
  for (const rows of Object.values(await call("export", web))) assert.deepEqual(rows, []);
});

test("a device reassigned after authentication cannot read the previous account", async () => {
  const epoch = await enable();
  await sync(epoch, [promise]);
  const transient = issueDeviceToken();
  await pg.client`INSERT INTO devices (id, user_id, organization_id) VALUES (${transient.deviceId}, ${a}, ${org})`;
  let pending: ReturnType<typeof call> | undefined;
  await pg.client.begin(async tx => {
    await tx`SELECT id FROM users WHERE id = ${a} FOR UPDATE`;
    pending = call("records", transient.token, { epoch }, 403);
    for (let i = 0; i < 100; i++) {
      const blocked = await pg.client`SELECT 1 FROM pg_stat_activity WHERE wait_event_type = 'Lock' AND query LIKE '%"users"%'`;
      if (blocked.length) {
        await tx`UPDATE devices SET user_id = ${b} WHERE id = ${transient.deviceId}`;
        return;
      }
      await new Promise(resolve => setTimeout(resolve, 5));
    }
    assert.fail("reader never reached the account lock");
  });
  assert.deepEqual(await pending, { error: "accountChanged" });
  assert.equal((await call("reads", web)).reads.length, 0);
});

test("unrelated feedback survives erasing a referenced personal commitment", async () => {
  await legacy(a, phone.deviceId, "MemoryA");
  await pg.client`INSERT INTO feedback_events (user_id, commitment_id, node_id, rail, value, note)
    SELECT ${b}, commitment_id, id, 'step', 'ok', 'ForeignFeedback' FROM commitment_nodes`;
  assert.doesNotMatch(JSON.stringify(await call("export", web)), /ForeignFeedback/);
  await call("erase", web, erase);
  const [row] = await pg.client`SELECT note, commitment_id, node_id FROM feedback_events WHERE user_id = ${b}`;
  assert.deepEqual(row, { note: "ForeignFeedback", commitment_id: null, node_id: null });
});

/** A consolidation whose model answers only after `meanwhile` has happened. */
async function consolidate(meanwhile: () => Promise<unknown>) {
  const { consolidateOwnerNow } = await import("../brain/consolidate.ts");
  const input = { pages: [{ slug: "work", title: "ReturnedFixture", summary: "s", body: "ReturnedFixture", edges: [] }],
    views: { recent: "ReturnedFixture" }, delete_slugs: [] };
  const model = { messages: { create: async () => {
    await meanwhile();
    return { stop_reason: "tool_use", content: [{ type: "tool_use", input }] };
  } } };
  return consolidateOwnerNow(pg.database, model as never, owner);
}

test("a consolidation that was waiting for its model cannot bring erased memory back", async () => {
  await pg.client`INSERT INTO memory_entries (owner, text) VALUES (${owner}, 'one'), (${owner}, 'two')`;
  assert.equal((await consolidate(() => call("erase", web, erase))).ok, false);
  for (const rows of Object.values(await call("export", web))) assert.deepEqual(rows, []);
  // One forgotten entry also voids the batch: the text that came back was written from it.
  await pg.client`INSERT INTO memory_entries (owner, text) VALUES (${owner}, 'one'), (${owner}, 'two')`;
  const forgotten = await consolidate(async () => pg.client`UPDATE memory_entries SET deleted_at = now() WHERE text = 'one'`);
  assert.equal(forgotten.ok, false);
  assert.equal((await pg.client`SELECT * FROM memory_pages`).length, 0);
  assert.equal((await consolidate(async () => undefined)).ok, true);
  assert.equal((await pg.client`SELECT * FROM memory_pages`).length, 1);
  assert.equal((await pg.client`SELECT * FROM memory_entries WHERE consolidated_at IS NOT NULL`).length, 1);
});

test("an erase that starts while consolidated pages are being saved still removes them", async () => {
  await pg.client`INSERT INTO memory_entries (owner, text) VALUES (${owner}, 'one')`;
  // Holds the save after its pages are written and before it commits.
  await pg.client`CREATE FUNCTION slow_view() RETURNS trigger AS 'BEGIN PERFORM pg_sleep(0.5); RETURN NEW; END' LANGUAGE plpgsql`;
  await pg.client`CREATE TRIGGER slow_view BEFORE INSERT ON memory_views FOR EACH ROW EXECUTE FUNCTION slow_view()`;
  try {
    const saving = consolidate(async () => undefined);
    await new Promise((r) => setTimeout(r, 250));
    await call("erase", web, erase);
    assert.equal((await saving).ok, true);
    for (const rows of Object.values(await call("export", web))) assert.deepEqual(rows, []);
  } finally {
    await pg.client`DROP FUNCTION slow_view CASCADE`;
  }
});

test("memory from an invite with the account's own address is exported and erased with it", async () => {
  await pg.client`INSERT INTO memory_entries (owner, text)
    VALUES ('email:One@example.test', 'InviteFixture'), ('email:two@example.test', 'OtherFixture')`;
  assert.deepEqual((await call("export", web)).memory_entries.map((r: { text: string }) => r.text), ["InviteFixture"]);
  await call("erase", web, erase);
  assert.deepEqual((await pg.client`SELECT text FROM memory_entries`).map((r) => r.text), ["OtherFixture"]);
});

test("an invite that only ever saved people is exported and erased too", async () => {
  const [{ id }] = await pg.client`INSERT INTO people (owner, slug, name) VALUES ('email:one@example.test', 'p', 'InvitePerson') RETURNING id`;
  await pg.client`INSERT INTO encounters (owner, person_id, at, via, source) VALUES ('email:one@example.test', ${id}, now(), 'ring', 'manual')`;
  assert.equal((await call("export", web)).people[0].name, "InvitePerson");
  await call("erase", web, erase);
  assert.equal((await pg.client`SELECT * FROM people`).length + (await pg.client`SELECT * FROM encounters`).length, 0);
});

test("turning the copy off keeps what the phone saved on its own", async () => {
  await pg.client`INSERT INTO memory_entries (owner, text) VALUES (${owner}, 'PhoneFixture')`;
  const epoch = await enable();
  await sync(epoch, [promise]);
  await call("answers", phone.token, answer);
  await call("erase", web, { confirm: "copy" });
  assert.equal((await sync(epoch, [promise], 409)).error, "off");
  const left = await call("export", web);
  assert.deepEqual([left.records, left.answers, left.memory_entries.length], [[], [], 1]);
});

test("board tasks nobody else can see are personal, and only those", async () => {
  const solo = randomUUID();
  await pg.client`INSERT INTO organizations (id, name) VALUES (${solo}, 'Solo')`;
  for (const [org_, title] of [[solo, "SoloFixture"], [org, "SharedFixture"]]) {
    await pg.client`INSERT INTO commitments (user_id, organization_id, title, outcome) VALUES (${a}, ${org_}, ${title}, 'x')`;
  }
  await pg.client`UPDATE users SET organization_id = ${solo} WHERE id = ${a}`;
  try {
    const titles = (await call("export", web)).commitments.map((r: { title: string }) => r.title);
    assert.deepEqual(titles, ["SoloFixture"]);
    await call("erase", web, erase);
    assert.deepEqual((await pg.client`SELECT title FROM commitments`).map((r) => r.title), ["SharedFixture"]);
  } finally {
    await pg.client`UPDATE users SET organization_id = ${org} WHERE id = ${a}`;
  }
});

test("an account has room for a lifetime and not for an attacker", async () => {
  const epoch = await enable();
  await sync(epoch, [promise]);
  await pg.client`INSERT INTO memory_records (owner, kind, id, revision, change, body)
    SELECT ${owner}, 'claim', 'c' || n, 1, 1000 + n, 'x' FROM generate_series(1, 49999) n`;
  await pg.client`UPDATE memory_keys SET change = 60000 WHERE owner = ${owner}`;
  assert.deepEqual(await sync(epoch, [person("new")], 413), { error: "full" });
  assert.equal((await sync(epoch, [{ ...promise, revision: 2 }, { kind: "claim", id: "c1", revision: 2, deleted: true }])).stored, 2);
  await pg.client`INSERT INTO memory_answers (owner, id, body) SELECT ${owner}, 'a' || n, 'x' FROM generate_series(1, 500) n`;
  assert.deepEqual(await call("answers", phone.token, answer, 413), { error: "full" });
  // Accounts made for a device nobody signed in on can be created without limit.
  await pg.client`UPDATE users SET email = 'dev-1@arca.device' WHERE id = ${b}`;
  try {
    assert.deepEqual(await call("enable", other.token, {}, 403), { error: "accountRequired" });
  } finally {
    await pg.client`UPDATE users SET email = 'two@example.test' WHERE id = ${b}`;
  }
});

test("a device that was never linked cannot become the writer through a session", async () => {
  const stranger = issueDeviceToken();
  const put = (await routes.enable(new Request("https://arca.test/api/memory", { method: "PUT", body: "{}",
    headers: { authorization: "Bearer " + web, "x-arca-device": stranger.token } })));
  assert.equal(put.status, 403);
  assert.deepEqual(await put.json(), { error: "deviceRequired" });
});

test("linking a device while its memory is being consolidated moves everything", async () => {
  const { consolidateOwnerNow } = await import("../brain/consolidate.ts");
  const { promoteOwner } = await import("../people/promote.ts");
  const old = "device:" + phone.deviceId;
  await pg.client`INSERT INTO memory_entries (owner, text) VALUES (${old}, 'one')`;
  await pg.client`INSERT INTO memory_pages (owner, slug, title, summary, body) VALUES (${old}, 'work', 't', 's', 'b')`;
  // Consolidation holds its entries here, while linking has reached the pages.
  await pg.client`CREATE FUNCTION slow_page() RETURNS trigger AS 'BEGIN PERFORM pg_sleep(0.5); RETURN NEW; END' LANGUAGE plpgsql`;
  await pg.client`CREATE TRIGGER slow_page BEFORE INSERT ON memory_pages FOR EACH ROW EXECUTE FUNCTION slow_page()`;
  try {
    const input = { pages: [{ slug: "work", title: "New", summary: "s", body: "b", edges: [] }], views: {}, delete_slugs: [] };
    const model = { messages: { create: async () => ({ stop_reason: "tool_use", content: [{ type: "tool_use", input }] }) } };
    const saving = consolidateOwnerNow(pg.database, model as never, old);
    await new Promise((r) => setTimeout(r, 200));
    await promoteOwner(pg.database, old, owner, a);
    assert.equal((await saving).ok, true);
    assert.equal((await pg.client`SELECT * FROM memory_pages WHERE owner = ${old}`).length, 0);
    assert.equal((await pg.client`SELECT * FROM memory_pages WHERE owner = ${owner} AND title = 'New'`).length, 1);
  } finally {
    await pg.client`DROP FUNCTION slow_page CASCADE`;
  }
});

const cron = (await import("../../app/api/memory/wake/route.ts")).GET;
async function runWake(secret = "fixture-cron", status = 200) {
  const res = await cron(new Request("https://arca.test/api/memory/wake", {
    headers: secret ? { authorization: "Bearer " + secret } : {},
  }));
  assert.equal(res.status, status);
  assert.equal(res.headers.get("cache-control"), "no-store");
  return res.json();
}

const due = (minutes: number, id = "p", revision = 1) =>
  ({ ...promise, id, revision, wakeAt: Date.now() - minutes * 60000 });

function relay(t: import("node:test").TestContext, accept: (account: string) => Promise<number>) {
  process.env.CRON_SECRET = "fixture-cron";
  process.env.ARCA_RELAY_WAKE_URL = "https://relay.invalid/wake";
  process.env.ARCA_RELAY_WAKE_KEY = "fixture-worker";
  const requests: { account: string; event: string }[] = [];
  t.mock.method(globalThis, "fetch", async (url: string, options: RequestInit) => {
    assert.equal(url, "https://relay.invalid/wake");
    assert.equal(options.method, "POST");
    assert.equal(new Headers(options.headers).get("authorization"), "Bearer fixture-worker");
    const body = JSON.parse(String(options.body));
    assert.deepEqual(Object.keys(body).sort(), ["account", "event"]);
    assert.match(body.event, /^[a-f0-9]{64}$/);
    requests.push(body);
    return new Response(null, { status: await accept(body.account) });
  });
  return requests;
}

test("wake requires both secrets and a URL, waits twenty minutes and expires old times without a body read", async t => {
  const requests = relay(t, async () => 202);
  const epoch = await enable();
  const old = due(481, "old");
  await sync(epoch, [due(19), old]);
  await runWake("", 401);
  await runWake("wrong", 401);
  delete process.env.CRON_SECRET;
  await runWake("undefined", 401);
  process.env.CRON_SECRET = "fixture-cron";
  for (const key of ["ARCA_RELAY_WAKE_URL", "ARCA_RELAY_WAKE_KEY"]) {
    const saved = process.env[key];
    delete process.env[key];
    await runWake("fixture-cron", 503);
    process.env[key] = saved;
  }
  assert.equal((await pg.client`select id from memory_records where wake_at is not null`).length, 2);
  await runWake();
  assert.deepEqual([...(await pg.client`select id from memory_records where wake_at is not null`)], [{ id: "p" }]);
  assert.equal(requests.length, 0);
  // Too late for an alert, not too late for the phone's list.
  const listed = (await call("records", phone.token, { epoch })).records.find((r: { id: string }) => r.id === "old");
  assert.equal(listed.wakeAt, new Date(old.wakeAt).toISOString());
  await pg.client`update memory_records set body = 'unreadable', wake_at = now() - interval '20 minutes' where id = 'p'`;
  delete process.env.ARCA_MEMORY_KEY;
  assert.equal((await runWake()).failed, 0);
  assert.equal(requests.length, 1);
  assert.equal((await pg.client`select id from memory_records where wake_at is not null`).length, 0);
});

test("wake groups many promises, serializes two runs, keeps the phone's wake and honors twenty hours", async t => {
  const epoch = await enable();
  const rows = [due(21), due(29, "second")];
  await sync(epoch, rows);
  const requests = relay(t, async () => {
    await new Promise(resolve => setTimeout(resolve, 80));
    return 202;
  });
  await Promise.all([runWake(), runWake()]);
  assert.equal(requests.length, 1);
  assert.equal((await pg.client`select id from memory_records where wake_at is not null`).length, 0);
  assert.equal((await call("records", phone.token, { epoch })).records[0].wakeAt, new Date(rows[0].wakeAt).toISOString());
  await sync(epoch, [due(30, "third"), { ...promise, revision: 2, wakeAt: undefined }]);
  assert.equal((await call("records", phone.token, { epoch, after: 3 })).records[0].wakeAt, undefined);
  await pg.client`update memory_keys set last_wake_at = now() - interval '19 hours 59 minutes'`;
  await runWake();
  assert.equal(requests.length, 1);
  await pg.client`update memory_keys set last_wake_at = now() - interval '20 hours'`;
  await runWake();
  assert.equal(requests.length, 2);
  // The relay keeps each event for a day. The next alert must not look like the last one to it.
  assert.notEqual(requests[0].event, requests[1].event);
});

test("a failed relay changes nothing for that account, retries the same event and never logs private data", async t => {
  const epoch = await enable();
  await sync(epoch, [due(42)]);
  await sync(await enable(other.token), [due(32)], 200, other.token);
  let down = true;
  const requests = relay(t, async account => down && account === a ? 503 : 202);
  const logs: unknown[] = [];
  for (const method of ["log", "error", "warn", "info"] as const) t.mock.method(console, method, (...args: unknown[]) => logs.push(args));
  assert.deepEqual(await runWake(), { checked: 2, failed: 1 });
  const pending = await pg.client`select owner from memory_records join memory_keys using (owner)
    where wake_at is not null and last_wake_at is null`;
  assert.deepEqual([...pending], [{ owner }]);
  down = false;
  assert.deepEqual(await runWake(), { checked: 1, failed: 0 });
  assert.deepEqual(requests.slice(0, 2).map(r => r.account).sort(), [a, b].sort());
  const mine = requests.filter(r => r.account === a);
  assert.equal(mine.length, 2);
  assert.equal(mine[0].event, mine[1].event);
  assert.notEqual(mine[0].event, requests.find(r => r.account === b)!.event);
  assert.doesNotMatch(JSON.stringify(logs), new RegExp(a + "|" + b + "|DeliverFixture|QuoteFixture"));
});

test("a later Mac wake and an account turned off during delivery survive the cron commit", async t => {
  const epoch = await enable();
  await sync(epoch, [due(32)]);
  await sync(await enable(other.token), [due(28)], 200, other.token);
  const moved = due(-60, "p", 2);
  relay(t, async account => {
    if (account === a) await sync(epoch, [moved]);
    else await call("erase", other.token, { confirm: "copy" });
    return 200;
  });
  assert.deepEqual(await runWake(), { checked: 2, failed: 0 });
  const rows = await pg.client`select owner, wake_at from memory_records`;
  assert.equal(rows.length, 1);
  assert.equal(rows[0].owner, owner);
  assert.equal(new Date(rows[0].wake_at).getTime(), moved.wakeAt);
  assert.equal((await call("status", other.token)).on, false);
});

test("the iPhone fixture matches the actual records response", async () => {
  const epoch = await enable();
  await sync(epoch, [person("me", 1, "Me"), person("friend", 1, "Mina"),
    { ...promise, body: { ...promise.body, promisor: "me", beneficiary: "friend" } },
    { kind: "promise", id: "past", revision: 2, deleted: true },
    { kind: "encounter", id: "e", revision: 1, body: { at: 1234, people: ["friend"], via: "recording" } },
    { kind: "claim", id: "c", revision: 1, body: { subject: "friend", text: "Designer" } }]);
  assert.equal((await call("answers", phone.token, { ...answer, epoch: randomUUID() }, 409)).error, "epoch");
  await call("answers", phone.token, { ...answer, epoch });
  assert.deepEqual((await sync(epoch)).answers, [answer]);
  const page = await call("records", phone.token, { epoch });
  const file = new URL("../../../mobile/Packages/ArcaVoiceKit/Tests/ArcaVoiceKitTests/Fixtures/memory-page.json", import.meta.url);
  const fs = await import("node:fs");
  assert.deepEqual(page, JSON.parse(fs.readFileSync(file, "utf8")));
});
