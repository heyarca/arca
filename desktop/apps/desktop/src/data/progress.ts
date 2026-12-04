// World progress: XP from real counts on this Mac. A source this host cannot read is absent (null)
// and earns nothing; it is never shown as zero or a dash.

export type ProgressSource = "chats" | "days" | "recordings" | "runs" | "promises";
export type ProgressCounts = Partial<Record<ProgressSource, number | null>>;

/** XP per counted item, in display order. */
export const XP_PER: Record<ProgressSource, number> = { chats: 10, days: 15, recordings: 30, runs: 25, promises: 20 };
const ORDER: ProgressSource[] = ["chats", "days", "recordings", "runs", "promises"];

/** XP needed to reach a level: 0, 100, 300, 600, 1000, 1500, … (each step 100 more than the last). */
export function xpForLevel(level: number) {
  return 50 * (level - 1) * level;
}

/** The level an XP total is at, and where it stands in it: the one place a level is worked out. */
export function levelOf(xp: number) {
  let level = 1;
  while (xpForLevel(level + 1) <= xp) level++;
  const floor = xpForLevel(level);
  const next = xpForLevel(level + 1);
  return { level, intoLevel: xp - floor, levelSpan: next - floor, toNext: next - xp };
}

export function progress(counts: ProgressCounts) {
  const rows = ORDER.flatMap((source) => {
    const count = counts[source];
    return typeof count === "number" && Number.isFinite(count) && count >= 0 ? [{ source, count, xp: count * XP_PER[source] }] : [];
  });
  const xp = rows.reduce((sum, row) => sum + row.xp, 0);
  return { rows, xp, ...levelOf(xp) };
}

/** What the world repairs at each level; the scene draws a piece once its level is reached. */
export const REPAIRS = [
  { level: 1, id: "shelter" },
  { level: 2, id: "grass" },
  { level: 3, id: "lights" },
  { level: 4, id: "windmill" },
  { level: 5, id: "garden" },
  { level: 6, id: "signal" },
] as const;
export type RepairId = (typeof REPAIRS)[number]["id"];

/** Share of the far city's windows lit: none before lights return, then a tenth more per level. */
export function litShare(level: number) {
  return level < 3 ? 0 : Math.min(1, 0.18 + (level - 3) * 0.12);
}
