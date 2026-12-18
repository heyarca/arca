import type { ChatProvider, ChatThread } from "../data/contract";
import { useLanguage } from "../strings/language";
import { locale } from "../strings/catalog";
import "../styles/chat-runs.css";

/// What is left before the composer says no: the busiest usage window of the thread's provider
/// (T3 usage limits) and how full the model's context is. Nothing shows until it is worth a glance.
const SHOW_FROM = 50;

export function UsageMeter({ provider, thread }: { provider?: ChatProvider; thread?: ChatThread | null }) {
  const { lang, t } = useLanguage();
  const now = Date.now();
  const windows = (provider?.usageWindows ?? []).filter((w) => !w.resetsAt || Date.parse(w.resetsAt) > now);
  const busiest = windows.reduce<(typeof windows)[number] | null>((top, w) => !top || w.usedPercent > top.usedPercent ? w : top, null);
  const context = thread?.contextUsage;
  const filled = context ? Math.round((context.usedTokens / context.maxTokens) * 100) : 0;
  const date = new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
  const showLimit = busiest && busiest.usedPercent >= SHOW_FROM;
  const showContext = context && filled >= SHOW_FROM;
  if (!showLimit && !showContext) return null;
  return <span className="usage-meter">
    {showLimit && <span className="usage-chip" data-level={busiest.usedPercent >= 90 ? "high" : undefined}
      title={busiest.resetsAt ? t("usageResets").replace("{time}", date.format(new Date(busiest.resetsAt))) : undefined}>
      {t("usageUsed").replace("{label}", busiest.label).replace("{percent}", String(Math.round(busiest.usedPercent)))}
    </span>}
    {showContext && <span className="usage-chip" data-level={filled >= 90 ? "high" : undefined}
      title={t(context.autoCompact ? "usageContextAuto" : "usageContextManual")}>
      {t("usageContext").replace("{percent}", String(Math.min(filled, 100)))}
    </span>}
  </span>;
}

/// The banner when the last turn stopped on a usage limit, with when it frees up.
export function LimitBanner({ hit }: { hit: NonNullable<ChatThread["limitHit"]> }) {
  const { lang, t } = useLanguage();
  const reset = hit.resetAt && Date.parse(hit.resetAt) > Date.now()
    ? new Intl.DateTimeFormat(locale[lang], { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }).format(new Date(hit.resetAt)) : null;
  return <div className="run-banner" role="alert"><span>{reset ? t("limitHitReset").replace("{time}", reset) : t("limitHit")}</span></div>;
}
