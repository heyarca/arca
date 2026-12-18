// The composer's `@` and `/` menus (T3 composerTrigger.ts, path and slash-command kinds).

export type ComposerTrigger = { kind: "path" | "slash" | "skill"; query: string; start: number; end: number };
/** Arca's own `/` commands. A command shows only where the chat gives it a handler. */
export type BuiltinCommand = "new" | "clear" | "model" | "usage-limits" | "clear-queue" | "terminal" | "diff" | "commit" | "agent-skills" | "agent-sessions" | "calendar";
export const BUILTIN_ORDER: BuiltinCommand[] = ["new", "clear", "model", "usage-limits", "clear-queue", "terminal", "diff", "commit", "agent-skills", "agent-sessions", "calendar"];
/** `/new` leaves the chat, so it runs only when it is the whole draft. */
export const isNavigationCommand = (id: BuiltinCommand) => id === "new";
export const isStandaloneSlash = (text: string, trigger: ComposerTrigger) =>
  trigger.kind === "slash" && text.slice(trigger.start, trigger.end) === text.trim();

const space = (char: string | undefined) => char !== undefined && /\s/.test(char);

/** The `@word` or `/word` the caret is in, or null. `/src/a.ts` is a path, not a command. */
export function detectTrigger(text: string, cursor: number): ComposerTrigger | null {
  let start = Math.max(0, Math.min(text.length, cursor));
  const end = start;
  while (start > 0 && !space(text[start - 1])) start -= 1;
  const token = text.slice(start, end);
  if (token.startsWith("/")) {
    let wordEnd = end;
    while (wordEnd < text.length && !space(text[wordEnd])) wordEnd += 1;
    if (/[/\\]/.test(text.slice(start + 1, wordEnd))) return null;
    return { kind: "slash", query: token.slice(1), start, end };
  }
  // `$name` picks a skill; a price like "$5" has no letters first and stays text.
  if (/^\$[A-Za-z_-]*$/.test(token) && !/\S/.test(text.slice(end, end + 1))) return { kind: "skill", query: token.slice(1), start, end };
  if (token.startsWith("@")) return { kind: "path", query: token.slice(1).replace(/^"/, ""), start, end };
  return null;
}

/** Puts `replacement` over the trigger; a replacement ending in a space swallows one already there. */
export function replaceTrigger(text: string, trigger: ComposerTrigger, replacement: string) {
  const end = replacement.endsWith(" ") && text[trigger.end] === " " ? trigger.end + 1 : trigger.end;
  return { text: text.slice(0, trigger.start) + replacement + text.slice(end), cursor: trigger.start + replacement.length };
}

/** How a picked file reads in the field: `@src/a.ts`, quoted when the path has a space. */
export function mentionToken(path: string) {
  return /\s/.test(path) ? `@"${path.replace(/["\\]/g, "\\$&")}"` : `@${path}`;
}

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const tokenPattern = (path: string) => new RegExp(`(^|\\s)${escapeRegExp(mentionToken(path))}(?=\\s|$)`, "g");
export const hasMention = (text: string, path: string) => tokenPattern(path).test(text);

/** T3 serializeComposerFileLink: `[a.ts](src/a.ts)`, the link the engine and providers read as a file mention. */
export function fileLink(path: string) {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1) || path;
  const label = name.replace(/[\\[\]*_&]/g, "\\$&");
  const destination = encodeURI(path).replaceAll("(", "%28").replaceAll(")", "%29").replaceAll("&", "%26")
    .replaceAll("#", "%23").replaceAll("?", "%3F").replaceAll("\\", "%5C");
  return `[${label}](${destination})`;
}

/** The text sent: every picked file still written as `@path` becomes its file link. */
export function serializeMentions(text: string, paths: string[]) {
  return paths.reduce((current, path) => current.replace(tokenPattern(path), (_, before: string) => before + fileLink(path)), text);
}

/** Drops a mention (and the space after it) from the field. */
export function removeMention(text: string, path: string) {
  return text.replace(new RegExp(`(^|\\s)${escapeRegExp(mentionToken(path))}(?:\\s|$)`, "g"), "$1");
}

/** 3 prefix, 2 substring, 1 letters in order, 0 no match. Case-insensitive. */
export function matchScore(label: string, query: string) {
  if (!query) return 1;
  const l = label.toLowerCase(), q = query.toLowerCase();
  if (l.startsWith(q)) return 3;
  if (l.includes(q)) return 2;
  let i = 0;
  for (const char of l) if (char === q[i]) i += 1;
  return i === q.length ? 1 : 0;
}

/** Before a `/` query, searches only skills; skill rows read the same way. */
export const SKILL_PREFIX = "skill:";

/** What `/` skills match (T3 composerSlashCommandSearch): `skill` lists every skill and `skill:<query>`
 * searches only skills, leaving the other kinds (such as `/agent-skills`) out. */
export function skillQuery(query: string) {
  const lower = query.toLowerCase();
  if (lower === "skill") return { only: true, query: "" };
  const only = lower.startsWith(SKILL_PREFIX);
  return { only, query: only ? query.slice(SKILL_PREFIX.length) : query };
}

export function rank<T>(rows: T[], query: string, labels: (row: T) => string[]) {
  return rows.map((row, index) => ({ row, index, score: Math.max(...labels(row).map(l => matchScore(l, query))) }))
    .filter(r => r.score > 0).sort((a, b) => b.score - a.score || a.index - b.index).map(r => r.row);
}
