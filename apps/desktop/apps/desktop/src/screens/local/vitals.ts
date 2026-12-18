import { localized } from "./format";
import type { Translate } from "../../strings/catalog";

/*
 * Ports of VitalsScoring's label ramps, FocusRing's crafted palette, and
 * ChronotypeProfile's next window / narrative / dominant bucket. The label
 * boundaries are the literal source values.
 */

export type FocusWindowData = { hour: number; score: number; minutesObserved: number };

/** FocusRing.tint(for:palette:) — the crafted ramp. */
export function craftedTint(score: number | null | undefined): string {
  if (score === null || score === undefined) return "var(--mute)";
  if (score >= 80) return "var(--link)";
  if (score >= 65) return "var(--speaker-2)";
  if (score >= 50) return "var(--speaker-6)";
  if (score >= 35) return "var(--o1)";
  return "var(--rec)";
}

/** FocusRing.stressTint — a high number is the bad one. */
export function craftedStressTint(score: number | null | undefined): string {
  if (score === null || score === undefined) return "var(--mute)";
  return craftedTint(100 - score);
}

export function readinessLabel(t: Translate, score: number | null | undefined): string {
  if (score === null || score === undefined) return t("localUi.notMeasured");
  if (score >= 80) return t("localUi.readinessLabel4");
  if (score >= 65) return t("localUi.readinessLabel3");
  if (score >= 50) return t("localUi.readinessLabel2");
  if (score >= 35) return t("localUi.readinessLabel1");
  return t("localUi.readinessLabel0");
}

export function stressLabel(t: Translate, score: number | null | undefined): string {
  if (score === null || score === undefined) return t("localUi.notMeasured");
  if (score < 25) return t("localUi.stressLabel0");
  if (score < 40) return t("localUi.stressLabel1");
  if (score < 55) return t("localUi.stressLabel2");
  if (score < 70) return t("localUi.stressLabel3");
  return t("localUi.stressLabel4");
}

export function sleepLabel(t: Translate, score: number | null | undefined): string {
  if (score === null || score === undefined) return t("localUi.sleepNoRecord");
  if (score >= 85) return t("localUi.sleepLabel4");
  if (score >= 70) return t("localUi.sleepLabel3");
  if (score >= 55) return t("localUi.sleepLabel2");
  if (score >= 40) return t("localUi.sleepLabel1");
  return t("localUi.sleepLabel0");
}

export function focusDepthLabel(t: Translate, score: number | null | undefined): string {
  if (score === null || score === undefined) return t("localUi.focusDepthNotMeasured");
  if (score >= 80) return t("localUi.focusDepthLabel3");
  if (score >= 65) return t("localUi.focusDepthLabel2");
  if (score >= 45) return t("localUi.focusDepthLabel1");
  return t("localUi.focusDepthLabel0");
}

/** ChronotypeProfile.nextWindow — threshold 0.7, at least 30 observed minutes. */
export function nextFocusWindow(windows: FocusWindowData[], now: Date = new Date()): FocusWindowData | null {
  const strong = windows.filter((window) => window.score >= 0.7 && window.minutesObserved >= 30);
  if (strong.length === 0) return null;
  const currentHour = now.getHours();
  return strong.find((window) => window.hour > currentHour) ?? strong[0] ?? null;
}

function bestWindows(windows: FocusWindowData[], count = 3, minimumMinutes = 30): FocusWindowData[] {
  return windows
    .filter((window) => window.minutesObserved >= minimumMinutes)
    .sort((a, b) => (a.score === b.score ? a.hour - b.hour : b.score - a.score))
    .slice(0, count)
    .sort((a, b) => a.hour - b.hour);
}

/** ChronotypeProfile.dominantBucket — nil until there is a profile at all. */
export function dominantBucket(windows: FocusWindowData[]): "morning" | "afternoon" | "night" | "wild" | null {
  const usable = windows.filter((window) => window.minutesObserved >= 30 && window.score > 0);
  if (usable.length === 0) return null;
  const weightByBucket = new Map<string, number>();
  for (const window of usable) {
    const bucket = bucketContaining(window.hour);
    weightByBucket.set(bucket, (weightByBucket.get(bucket) ?? 0) + window.score * window.minutesObserved);
  }
  const total = [...weightByBucket.values()].reduce((sum, value) => sum + value, 0);
  if (total <= 0) return null;
  const top = [...weightByBucket.entries()].sort((a, b) => b[1] - a[1])[0];
  if (!top) return null;
  return top[1] / total >= 0.5 ? (top[0] as "morning" | "afternoon" | "night") : "wild";
}

function bucketContaining(hour: number): "morning" | "afternoon" | "night" {
  if (hour >= 5 && hour < 11) return "morning";
  if (hour >= 11 && hour < 17) return "afternoon";
  return "night";
}

export function bucketLabel(t: Translate, bucket: NonNullable<ReturnType<typeof dominantBucket>>): string {
  switch (bucket) {
    case "morning": return t("localUi.bucketMorning");
    case "afternoon": return t("localUi.bucketAfternoon");
    case "night": return t("localUi.bucketNight");
    case "wild": return t("localUi.bucketWild");
  }
}

/** ChronotypeProfile.narrative — merged hour ranges around the peak. */
export function focusNarrative(t: Translate, windows: FocusWindowData[]): string {
  const peaks = bestWindows(windows, 4, 30);
  if (peaks.length === 0) return t("localUi.goldenNarrativeEmpty");
  const ranges = mergeRanges(peaks.map((window) => window.hour));
  const phrase = ranges.map((range) => rangeLabel(range, t)).join(", ");
  return localized(t("localUi.goldenNarrative"), { ranges: phrase });
}

function mergeRanges(hours: number[]): { start: number; end: number }[] {
  const sorted = [...hours].sort((a, b) => a - b);
  const first = sorted[0];
  if (first === undefined) return [];
  const ranges: { start: number; end: number }[] = [];
  let start = first;
  let previous = first;
  for (const hour of sorted.slice(1)) {
    if (hour === previous + 1) {
      previous = hour;
      continue;
    }
    ranges.push({ start, end: previous });
    start = hour;
    previous = hour;
  }
  ranges.push({ start, end: previous });
  return ranges;
}

function rangeLabel(range: { start: number; end: number }, t: Translate): string {
  const endHour = (range.end + 1) % 24;
  if (range.start === range.end) return koreanHour(range.start, t);
  return `${koreanHour(range.start, t)}–${koreanHour(endHour, t)}`;
}

function koreanHour(hour: number, t: Translate): string {
  if (hour === 0) return t("localUi.hourMidnight");
  if (hour < 12) return localized(t("localUi.hourAm"), { hour: String(hour) });
  if (hour === 12) return t("localUi.hourNoon");
  return localized(t("localUi.hourPm"), { hour: String(hour - 12) });
}

export const hasLedgerContent = (ledger: { zoneMinutes: number; absorbed: number; escalated: number; loopsClosed: number } | null | undefined): boolean =>
  Boolean(ledger && (ledger.zoneMinutes > 0 || ledger.absorbed > 0 || ledger.escalated > 0 || ledger.loopsClosed > 0));
