// Pure helpers for the app's Scribe path (`app/api/arca/transcribe`). No `@/`
// imports so `scribe-segments.test.ts` runs under plain node.

export type ScribeWord = {
  text: string;
  start: number;
  end: number;
  type: "word" | "spacing" | "audio_event";
  speaker_id?: string;
};

export type AppSegment = { text: string; start: number; end: number; speaker?: string };

/** Scribe caps keyterms at 100 entries, each under 50 characters and at
 *  most 5 words. */
export const MAX_KEYTERMS = 100;
export const MAX_KEYTERM_LENGTH = 49;
export const MAX_KEYTERM_WORDS = 5;

/** Trimmed, de-duplicated, length-capped — the server is the trust boundary
 *  for what the app sends, and an over-limit list fails the whole request. */
export function sanitizeKeyterms(raw: unknown[]): string[] {
  const seen = new Set<string>();
  for (const value of raw) {
    if (typeof value !== "string") continue;
    const term = value.trim();
    if (term.length === 0 || term.length > MAX_KEYTERM_LENGTH) continue;
    if (term.split(/\s+/).length > MAX_KEYTERM_WORDS) continue;
    seen.add(term);
    if (seen.size === MAX_KEYTERMS) break;
  }
  return [...seen];
}

/**
 * Scribe's word list → the segment shape the app already decodes for whisper
 * (`{text, start, end}`), plus `speaker`. A segment ends at a speaker change,
 * a pause over 0.8 s, or a sentence end — the app attributes speakers line by
 * line, so one segment must never span two voices.
 */
export function scribeSegments(words: ScribeWord[], gap = 0.8): AppSegment[] {
  const segments: AppSegment[] = [];
  let current: AppSegment | null = null;
  for (const word of words) {
    if (word.type !== "word") {
      if (current && word.type === "spacing") current.text += word.text;
      continue;
    }
    const speaker = word.speaker_id ?? "speaker_0";
    const breaks =
      current === null ||
      speaker !== current.speaker ||
      word.start - current.end > gap ||
      /[.?!。？！]$/.test(current.text.trimEnd());
    if (breaks) {
      if (current) segments.push(current);
      current = { text: word.text, start: word.start, end: word.end, speaker };
    } else if (current) {
      current.text += word.text;
      current.end = word.end;
    }
  }
  if (current) segments.push(current);
  return segments
    .map((s) => ({ ...s, text: s.text.trim() }))
    .filter((s) => s.text.length > 0);
}
