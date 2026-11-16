/** Database side of the Connect routes: the account check behind a proof
 *  (lib/connect/proof.ts) and `connect_handles` as the sync's PairingStore. */

import { asc, eq, sql } from "drizzle-orm";

import { connectHandles, users } from "@/lib/db/schema";
import type { Database } from "@/lib/people/store";

import type { AccountEmailLookup } from "./proof";
import type { PairingStore } from "./sync";

/** One read of `users` by id. Without a database it throws, so the caller
 *  answers 503 instead of guessing. */
export function accountEmail(client: Database | null): AccountEmailLookup {
  return async (userId) => {
    if (!client) throw new Error("no database");
    const [row] = await client.select({ email: users.email }).from(users).where(eq(users.id, userId)).limit(1);
    return row?.email ?? null;
  };
}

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
