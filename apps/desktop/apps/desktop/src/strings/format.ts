import { locale } from "./catalog";
import type { Language, StringKey } from "./catalog";

/** "Dec 18, 3:00 PM", with the year when it is not this one. */
export function dateAndTime(timestamp: string, lang: Language, timeZone?: string, now = new Date()): string {
  const year = new Intl.DateTimeFormat("en-US", { year: "numeric", timeZone });
  const when = new Date(timestamp);
  return new Intl.DateTimeFormat(locale[lang], {
    ...(year.format(when) === year.format(now) ? {} : { year: "numeric" }),
    month: "short", day: "numeric", hour: "numeric", minute: "2-digit", hourCycle: lang === "ko" ? "h23" : "h12", timeZone,
  }).format(when);
}

/** "Dec 18" for a calendar day like 2026-12-18, with the year when it is not this one; other words stay as they are. */
export function dayLabel(day: string, lang: Language, now = new Date()): string {
  const [, year, month, date] = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day) ?? [];
  if (!year) return day;
  return new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", ...(Number(year) === now.getFullYear() ? {} : { year: "numeric" }) })
    .format(new Date(Number(year), Number(month) - 1, Number(date)));
}

export function duration(seconds: number, lang: Language): string {
  const wholeSeconds = Math.floor(seconds);
  const inMinutes = wholeSeconds >= 60;
  return new Intl.NumberFormat(locale[lang], {
    style: "unit", unit: inMinutes ? "minute" : "second", unitDisplay: "short",
  }).format(inMinutes ? Math.floor(wholeSeconds / 60) : wholeSeconds);
}

export function relativeDay(timestamp: string | number, now: Date, timeZone?: string): "today" | "yesterday" | null {
  const calendar = new Intl.DateTimeFormat("en-US", {
    year: "numeric", month: "numeric", day: "numeric", timeZone,
  });
  const dayNumber = (date: Date) => {
    const parts = Object.fromEntries(calendar.formatToParts(date).map(({ type, value }) => [type, value]));
    return Date.UTC(Number(parts.year), Number(parts.month) - 1, Number(parts.day)) / 86_400_000;
  };
  const daysAgo = dayNumber(now) - dayNumber(new Date(timestamp));
  const labels = ["today", "yesterday"] as const satisfies readonly StringKey[];
  return labels[daysAgo] ?? null;
}

export function transcriptTime(seconds: number, lang: Language): string {
  const integer = new Intl.NumberFormat(locale[lang], { useGrouping: false });
  const padded = new Intl.NumberFormat(locale[lang], { minimumIntegerDigits: 2, useGrouping: false });
  const whole = Math.floor(seconds);
  return `${integer.format(Math.floor(whole / 60))}:${padded.format(whole % 60)}`;
}

export function modelProgress(downloaded: number, total: number, lang: Language, status: string): string {
  const size = new Intl.NumberFormat(locale[lang], { maximumFractionDigits: 0 });
  return `${status} · ${size.format(downloaded / 1e6)} / ${size.format(total / 1e6)} MB`;
}
