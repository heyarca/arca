import { and, asc, eq, gt } from "drizzle-orm";
import { memoryAnswers, memoryRecords } from "@/lib/db/schema";
import { type Context, openKey, reject } from "./http";
import { unseal } from "./seal";

export async function readRecords(ctx: Context, after = 0, limit?: number) {
  const { tx, owner, key } = ctx;
  if (!key) reject(409, "off");
  const dataKey = openKey(ctx);
  const query = tx.select().from(memoryRecords)
    .where(and(eq(memoryRecords.owner, owner), gt(memoryRecords.change, after)))
    .orderBy(asc(memoryRecords.change));
  const rows = await (limit ? query.limit(limit + 1) : query);
  const more = !!limit && rows.length > limit;
  if (more) rows.pop();
  const records = rows.map(({ kind, id, revision, body, wakeAt: pending, notifiedWakeAt }) => {
    // The phone may fetch this revision for the first time after tapping the alert.
    const wakeAt = pending ?? notifiedWakeAt;
    if (body === null) return { kind, id, revision, deleted: true };
    return { kind, id, revision, ...(wakeAt ? { wakeAt } : {}), body: unseal(dataKey, [owner, key.epoch, kind, id], body) };
  });
  return { records, change: more ? rows.at(-1)!.change : key.change, more };
}

export async function readAnswers(ctx: Context) {
  const { tx, owner, key } = ctx;
  if (!key) reject(409, "off");
  const dataKey = openKey(ctx);
  const rows = await tx.select().from(memoryAnswers).where(eq(memoryAnswers.owner, owner))
    .orderBy(memoryAnswers.createdAt, memoryAnswers.id);
  return rows.map(({ id, body }) => unseal(dataKey, [owner, key.epoch, "answer", id], body));
}
