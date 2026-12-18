import type { MemoryPromise } from "./memory";

// The daemon routes behind the Actions place. Asks are Arca's own tracked promises from chats
// (`GET /v3/chat/asks`); to-dos are promises on the Brain ledger; recaps are small JSON documents
// the app writes once per finished day, week and month.

export type AskRow = {
  id: string; threadId: string; messageId: string; action: string; doneWhen: string; quote: string;
  state: "open" | "deferred"; evidence: string | null; reason: string | null;
  dueLocalDate: string | null; createdAt: number; overdue: boolean;
};

/** A promise that ended as done inside a time window (`GET /v3/recaps/kept`). */
export type KeptPromise = {
  id: string; action: string; closedAt: number; byUser: boolean;
  withId: string | null; withName: string | null; arca: boolean;
  /** A to-do typed in Actions, so Actions offers to reopen it. */
  todo?: boolean;
  source: MemoryPromise["source"];
};

export type PromiseChange =
  | { action: "done" }
  | { action: "snooze"; until: number }
  | { action: "wake" }
  | { action: "discard" }
  | { action: "reopen" };

export type RecapKind = "day" | "week" | "month";
export type RecapDoc = {
  v: 1; id: string; kind: RecapKind;
  /** First and last local day covered, YYYY-MM-DD. */
  start: string; end: string; createdAt: number; lang: "ko" | "en";
  stats: { meetings: number; meetingMinutes: number; chats: number; people: number; kept: number; made: number; open: number; activeDays: number };
  people: { name: string; count: number }[];
  project: { name: string; count: number } | null;
  quote: { text: string; from: string | null } | null;
  /** The engine's one-line summary; null until written (a plain template stands in). */
  line: string | null;
};

export interface ActionsApi {
  asks(): Promise<AskRow[]>;
  actOnAsk(threadId: string, askId: string, action: "done" | "drop"): Promise<void>;
  addTodo(input: { commandId: string; action: string; dueLocalDate: string | null }): Promise<MemoryPromise>;
  changePromise(id: string, change: PromiseChange): Promise<MemoryPromise>;
  kept(from: number, to: number): Promise<KeptPromise[]>;
  recaps(): Promise<{ id: string; doc: RecapDoc }[]>;
  saveRecap(doc: RecapDoc): Promise<void>;
  /** One short sentence for a recap's facts; `line: null` when the engine is busy or unavailable. */
  recapLine(input: { lang: "ko" | "en"; period: RecapKind; facts: string }): Promise<{ line: string | null; deferred: boolean }>;
}
