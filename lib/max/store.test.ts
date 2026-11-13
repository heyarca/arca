import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import postgres from "postgres";
import { readFileSync } from "node:fs";

const url = process.env.MAX_TEST_DATABASE_URL!;
process.env.DATABASE_URL = url;
const sql = postgres(url);
const U1 = "00000000-0000-0000-0000-000000000001", U2 = "00000000-0000-0000-0000-000000000002";

before(async () => {
  await sql.unsafe(`DROP TABLE IF EXISTS max_events, max_projects, max_runners CASCADE;
    CREATE TABLE IF NOT EXISTS users (id uuid PRIMARY KEY);
    INSERT INTO users (id) VALUES ('${U1}'),('${U2}') ON CONFLICT DO NOTHING;`);
  await sql.unsafe(readFileSync("drizzle/0009_arca_max.sql", "utf8"));
});

test("append, idempotent clientId, read after, per-user isolation, append-only", async () => {
  const { appendEvent, eventsAfter } = await import("./store.ts");
  const a = await appendEvent(U1, { kind: "user_msg", actor: "user", payload: { text: "hi" }, clientId: "c1" });
  const again = await appendEvent(U1, { kind: "user_msg", actor: "user", payload: { text: "hi" }, clientId: "c1" });
  assert.equal(again.id, a.id);
  await appendEvent(U2, { kind: "user_msg", actor: "user", payload: { text: "other" } });
  const rows = await eventsAfter(U1, 0);
  assert.deepEqual(rows.map((r) => r.payload.text), ["hi"]);
  await assert.rejects(sql`UPDATE max_events SET kind='x' WHERE id=${a.id}`, /append-only/);
  await assert.rejects(sql`DELETE FROM max_events WHERE id=${a.id}`, /append-only/);
});

after(async () => { await sql.end(); });
