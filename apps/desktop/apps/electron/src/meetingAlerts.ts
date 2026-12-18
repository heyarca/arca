// Pure checks behind the meeting notification click: the alert may only open
// the Library when the sign-in owner is still the one the recording belongs to,
// and the recording itself must still exist.

import { chatOwner } from "./bundledChat";
import type { MeetingOutcome } from "./chatAlerts";

export type MeetingAlertTarget = { kind: "recording"; id: string } | { kind: "recovery" };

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

export async function meetingAlertTarget(id: string, outcome: MeetingOutcome | undefined, base: string, owner: Owner,
  loadOwner: () => Promise<string | null>, request: typeof fetch = fetch): Promise<MeetingAlertTarget | null> {
  try {
    if (!ownerMatches(await loadOwner(), owner)) return null;
    const recovery = outcome === "interrupted";
    const path = recovery ? "capture/status" : encodeURIComponent(id);
    const response = await request(`${base}/v3/meetings/${path}`, {
      signal: AbortSignal.timeout(3000), redirect: "error",
      ...(recovery ? { method: "POST", headers: { "content-type": "application/json" }, body: "{}" } : {}),
    });
    if (!response.ok) return null;
    const data = await response.json();
    const valid = recovery ? data?.recoverable === true && data?.recoverableSessionId === id : meetingReady(id, data);
    if (!valid || !ownerMatches(await loadOwner(), owner)) return null;
    return recovery ? { kind: "recovery" } : { kind: "recording", id };
  } catch {
    return null;
  }
}

/** Keep recording and meeting names off the lock screen. */
export function meetingAlertCopy(outcome: MeetingOutcome | undefined, ko: boolean): string {
  switch (outcome) {
    case "interrupted": return ko ? "녹음이 중단됐어요. 녹음 보관함에서 복구할 수 있는지 확인하세요." : "Recording stopped unexpectedly. Check Recordings for recoverable audio.";
    case "transcript": return ko ? "회의 전사가 끝났어요." : "The meeting transcript is ready.";
    case "failed": return ko ? "회의 처리에 실패했어요." : "A meeting could not be processed.";
    default: return ko ? "회의 정리가 끝났어요." : "Your meeting notes are ready.";
  }
}
