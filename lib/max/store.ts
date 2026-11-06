import { and, asc, eq, gt } from "drizzle-orm";
import { db } from "../db/client.ts";
import { maxEvents, maxRunners } from "../db/schema.ts";
import type { MaxEventInput, MaxKind } from "./events.ts";

export type MaxEventRow = { id: number; kind: MaxKind; actor: string; projectId: string | null; payload: Record<string, unknown>; refs: string[]; clientId: string | null; createdAt: string };

function d() { const x = db(); if (!x) throw new Error("DATABASE_URL not set"); return x; }
const toRow = (r: typeof maxEvents.$inferSelect): MaxEventRow => ({
  id: r.id, kind: r.kind as MaxKind, actor: r.actor, projectId: r.projectId, payload: r.payload,
  refs: r.refs, clientId: r.clientId, createdAt: r.createdAt.toISOString(),
});

export async function appendEvent(userId: string, e: MaxEventInput): Promise<MaxEventRow> {
  const values = { userId, kind: e.kind, actor: e.actor, projectId: e.projectId ?? null, payload: e.payload, refs: e.refs ?? [], clientId: e.clientId ?? null };
  const [row] = await d().insert(maxEvents).values(values).onConflictDoNothing().returning();
  if (row) return toRow(row);
  // Conflict on (user_id, client_id): return the original, so client retries are safe.
  const [existing] = await d().select().from(maxEvents)
    .where(and(eq(maxEvents.userId, userId), eq(maxEvents.clientId, e.clientId!))).limit(1);
  return toRow(existing);
}

export async function eventsAfter(userId: string, afterId: number, limit = 200): Promise<MaxEventRow[]> {
  const rows = await d().select().from(maxEvents)
    .where(and(eq(maxEvents.userId, userId), gt(maxEvents.id, afterId))).orderBy(asc(maxEvents.id)).limit(limit);
  return rows.map(toRow);
}

export async function heartbeat(userId: string, runnerId: string, caps: string[]): Promise<void> {
  await d().insert(maxRunners).values({ id: runnerId, userId, caps, lastSeen: new Date() })
    .onConflictDoUpdate({ target: maxRunners.id, set: { caps, lastSeen: new Date() } });
}

export async function runnersFor(userId: string) {
  const rows = await d().select().from(maxRunners).where(eq(maxRunners.userId, userId));
  return rows.map((r) => ({ id: r.id, lastSeen: r.lastSeen, caps: r.caps }));
}
