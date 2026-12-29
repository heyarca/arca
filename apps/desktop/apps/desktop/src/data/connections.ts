// Connecting Gmail, Google Calendar and Slack: one state machine for every place that offers it
// (the chat, Settings → Connections, the sharing card, Memory). The daemon does the work
// (`/v3/connections/*`): it opens the sign-in through Arca's server, and says "connected" only
// after one real read through the link worked. This file only decides what the person sees.
import { parse } from "@arca/markdown/core";

export type AppId = "GMAIL" | "GOOGLECALENDAR" | "MACCALENDAR" | "SLACK";
export const APPS: readonly AppId[] = ["GMAIL", "GOOGLECALENDAR", "MACCALENDAR", "SLACK"];

/** Why a card is not simply connected or not connected. Each has its own next step. */
export type Reason =
  | "storage"
  | "offline"      // the server could not be asked
  | "signedOut"    // no Arca sign-in on this Mac
  | "declined"     // the permission page ended without access
  | "refused"      // the app rejected a read through the link
  | "expired"      // the link stopped working
  | "pending"      // the sign-in page was started and not finished
  | "closed"       // nothing came back from the sign-in page in time
  | "unavailable"; // the server answered with something else

export type Verdict = {
  toolkit: AppId;
  state: "notConnected" | "connected" | "attention" | "failed";
  reason?: Exclude<Reason, "closed">;
  /** Set only after a read worked: the address or workspace the app reports. */
  account?: string;
  /** `mac` when the calendar is read through this Mac's own Calendar. */
  via?: "mac" | "google";
  /** This Mac's Calendar access, for the calendar card. */
  mac?: "fullAccess" | "writeOnly" | "denied" | "restricted" | "notDetermined";
  /** Other linked accounts of the same app that Arca does not read. */
  otherAccounts: number;
  canConnect: boolean;
};

export interface ConnectionsData {
  cancel?(app: AppId, attempt: string): Promise<void>;
  check(app: AppId, attempt?: string): Promise<Verdict>;
  /** The page to open, or why there is none. */
  connect(app: AppId, attempt?: string): Promise<{ url?: string; reason?: Reason }>;
  /** This Mac stops using the account at once. `atProvider` is false when the link itself still stands at the provider. */
  disconnect(app: AppId): Promise<{ disconnected: boolean; atProvider?: boolean; reason?: Reason }>;
  /** Asks macOS for this Mac's Calendar, the way for a signed-out Mac to read its calendar. */
  allowMacCalendar?(): Promise<void>;
}

export type Phase = "checking" | "notConnected" | "waiting" | "connected" | "attention" | "failed";

export type Card = {
  phase: Phase;
  reason?: Reason;
  account?: string;
  via?: Verdict["via"];
  mac?: Verdict["mac"];
  otherAccounts: number;
  canConnect: boolean;
  /** The card moved from `waiting` to `connected` since it was drawn: the one moment a chat request resumes. */
  justConnected: boolean;
};

export const first: Card = { phase: "checking", otherAccounts: 0, canConnect: false, justConnected: false };

export type Event =
  | { type: "checking" }
  | { type: "verdict"; verdict: Verdict }
  | { type: "opened" }
  | { type: "openFailed"; reason: Reason }
  | { type: "timeout" }
  | { type: "cancel" }
  | { type: "removed" };

const shown = (card: Card, verdict: Verdict): Pick<Card, "account" | "via" | "mac" | "otherAccounts" | "canConnect"> => ({
  account: verdict.account, via: verdict.via, mac: verdict.mac ?? card.mac, otherAccounts: verdict.otherAccounts, canConnect: verdict.canConnect,
});

/**
 * `waiting` is the only phase that outlives a check: the person is in the browser, so "not
 * connected yet", "pending" and a network blip are not an answer. A declined page, a link that
 * stopped working, or a connected read are.
 */
export function step(card: Card, event: Event): Card {
  switch (event.type) {
    case "checking":
      // A card that already shows an answer keeps it while the next read runs.
      return card.phase === "waiting" || card.phase === "connected" ? card : { ...card, phase: "checking", justConnected: false };
    case "opened":
      return { ...card, phase: "waiting", reason: undefined, justConnected: false };
    case "openFailed":
      return { ...card, phase: "failed", reason: event.reason, justConnected: false };
    case "timeout":
      return card.phase === "waiting" ? { ...card, phase: "failed", reason: card.reason ?? "closed", justConnected: false } : card;
    case "cancel":
    case "removed":
      return { ...card, phase: "notConnected", reason: undefined, account: undefined, via: undefined, justConnected: false };
    case "verdict": {
      const { verdict } = event;
      const base = shown(card, verdict);
      const waiting = card.phase === "waiting";
      switch (verdict.state) {
        case "connected":
          return { ...card, ...base, phase: "connected", reason: undefined, justConnected: waiting };
        case "attention":
          return { ...card, ...base, phase: "attention", reason: verdict.reason, justConnected: false };
        case "failed":
          // A network blip while the browser is open is not the end of the wait.
          if (waiting && (verdict.reason === "offline" || verdict.reason === "unavailable")) return { ...card, reason: verdict.reason };
          return { ...card, ...base, phase: "failed", reason: verdict.reason, justConnected: false };
        case "notConnected":
          if (waiting && verdict.reason !== "signedOut") return card;
          return { ...card, ...base, phase: "notConnected", reason: verdict.reason, account: undefined, justConnected: false };
      }
    }
  }
}

/** How long the card waits for the browser, and how often it looks meanwhile. */
export const WAIT_MS = 2 * 60_000;
export const LOOK_MS = 3_000;

// ---- The chat card: an `arca-connect` block at the end of a reply ----

/** A finished reply's trailing `arca-connect` block: the markdown before it and the app it names. */
export function readConnect(source: string, settled = true): { markdown: string; app?: AppId } | null {
  if (!source.includes("arca-connect")) return null;
  const doc = parse(source, { profile: "arca" });
  const tail = doc.blocks.at(-1);
  if (tail?.kind !== "code" || tail.info !== "arca-connect") return null;
  const markdown = source.slice(0, tail.sourceUtf16.start).trimEnd();
  // Still arriving: the sentence shows, the card waits for the whole block.
  if (!settled || !source.trimEnd().endsWith("\n" + "```")) return { markdown };
  try {
    const body: unknown = JSON.parse(tail.copyText);
    const app = typeof body === "object" && body !== null && "app" in body ? body.app : undefined;
    return { markdown, app: APPS.find(known => known === app) };
  } catch { return { markdown }; }
}
