import type { Language } from "../strings/catalog";

// What the local Brain calls things (docs/architecture/v3/MEMORY-ENGINE.md), and saving a passage of a
// chat to it: POST /v3/gestures (docs/architecture/v3/RELATIONSHIP-OS.md).

export type ClaimPredicate =
  | "role"
  | "affiliation"
  | "contact_preference"
  | "contract_term"
  | "works_at"
  | "works_on"
  | "knows"
  | "introduced_by"
  | "related_to"
  | "decision"
  | "note"
  | "preference";

export type EventChannel =
  | "recording"
  | "telegram"
  | "slack"
  | "imessage"
  | "email"
  | "browser"
  | "calendar"
  | "meeting"
  | "user"
  | "t3"
  | "legacy";

export type HighlightAction = "remember" | "taste" | "execute";

export type MessageRef = { threadId: string; messageId: string; sourceRevision: string };

export type GestureTarget = MessageRef & {
  startByte: number;
  endByte: number;
  quote: string;
  // Who wrote the message: only the user's own words become Writings.
  author?: "user" | "assistant";
};

export type GestureRequest = { kind: "highlight"; commandId: string; collectionId: string; action: HighlightAction; target: GestureTarget };

export type GestureReceipt = {
  gestureId: string;
  acceptedSeq: number;
  status: "accepted" | "deduplicated" | "rejected";
  memoryRef?: string;
  runId?: string;
};

// A selection inside one message, ready for contract conversion.
export type HighlightSelection = {
  threadId: string;
  messageId: string;
  sourceRevision: string;
  author?: "user" | "assistant";
  text: string;
  start: number;
  end: number;
  quote: string;
};

export const HIGHLIGHT_ACTIONS: readonly { action: HighlightAction; emoji: string }[] = [
  { action: "remember", emoji: "📌" },
  { action: "taste", emoji: "✨" },
  { action: "execute", emoji: "⚡" },
];

type Bilingual = { readonly ko: string; readonly en: string };

export const BRAIN_LABELS = {
  highlightBar: { ko: "선택한 문장으로 할 일", en: "Selection actions" },
  highlightRemember: { ko: "기억", en: "Remember" },
  highlightTaste: { ko: "취향", en: "Taste" },
  highlightExecute: { ko: "실행", en: "Execute" },
} as const satisfies Record<string, Bilingual>;

export type BrainLabelKey = keyof typeof BRAIN_LABELS;

export function brainLabel(key: BrainLabelKey, lang: Language): string {
  return BRAIN_LABELS[key][lang];
}

export const CHANNEL_LABELS: Record<EventChannel, Bilingual> = {
  recording: { ko: "녹음", en: "Recording" },
  telegram: { ko: "Telegram", en: "Telegram" },
  slack: { ko: "Slack", en: "Slack" },
  imessage: { ko: "iMessage", en: "iMessage" },
  email: { ko: "메일", en: "Email" },
  browser: { ko: "브라우저", en: "Browser" },
  calendar: { ko: "캘린더", en: "Calendar" },
  meeting: { ko: "회의", en: "Meeting" },
  user: { ko: "직접", en: "Direct entry" },
  t3: { ko: "채팅", en: "Chat" },
  legacy: { ko: "기존 기록", en: "Legacy" },
};

export const PREDICATE_LABELS: Record<ClaimPredicate, Bilingual> = {
  role: { ko: "역할", en: "Role" },
  affiliation: { ko: "소속", en: "Affiliation" },
  contact_preference: { ko: "연락 선호", en: "Contact preference" },
  contract_term: { ko: "계약 조건", en: "Contract term" },
  works_at: { ko: "소속", en: "Works at" },
  works_on: { ko: "함께 하는 일", en: "Works on" },
  knows: { ko: "아는 사이", en: "Knows" },
  introduced_by: { ko: "소개", en: "Introduced by" },
  related_to: { ko: "관련", en: "Related to" },
  decision: { ko: "결정", en: "Decision" },
  note: { ko: "기억", en: "Remembered" },
  preference: { ko: "취향", en: "Taste" },
};

// ---------------------------------------------------------------------------
// Gesture contract builders. UTF-16 DOM offsets become UTF-8 byte offsets
// against the canonical message text (start inclusive, end exclusive).
// ---------------------------------------------------------------------------

const textEncoder = new TextEncoder();

export function utf8ByteOffset(text: string, codeUnitIndex: number): number {
  return textEncoder.encode(text.slice(0, codeUnitIndex)).length;
}

export function highlightByteRange(text: string, start: number, end: number): { startByte: number; endByte: number } {
  return { startByte: utf8ByteOffset(text, start), endByte: utf8ByteOffset(text, end) };
}

export function buildHighlightRequest(selection: HighlightSelection, options: { collectionId: string; commandId: string }): GestureRequest {
  const { startByte, endByte } = highlightByteRange(selection.text, selection.start, selection.end);
  return {
    kind: "highlight",
    commandId: options.commandId,
    collectionId: options.collectionId,
    action: "remember",
    target: {
      threadId: selection.threadId,
      messageId: selection.messageId,
      sourceRevision: selection.sourceRevision,
      startByte,
      endByte,
      quote: selection.quote,
      ...(selection.author ? { author: selection.author } : {}),
    },
  };
}

export function buildHighlightRequestFor(action: HighlightAction, selection: HighlightSelection, options: { collectionId: string; commandId: string }): GestureRequest {
  const request = buildHighlightRequest(selection, options);
  return request.action === action ? request : { ...request, action };
}
