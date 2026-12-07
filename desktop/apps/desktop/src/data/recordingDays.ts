import { locale, type Language, type Translate } from "../strings/catalog";
import { relativeDay } from "../strings/format";

type MeetingDay<T> = { key: string; label: string; today: boolean; meetings: T[] };

export function recordingDays<T extends { createdAt: number | string }>(meetings: T[], lang: Language, t: Translate): MeetingDay<T>[] {
  const ordered = [...meetings].sort((a, b) => new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime());
  const dayTitle = new Intl.DateTimeFormat(locale[lang], { month: "long", day: "numeric", weekday: "long" });
  const groups: MeetingDay<T>[] = [];
  for (const item of ordered) {
    const day = new Date(item.createdAt);
    const key = `${day.getFullYear()}-${day.getMonth() + 1}-${day.getDate()}`;
    const last = groups[groups.length - 1];
    if (last && last.key === key) {
      last.meetings.push(item);
      continue;
    }
    const relative = relativeDay(item.createdAt, new Date());
    groups.push({
      key,
      label: relative === null ? dayTitle.format(day) : t(relative),
      today: relative === "today",
      meetings: [item],
    });
  }
  return groups;
}
