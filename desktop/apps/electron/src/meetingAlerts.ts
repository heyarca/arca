// Pure checks behind the meeting notification click: the alert may only open
// the Library when the sign-in owner is still the one the recording belongs to,
// and the recording itself must still exist.

import { chatOwner } from "./bundledChat";

export type Owner = { userId: string; organizationId: string } | null;

/** True when the saved sign-in record still names exactly the alert's owner.
 * Null on both sides is the same signed-out local profile; a record that no
 * longer parses counts as changed. */
export function ownerMatches(record: string | null | undefined, owner: Owner): boolean {
  try {
    return JSON.stringify(chatOwner(record ?? null)) === JSON.stringify(owner);
  } catch {
    return false;
  }
}

/** The daemon's meeting detail is the recording the alert points at. */
export function meetingReady(id: string, detail: unknown): boolean {
  const meeting = (detail as { meeting?: { id?: unknown } } | null)?.meeting;
  return meeting?.id === id;
}
