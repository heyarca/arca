import { createHash } from "node:crypto";
import { and, asc, eq, exists, gt, isNotNull, max, sql } from "drizzle-orm";
import { db } from "../db/client.ts";
import { devices, maxEvents, maxRunners } from "../db/schema.ts";
import type { MaxEventInput, MaxKind } from "./events.ts";
import { boundRunnerScope, MaxRelayError, requireRunnerScope, type RunnerRequest } from "./runner-scope.ts";

export type MaxOwner = { userId: string; deviceId: string };
export type MaxEventRow = { id: number; kind: MaxKind; actor: string; projectId: string | null; payload: Record<string, unknown>; refs: string[]; clientId: string | null; createdAt: string };

type Database = NonNullable<ReturnType<typeof db>>;
type Transaction = Parameters<Parameters<Database["transaction"]>[0]>[0];

const toRow = (r: typeof maxEvents.$inferSelect): MaxEventRow => ({
  id: r.id, kind: r.kind as MaxKind, actor: r.actor, projectId: r.projectId, payload: r.payload,
  refs: r.refs, clientId: r.clientId, createdAt: r.createdAt.toISOString(),
});

const deviceOwnedBy = ({ userId, deviceId }: MaxOwner) => and(eq(devices.id, deviceId), eq(devices.userId, userId));

async function lockedRunnerScope(tx: Transaction, owner: MaxOwner, auth: RunnerRequest, mode: "discover" | "read" | "heartbeat") {
  // Lock both authorities in a fixed order for the entire operation. Device claims
  // and credential revocations/rotations cannot race a successful runner operation.
  const [claim] = await tx.select({ organizationId: devices.organizationId, revision: devices.maxClaimEpoch })
    .from(devices).where(deviceOwnedBy(owner)).for("share");
  if (!claim) throw new MaxRelayError(412, "runner_scope_changed");
  if (!claim.organizationId) throw new MaxRelayError(403, "runner_proof_invalid");
  const [runner] = await tx.select({ hash: maxRunners.credentialHash, generation: maxRunners.credentialGeneration })
    .from(maxRunners).where(eq(maxRunners.id, owner.deviceId)).for(mode === "heartbeat" ? "update" : "share");
  if (!runner) throw new MaxRelayError(403, "runner_proof_invalid");
  const scope = boundRunnerScope(auth.proof, runner.hash, { ...owner, ...claim, organizationId: claim.organizationId, generation: runner.generation });
  if (mode !== "discover") requireRunnerScope(scope, auth.scope);
  return scope;
}

async function writeEvent(tx: Transaction, owner: MaxOwner, e: MaxEventInput): Promise<MaxEventRow> {
  const values = { userId: owner.userId, kind: e.kind, actor: e.actor, projectId: e.projectId ?? null, payload: e.payload, refs: e.refs ?? [], clientId: e.clientId ?? null };
  const [row] = await tx.insert(maxEvents).values(values).onConflictDoNothing({
    target: [maxEvents.userId, maxEvents.clientId], where: sql`client_id IS NOT NULL`,
  }).returning();
  if (row) return toRow(row);
  const [existing] = await tx.select().from(maxEvents)
    .where(and(eq(maxEvents.userId, owner.userId), eq(maxEvents.clientId, e.clientId!))).limit(1);
  return toRow(existing);
}

export function createMaxStore(database: Database) {
  const ownsDevice = (owner: MaxOwner) => exists(database.select({ id: devices.id }).from(devices).where(deviceOwnedBy(owner)));
  const page = (client: Database | Transaction, owner: MaxOwner, afterId: number, limit: number, checkClaim?: ReturnType<typeof ownsDevice>) =>
    client.select().from(maxEvents).where(and(eq(maxEvents.userId, owner.userId), gt(maxEvents.id, afterId), checkClaim))
      .orderBy(asc(maxEvents.id)).limit(limit);

  return {
    async appendEvent(owner: MaxOwner, e: MaxEventInput): Promise<MaxEventRow | null> {
      if (e.kind !== "user_msg" || e.actor !== "user" || e.clientId?.startsWith("runner:")) {
        throw new MaxRelayError(403, "native_event_forbidden");
      }
      return database.transaction(async (tx) => {
        const [claim] = await tx.select({ id: devices.id }).from(devices).where(deviceOwnedBy(owner)).for("share");
        if (!claim) return null;
        return writeEvent(tx, owner, e);
      });
    },

    async eventsAfter(owner: MaxOwner, afterId: number, limit = 200): Promise<MaxEventRow[]> {
      return (await page(database, owner, afterId, limit, ownsDevice(owner))).map(toRow);
    },

    async discoverRunner(owner: MaxOwner, auth: RunnerRequest) {
      return database.transaction(async (tx) => {
        const scope = await lockedRunnerScope(tx, owner, auth, "discover");
        const [watermark] = await tx.select({ id: max(maxEvents.id) }).from(maxEvents).where(eq(maxEvents.userId, owner.userId));
        return { scope, after: watermark.id ?? 0 };
      });
    },

    async runnerEventsAfter(owner: MaxOwner, auth: RunnerRequest, afterId: number, limit = 200) {
      return database.transaction(async (tx) => {
        const scope = await lockedRunnerScope(tx, owner, auth, "read");
        const events = (await page(tx, owner, afterId, limit)).map(toRow);
        return { scope, events };
      });
    },

    async appendRunnerEvent(owner: MaxOwner, auth: RunnerRequest, e: MaxEventInput) {
      return database.transaction(async (tx) => {
        const scope = await lockedRunnerScope(tx, owner, auth, "read");
        if (e.actor !== "coordinator" || (e.kind !== "ack" && e.kind !== "agent_msg")) {
          throw new MaxRelayError(403, "runner_event_forbidden");
        }
        const forId = e.payload.forId;
        if (typeof forId !== "number" || !Number.isSafeInteger(forId) || forId <= 0) {
          throw new MaxRelayError(400, "runner_event_target");
        }
        const idMaterial = JSON.stringify([scope, forId, e.kind]);
        const clientId = `runner:${createHash("sha256").update(idMaterial).digest("hex").slice(0, 57)}`;
        if (e.clientId !== clientId) throw new MaxRelayError(400, "runner_event_id");
        const [recipient] = await tx.select({ id: maxEvents.id }).from(maxEvents)
          .where(and(eq(maxEvents.userId, owner.userId), eq(maxEvents.id, forId), eq(maxEvents.kind, "user_msg"))).limit(1);
        if (!recipient) throw new MaxRelayError(400, "runner_event_target");
        return { scope, event: await writeEvent(tx, owner, e) };
      });
    },

    async heartbeat(owner: MaxOwner, auth: RunnerRequest, caps: string[]): Promise<string> {
      return database.transaction(async (tx) => {
        const scope = await lockedRunnerScope(tx, owner, auth, "heartbeat");
        await tx.update(maxRunners).set({ userId: owner.userId, caps, lastSeen: new Date() }).where(eq(maxRunners.id, owner.deviceId));
        return scope;
      });
    },

    async runnersFor(owner: MaxOwner) {
      return database.select({ id: maxRunners.id, lastSeen: maxRunners.lastSeen, caps: maxRunners.caps })
        .from(maxRunners)
        .innerJoin(devices, and(eq(devices.id, maxRunners.id), eq(devices.userId, maxRunners.userId)))
        .where(and(eq(maxRunners.userId, owner.userId), isNotNull(maxRunners.credentialHash), ownsDevice(owner)));
    },
  };
}

export function maxStore() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL not set");
  return createMaxStore(database);
}
