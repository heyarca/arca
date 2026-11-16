/**
 * Verified pairing sync (docs/ARCA-PEOPLE.md §3): the relay's list of cards
 * bound to the account becomes `connect_handles` rows under the caller.
 * I/O is injected so the decision is testable without a relay or database.
 */

import type { RelayOwner } from "./relay";

export interface ConnectHandleView {
  handle: string;
  relayOwnerId: string;
  linkedAt: string;
}

export interface PairingStore {
  /** Insert each pairing, or refresh its handle when it already exists. */
  upsert(owner: string, owners: readonly RelayOwner[]): Promise<void>;
  list(owner: string): Promise<ConnectHandleView[]>;
}

/** All of the caller's pairings after the sync, or null when the relay did
 *  not answer. Never deletes: pairings recorded by older Connect builds stay
 *  until that card is claimed. */
export async function syncPairings(
  owner: string,
  fetchOwners: () => Promise<RelayOwner[] | null>,
  store: PairingStore,
): Promise<ConnectHandleView[] | null> {
  const owners = await fetchOwners();
  if (!owners) return null;
  if (owners.length) await store.upsert(owner, owners);
  return store.list(owner);
}
