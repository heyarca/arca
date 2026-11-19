import { and, asc, eq, exists, gt, sql } from "drizzle-orm";
import { db } from "../db/client.ts";
import { devices, maxEvents, maxRunners } from "../db/schema.ts";
import type { MaxEventInput, MaxKind } from "./events.ts";

export type MaxOwner = { userId: string; deviceId: string };
export type MaxEventRow = { id: number; kind: MaxKind; actor: string; projectId: string | null; payload: Record<string, unknown>; refs: string[]; clientId: string | null; createdAt: string };

const toRow = (r: typeof maxEvents.$inferSelect): MaxEventRow => ({
  id: r.id, kind: r.kind as MaxKind, actor: r.actor, projectId: r.projectId, payload: r.payload,
  refs: r.refs, clientId: r.clientId, createdAt: r.createdAt.toISOString(),
});

const deviceOwnedBy = ({ userId, deviceId }: MaxOwner) => and(eq(devices.id, deviceId), eq(devices.userId, userId));

export function createMaxStore(database: NonNullable<ReturnType<typeof db>>) {
  const ownsDevice = (owner: MaxOwner) => exists(database.select({ id: devices.id }).from(devices).where(deviceOwnedBy(owner)));

  return {
    async appendEvent(owner: MaxOwner, e: MaxEventInput): Promise<MaxEventRow | null> {
      return database.transaction(async (tx) => {
        // Hold the current claim until the write completes; a relink cannot race it.
        const [claim] = await tx.select({ id: devices.id }).from(devices).where(deviceOwnedBy(owner)).for("share");
        if (!claim) return null;
        const values = { userId: owner.userId, kind: e.kind, actor: e.actor, projectId: e.projectId ?? null, payload: e.payload, refs: e.refs ?? [], clientId: e.clientId ?? null };
        const [row] = await tx.insert(maxEvents).values(values).onConflictDoNothing({
          target: [maxEvents.userId, maxEvents.clientId], where: sql`client_id IS NOT NULL`,
        }).returning();
        if (row) return toRow(row);
        // The partial unique index makes a retry idempotent within its current account.
        const [existing] = await tx.select().from(maxEvents)
          .where(and(eq(maxEvents.userId, owner.userId), eq(maxEvents.clientId, e.clientId!))).limit(1);
        return toRow(existing);
      });
    },

    async eventsAfter(owner: MaxOwner, afterId: number, limit = 200): Promise<MaxEventRow[]> {
      // The long-poll keeps the account captured at entry, but rechecks the claim on every read.
      const rows = await database.select().from(maxEvents)
        .where(and(eq(maxEvents.userId, owner.userId), gt(maxEvents.id, afterId), ownsDevice(owner)))
        .orderBy(asc(maxEvents.id)).limit(limit);
      return rows.map(toRow);
    },

    async heartbeat(owner: MaxOwner, caps: string[]): Promise<boolean> {
      return database.transaction(async (tx) => {
        const [claim] = await tx.select({ id: devices.id }).from(devices).where(deviceOwnedBy(owner)).for("share");
        if (!claim) return false;
        const lastSeen = new Date();
        await tx.insert(maxRunners).values({ id: owner.deviceId, userId: owner.userId, caps, lastSeen })
          .onConflictDoUpdate({ target: maxRunners.id, set: { userId: owner.userId, caps, lastSeen } });
        return true;
      });
    },

    async runnersFor(owner: MaxOwner) {
      // A relink hides the old row immediately. The new account sees it only after a new heartbeat.
      return database.select({ id: maxRunners.id, lastSeen: maxRunners.lastSeen, caps: maxRunners.caps })
        .from(maxRunners)
        .innerJoin(devices, and(eq(devices.id, maxRunners.id), eq(devices.userId, maxRunners.userId)))
        .where(and(eq(maxRunners.userId, owner.userId), ownsDevice(owner)));
    },
  };
}

export function maxStore() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL not set");
  return createMaxStore(database);
}
