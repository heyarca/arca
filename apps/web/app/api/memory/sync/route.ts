import { and, count, eq, inArray, sql } from "drizzle-orm";
import { memoryAnswers, memoryKeys, memoryRecords } from "@/lib/db/schema";
import { audit, openKey, reject, route } from "@/lib/memory/http";
import { readAnswers } from "@/lib/memory/records";
import { syncSchema } from "@/lib/memory/schemas";
import { seal } from "@/lib/memory/seal";

// The heaviest account we know holds under a thousand.
const MAX_RECORDS = 50_000;

export const POST = route(syncSchema, async (ctx, { epoch, records, acked }) => {
  const { tx, owner, key, device } = ctx;
  if (!key) reject(409, "off");
  if (key.writer !== device) reject(409, "otherMac");
  if (key.epoch !== epoch) reject(409, "epoch");
  const dataKey = openKey(ctx);
  let change = key.change;
  if (records.length) {
    const { kind, id, revision } = memoryRecords;
    const previous = await tx.select({ kind, id, revision }).from(memoryRecords)
      .where(and(eq(memoryRecords.owner, owner), inArray(id, records.map((r) => r.id))));
    const revisions = new Map(previous.map((r) => [r.kind + ":" + r.id, r.revision]));
    const writes = new Map<string, typeof memoryRecords.$inferInsert>();
    const now = new Date();
    let added = 0;
    for (const record of records) {
      const { kind, id, revision } = record;
      const slot = kind + ":" + id;
      if (revision <= (revisions.get(slot) ?? -1)) continue;
      if (!revisions.has(slot)) added++;
      revisions.set(slot, revision);
      writes.set(slot, {
        owner, kind, id, revision, change: ++change, updatedAt: now,
        deletedAt: "deleted" in record ? now : null,
        wakeAt: "wakeAt" in record && record.wakeAt !== undefined ? new Date(record.wakeAt) : null,
        body: "body" in record ? seal(dataKey, [owner, epoch, kind, id], record.body) : null,
      });
    }
    if (added) {
      const [{ held }] = await tx.select({ held: count() }).from(memoryRecords).where(eq(memoryRecords.owner, owner));
      if (held + added > MAX_RECORDS) reject(413, "full");
    }
    if (writes.size) {
      await tx.insert(memoryRecords).values([...writes.values()]).onConflictDoUpdate({
        target: [memoryRecords.owner, kind, id],
        set: {
          revision: sql`excluded.revision`, change: sql`excluded.change`, updatedAt: now,
          body: sql`excluded.body`, wakeAt: sql`excluded.wake_at`, notifiedWakeAt: null, deletedAt: sql`excluded.deleted_at`,
        },
      });
      await tx.update(memoryKeys).set({ change, updatedAt: now }).where(eq(memoryKeys.owner, owner));
    }
  }
  if (acked.length) {
    await tx.delete(memoryAnswers).where(and(eq(memoryAnswers.owner, owner), inArray(memoryAnswers.id, acked)));
  }
  const answers = await readAnswers(ctx);
  await audit(ctx, "sync", answers.length);
  const stored = change - key.change;
  return Response.json({ change, stored, stale: records.length - stored, answers });
});
