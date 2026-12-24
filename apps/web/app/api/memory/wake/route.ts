import { createHash, timingSafeEqual } from "node:crypto";
import { sql } from "drizzle-orm";
import { db } from "@/lib/db/client";
import type { DbTransaction } from "@/lib/db/lock";

export const maxDuration = 180;

// The Mac picks a morning. Later that day the phone still lists the promise, but an alert held up by a
// failure must not come in the middle of the night.
const STALE = "8 hours";

function reply(status: number, value = {}) {
  return Response.json(value, { status, headers: { "cache-control": "no-store" } });
}

// Serialize only competing cron runs. A writer or an erase must be free to
// finish while the relay is answering. Never select the key or a record body.
async function wake(tx: DbTransaction, owner: string, url: string, key: string) {
  const [lock] = await tx.execute(sql`select pg_try_advisory_xact_lock(hashtextextended(${"wake:" + owner}, 0)) as held`);
  if (!lock.held) return;
  const [snapshot] = await tx.execute<{ epoch: string; first: string; due: string }>(sql`
    select k.epoch, extract(epoch from min(r.wake_at))::text as first,
      json_agg(json_build_object('id', r.id, 'at', r.wake_at, 'change', r.change))::text as due
    from memory_keys k join memory_records r using (owner)
    where k.owner = ${owner} and r.kind = 'promise' and r.deleted_at is null
      and r.wake_at between now() - ${STALE}::interval and now() - interval '20 minutes'
      and (k.last_wake_at is null or k.last_wake_at <= now() - interval '20 hours')
    group by k.owner`);
  if (!snapshot) return;
  const account = owner.slice(5);
  // Names this alert, so a repeated call is one, and the next morning's is another. The date in UTC
  // did neither: midnight there is nine in the morning in Seoul.
  const event = createHash("sha256").update([account, snapshot.epoch, snapshot.first].join(":")).digest("hex");
  const response = await fetch(url, {
    method: "POST", redirect: "error", signal: AbortSignal.timeout(5000),
    headers: { authorization: "Bearer " + key, "content-type": "application/json" },
    body: JSON.stringify({ account, event }),
  });
  if (!response.ok) throw new Error("relay");
  // Same lock order as sync and erase. A replacement epoch owns none of this batch.
  const updated = await tx.execute(sql`update memory_keys set last_wake_at = clock_timestamp()
    where owner = ${owner} and epoch = ${snapshot.epoch} returning 1`);
  if (!updated.length) return;
  await tx.execute(sql`
    update memory_records r set notified_wake_at = r.wake_at, wake_at = null
    from json_to_recordset(${snapshot.due}::json) as d(id text, at timestamptz, change bigint)
    where r.owner = ${owner} and r.kind = 'promise' and r.deleted_at is null
      and r.id = d.id and r.change = d.change and r.wake_at = d.at`);
}

export async function GET(request: Request) {
  const secret = process.env.CRON_SECRET?.trim();
  const supplied = Buffer.from(request.headers.get("authorization") ?? "");
  const expected = Buffer.from("Bearer " + secret);
  if (!secret || supplied.length !== expected.length || !timingSafeEqual(supplied, expected)) return reply(401);
  const url = process.env.ARCA_RELAY_WAKE_URL?.trim(), key = process.env.ARCA_RELAY_WAKE_KEY?.trim();
  if (!url || !key) return reply(503);
  try {
    const database = db();
    if (!database) return reply(503);
    const accounts = await database.execute<{ owner: string }>(sql`
      select owner from memory_records join memory_keys using (owner)
      where kind = 'promise' and deleted_at is null and wake_at <= now() - interval '20 minutes'
        and (wake_at < now() - ${STALE}::interval or last_wake_at is null or last_wake_at <= now() - interval '20 hours')
      group by owner order by random() limit 1000`);
    // ponytail: one after another. Accounts that keep failing cannot hold up the same others every time.
    const end = Date.now() + 120_000;
    let failed = 0;
    for (const { owner } of accounts) {
      if (Date.now() > end) break;
      try {
        await database.execute(sql`update memory_records set notified_wake_at = wake_at, wake_at = null
          where owner = ${owner} and kind = 'promise' and deleted_at is null and wake_at < now() - ${STALE}::interval`);
        await database.transaction(tx => wake(tx, owner, url, key));
      } catch { failed++; }
    }
    return reply(200, { checked: accounts.length, failed });
  } catch { return reply(503); }
}
