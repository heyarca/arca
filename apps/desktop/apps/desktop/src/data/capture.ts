// Quick capture: one line in, filed into the right note at once, on this Mac, with plain rules.
// Arca's background sorter (desktop_chat/notes.rs) then reads the note it landed in, as it does
// every note. The rules only choose where the line goes; the line itself is kept as typed.
import type { MyNoteRow } from "./myNotes";

export type Filing = {
  /** The note it goes into; null makes a new note. */
  targetId: string | null;
  /** The title the list shows for that note. */
  title: string;
  todo: boolean;
};

const TODO_TITLES = ["to do", "to-do", "todo", "할 일", "할일"];
const TODO_START = /^(?:todo:?|to-?do:?|할 ?일:?|\[ \]|-\s*\[ \]|(?:call|email|text|buy|pick up|send|book|pay|fix|reply|schedule|reschedule|renew|cancel|order|return|finish|submit|remind|check)\b)/i;
const TODO_ANYWHERE = /\b(?:by (?:today|tonight|tomorrow|monday|tuesday|wednesday|thursday|friday|saturday|sunday|next week|eod)|tomorrow|tonight|asap|due)\b|까지|해야|하기$|챙기기|사기$|보내기|전화하기|예약하기|내일|오늘 ?밤/i;
const STOP = new Set(["the", "and", "for", "with", "from", "this", "that", "are", "was", "have", "about", "into", "note", "notes", "그리고", "그냥", "이거", "메모"]);

export function isTodoLine(line: string): boolean {
  return TODO_START.test(line.trim()) || TODO_ANYWHERE.test(line);
}

function words(text: string): Set<string> {
  const out = new Set<string>();
  for (const raw of text.toLowerCase().split(/[^\p{L}\p{N}]+/u)) {
    const hangul = /\p{Script=Hangul}/u.test(raw);
    // Korean particles ride on the noun ("온실은", "온실을"): compare the first two syllables.
    const word = hangul && raw.length > 2 ? raw.slice(0, 2) : raw;
    if (word.length >= (hangul ? 2 : 3) && !STOP.has(word)) out.add(word);
  }
  return out;
}

/** Where a captured line goes: the to-do note, a note whose title it shares words with, or a new note. */
export function fileLine(line: string, notes: MyNoteRow[], lang: "ko" | "en"): Filing {
  const text = line.trim();
  if (isTodoLine(text)) {
    const list = notes.find((n) => TODO_TITLES.includes(n.title.trim().toLowerCase()));
    return { targetId: list?.id ?? null, title: list?.title ?? (lang === "ko" ? "할 일" : "To do"), todo: true };
  }
  const mine = words(text);
  let best: { row: MyNoteRow; score: number } | null = null;
  for (const row of notes) {
    if (TODO_TITLES.includes(row.title.trim().toLowerCase())) continue;
    let score = 0;
    for (const w of words(row.title)) if (mine.has(w)) score += 1;
    if (score > 0 && (!best || score > best.score)) best = { row, score };
  }
  if (best) return { targetId: best.row.id, title: best.row.title, todo: false };
  return { targetId: null, title: text.slice(0, 80), todo: false };
}

/** The item as markdown: a to-do or a bullet, without markdown markers the person already typed. */
export function itemOf(line: string, todo: boolean): string {
  const text = line.trim().replace(/^(?:-\s*)?\[ \]\s*/, "").replace(/^(?:todo|to-?do|할 ?일):?\s*/i, "").replace(/^[-*+]\s+/, "");
  return todo ? `- [ ] ${text}` : `- ${text}`;
}

/** The note's text with the item at its end; a list continues, anything else gets a blank line. */
export function appendItem(markdown: string, item: string): string {
  const body = markdown.replace(/\s+$/, "");
  if (!body) return item;
  const last = body.slice(body.lastIndexOf("\n") + 1);
  const sameList = /^\s*- \[[ x]\] /.test(last) === item.startsWith("- [ ] ") && /^\s*[-*+] /.test(last);
  return `${body}${sameList ? "\n" : "\n\n"}${item}`;
}

/** A new note for a line that fits nowhere: the line is its title; a to-do note gets its heading. */
export function newNoteFor(line: string, filing: Filing): string {
  return filing.todo ? `# ${filing.title}\n\n${itemOf(line, true)}` : line.trim();
}
