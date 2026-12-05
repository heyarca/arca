import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

export function ScheduleIndicator({ at }: { at?: string | null }) {
  const { lang, t } = useLanguage();
  if (!at || !Number.isFinite(Date.parse(at))) return null;
  const title = t("nextAutomation").replace("{time}", new Intl.DateTimeFormat(lang, {
    dateStyle: "medium", timeStyle: "short",
  }).format(new Date(at)));
  return <time dateTime={at} title={title} aria-label={title} className="thread-schedule"><Icon name="sync" /></time>;
}
