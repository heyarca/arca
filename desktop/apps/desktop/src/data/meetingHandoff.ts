import { createContext } from "react";
import type { Commitment } from "./localMeetings";
import type { HarnessData } from "./harness";
import type { CalendarDraftRequest } from "./calendarEvents";
import { isMeetingOwner } from "./meetingOwner";

export type MeetingRunTarget =
  | { kind: "draft"; text: string; promiseKey: string }
  | { kind: "run"; runId: string };

export const MeetingHandoffContext = createContext<{
  owner: string;
  ownerName: string | null;
  harness: HarnessData;
  open: (target: MeetingRunTarget) => void;
  /** Opens the reviewed calendar draft for a promise; present where the daemon serves calendar writes. */
  openCalendar?: (request: CalendarDraftRequest) => void;
} | null>(null);

const ownerAliases = new Set(["", "me", "i", "myself", "owner", "unassigned", "나", "저", "본인", "미정", "미배정", "담당자 미정"]);
const inPerson = /\b(in[- ]person|on[- ]site|attend|visit|pick up|drive to|deliver by hand)\b|대면|현장|방문|참석|수령|픽업|직접\s*(전달|서명)/i;
const digital = /\b(draft|write|prepare|summari[sz]e|research|review|compare|analy[sz]e|compile|find|send|email|schedule|update|translate|document|organize|create|investigate)\b|초안|작성|정리|요약|조사|검토|비교|분석|검색|발송|번역|문서화|업데이트|메일|예약/i;

// The iOS owner rule, plus the unassigned words: these actions are explicit and user-initiated.
function isOwners(promise: Commitment, ownerName: string | null) {
  return ownerAliases.has(promise.who.trim().toLowerCase()) || isMeetingOwner(promise.who, ownerName ?? "");
}

export function canHandOff(promise: Commitment, ownerName: string | null) {
  // ponytail: the owner's names and common English/Korean task words; ambiguous speakers and unfamiliar tasks need human judgment.
  return isOwners(promise, ownerName) && digital.test(promise.what) && !inPerson.test(promise.what);
}

// A calendar follow-up is personal: the owner's own promises, whatever the work is.
export function canCalendar(promise: Commitment, ownerName: string | null) {
  return isOwners(promise, ownerName);
}

// The daemon keys older, unreceipted commitments by meeting ID and ordinal.
export function meetingPromiseKey(owner: string, id: string, index: number, receipt?: string | null) {
  return "arca:meeting-run:" + JSON.stringify([owner, id, receipt || index]);
}
