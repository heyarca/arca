import { locale } from "../../strings/catalog";
import type { Language, Translate } from "../../strings/catalog";

/** "{hours} h {minutes} min" — the long shape the Day app rows use. */
export function dayDuration(t: Translate, minutes: number): string {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) return localized(t("localUi.durationMinutes"), { minutes: String(rest) });
  if (rest === 0) return localized(t("localUi.durationHours"), { hours: String(hours) });
  return localized(t("localUi.durationHoursMinutes"), { hours: String(hours), minutes: String(rest) });
}

/** VitalsFormat.hoursMinutes — "45m", "3h", "3h 20m", or a dash when there is nothing to sum. */
export function vitalsDuration(t: Translate, minutes: number): string {
  if (minutes <= 0) return "—";
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (hours === 0) return localized(t("localUi.vitalsDurationMinutes"), { minutes: String(rest) });
  if (rest === 0) return localized(t("localUi.vitalsDurationHours"), { hours: String(hours) });
  return localized(t("localUi.vitalsDurationHoursMinutes"), { hours: String(hours), minutes: String(rest) });
}

/** Replaces {tokens} in a catalog string. */
export function localized(template: string, vars: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (_, name) => vars[name] ?? `{${name}}`);
}

function formatDate(date: Date, lang: Language, options: Intl.DateTimeFormatOptions): string {
  return new Intl.DateTimeFormat(locale[lang], options).format(date);
}

/** Header pill: wide weekday, abbreviated month, day — "Saturday, Nov 14". */
export function pillDate(date: Date, lang: Language): string {
  return formatDate(date, lang, { weekday: "long", month: "short", day: "numeric" });
}

/** Status line for a past day: abbreviated date without time. */
export function mediumDate(date: Date, lang: Language): string {
  return formatDate(date, lang, { dateStyle: "medium" });
}

/** Wrap-up row second part: abbreviated month and day. */
export function monthDay(date: Date, lang: Language): string {
  return formatDate(date, lang, { month: "short", day: "numeric" });
}

/** "3:34 PM" style clock time used across the Day rows. */
export function clockTime(date: Date, lang: Language): string {
  return formatDate(date, lang, { hour: "numeric", minute: "numeric" });
}

/** Apple's `.shortened` time, used by "Ready at 9:00 PM · Wrap up today". */
export function shortTime(date: Date, lang: Language): string {
  return formatDate(date, lang, { hour: "numeric", minute: "2-digit" });
}

/** Meal clock time ("3:24 PM") in the meals card. */
export function mealTime(date: Date, lang: Language): string {
  return formatDate(date, lang, { hour: "numeric", minute: "2-digit" });
}

/** "47 seconds ago" / "47초 전" — the named relative style the Swift app uses. */
export function relativeAgo(iso: string, lang: Language, now: Date = new Date()): string {
  const seconds = Math.round((now.getTime() - new Date(iso).getTime()) / 1000);
  const rtf = new Intl.RelativeTimeFormat(locale[lang], { numeric: "auto" });
  if (Math.abs(seconds) < 60) return rtf.format(-seconds, "second");
  const minutes = Math.round(seconds / 60);
  if (Math.abs(minutes) < 60) return rtf.format(-minutes, "minute");
  const hours = Math.round(minutes / 60);
  if (Math.abs(hours) < 24) return rtf.format(-hours, "hour");
  return rtf.format(-Math.round(hours / 24), "day");
}

export function startOfDay(date: Date): Date {
  const copy = new Date(date);
  copy.setHours(0, 0, 0, 0);
  return copy;
}

export function addDays(date: Date, days: number): Date {
  const copy = new Date(date);
  copy.setDate(copy.getDate() + days);
  return copy;
}

export function isSameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}
