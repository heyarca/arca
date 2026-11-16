/** `connect_handles` as the sync's PairingStore (lib/connect/sync.ts). */

import { asc, eq, sql } from "drizzle-orm";

import { connectHandles } from "@/lib/db/schema";
import type { Database } from "@/lib/people/store";

import type { PairingStore } from "./sync";

export function connectHandleStore(client: Database): PairingStore {
  return {
    async upsert(owner, owners) {
      await client
        .insert(connectHandles)
        .values(owners.map((o) => ({ owner, handle: o.handle, relayOwnerId: o.ownerId })))
        .onConflictDoUpdate({
          target: [connectHandles.owner, connectHandles.relayOwnerId],
          set: { handle: sql`excluded.handle` },
        });
    },
    async list(owner) {
      const rows = await client
        .select()
        .from(connectHandles)
        .where(eq(connectHandles.owner, owner))
        .orderBy(asc(connectHandles.linkedAt));
      return rows.map((r) => ({ handle: r.handle, relayOwnerId: r.relayOwnerId, linkedAt: r.linkedAt.toISOString() }));
    },
  };
}
