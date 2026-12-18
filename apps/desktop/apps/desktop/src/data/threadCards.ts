// What a thread card shows beyond the engine's fields: a project's automatic icon (its own logo file
// or a monogram), the short status pill, a compact age and the diff totals. Pure functions, except the
// logo lookup, which reads the project folder through the daemon's file listing.
import type { ChatThread, FileEntry } from "./contract";
import type { ThreadStatus } from "./threadStatus";

/** Monogram colors for projects without an icon: warm and muted, all readable under white text, none the Arca accent. */
export const AUTO_PALETTE = ["#b9652f", "#2f8a68", "#3a6fb8", "#7457c0", "#b4486b", "#3d8a99", "#8a6a2f", "#56658a", "#a2502f", "#4c8a3c"] as const;

/** FNV-1a: the same project id always picks the same color. */
export function iconColor(projectId: string) {
  let hash = 0x811c9dc5;
  for (let i = 0; i < projectId.length; i++) hash = Math.imul(hash ^ projectId.charCodeAt(i), 0x01000193) >>> 0;
  return AUTO_PALETTE[hash % AUTO_PALETTE.length]!;
}

const STOP = new Set(["the", "a", "an"]);
const HANGUL = /^\p{Script=Hangul}/u;

/** One or two letters for a project name: initials of two Latin words, the first two letters of one word, or one Hangul syllable. */
export function monogram(title: string) {
  const words = title.normalize("NFC").split(/[\s\-_./\\]+/).map((word) => word.replace(/[^\p{L}\p{N}]/gu, "")).filter(Boolean);
  const named = words.length > 1 ? words.filter((word) => !STOP.has(word.toLowerCase())) : words;
  const [first, second] = named.length ? named : words;
  if (!first) return "#";
  if (HANGUL.test(first)) return [...first][0]!;
  if (second && !HANGUL.test(second)) return (first[0]! + second[0]!).toUpperCase();
  return [...first].slice(0, 2).join("").toUpperCase();
}

const LOGO_NAMES = ["apple-touch-icon", "icon", "logo", "app-icon", "favicon"];
const LOGO_EXTS = ["svg", "png", "webp", "jpg", "jpeg"];
const LOGO = new RegExp(`^(${LOGO_NAMES.join("|")})(?:[-_.@][\\w.@-]*)?\\.(${LOGO_EXTS.join("|")})$`, "i");
/** Folders a web or app project keeps its icon in, looked at after the top level. */
export const LOGO_DIRS = ["public", "app", "src/app", "assets", "static", "src/assets"];

/** The best logo among workspace-relative paths: by name (touch icon, icon, logo, favicon), then format, then the order given. */
export function pickLogo(paths: string[]) {
  let best: { path: string; rank: number } | null = null;
  paths.forEach((path, order) => {
    const match = LOGO.exec(path.split("/").at(-1) ?? "");
    if (!match) return;
    const rank = LOGO_NAMES.indexOf(match[1]!.toLowerCase()) * 1e6 + LOGO_EXTS.indexOf(match[2]!.toLowerCase()) * 1e3 + order;
    if (!best || rank < best.rank) best = { path, rank };
  });
  return (best as { path: string } | null)?.path ?? null;
}

/** A logo file in the project folder, or null: the top level first, then the usual icon folders that exist. */
export async function findProjectLogo(list: (dir: string) => Promise<{ entries: FileEntry[] }>) {
  const files = (entries: FileEntry[]) => entries.filter((entry) => entry.kind === "file" && !entry.ignored).map((entry) => entry.path);
  const top = (await list("")).entries;
  const found = pickLogo(files(top));
  if (found) return found;
  const dirs = new Set(top.filter((entry) => entry.kind === "directory" && !entry.ignored).map((entry) => entry.path.replace(/\/$/, "")));
  for (const dir of LOGO_DIRS) {
    if (!dirs.has(dir.split("/")[0]!)) continue;
    // A nested folder that does not exist fails its listing; that only means no logo there.
    const logo = pickLogo(files(await list(dir).then((value) => value.entries, () => [])));
    if (logo) return logo;
  }
  return null;
}

/** The card's short status: what the right column says instead of the time. */
export type Pill = "waiting" | "working" | "starting" | "failed" | "plan" | "done";
const PILL: Record<ThreadStatus, Pill> = { approval: "waiting", input: "waiting", working: "working", connecting: "starting", failed: "failed", plan: "plan", completed: "done" };
export const pillFor = (status: ThreadStatus | null): Pill | null => status ? PILL[status] : null;

/** A compact age: "now", "7m", "5h", "3d", "2w" (Korean: 방금, 7분, 5시간, 3일, 2주). */
export function shortAgo(from: number, now: number, lang: string) {
  const minutes = Math.floor((now - from) / 60000);
  if (!Number.isFinite(minutes)) return null;
  const ko = lang.startsWith("ko");
  const [n, unit] = minutes < 1 ? [0, ""] : minutes < 60 ? [minutes, ko ? "분" : "m"] : minutes < 1440 ? [Math.floor(minutes / 60), ko ? "시간" : "h"]
    : minutes < 20160 ? [Math.floor(minutes / 1440), ko ? "일" : "d"] : [Math.floor(minutes / 10080), ko ? "주" : "w"];
  return unit ? `${n}${unit}` : ko ? "방금" : "now";
}

/** Lines added and removed across a thread's changed files; null when it changed nothing. */
export function diffTotals(changes: ChatThread["changes"]) {
  if (!changes?.length) return null;
  let additions = 0, deletions = 0;
  for (const file of changes) { additions += file.additions; deletions += file.deletions; }
  return additions || deletions ? { additions, deletions } : null;
}
