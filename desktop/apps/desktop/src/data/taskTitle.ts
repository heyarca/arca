export const TASK_TITLE_MAX = 60;

// A readable title from text the task already has: the first non-blank line of
// the first candidate that has one, minus list/heading/quote markers, cut to
// TASK_TITLE_MAX characters. Returns null when nothing usable exists so the
// caller can show the generic label. No model call.
export function deriveTaskTitle(...candidates: (string | null | undefined)[]): string | null {
  for (const text of candidates) {
    for (const raw of (text ?? "").split(/\r?\n/)) {
      const line = raw.replace(/^\s*(?:[#>*+-]+|\d+[.)])\s*/u, "").replace(/\s+/g, " ").trim();
      if (!line) continue;
      const chars = Array.from(line);
      return chars.length <= TASK_TITLE_MAX ? line : `${chars.slice(0, TASK_TITLE_MAX - 1).join("").trimEnd()}…`;
    }
  }
  return null;
}
