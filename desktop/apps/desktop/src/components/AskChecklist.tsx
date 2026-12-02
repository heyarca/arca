import type { ChatAsk } from "../data/contract";
import { useLanguage } from "../strings/language";

const statusKeys = { pending: "askPending", done: "askDone", delegated: "askDelegated", needsYou: "askNeedsYou" } as const;
const symbols = { pending: "○", done: "✓", delegated: "↗", needsYou: "!" };

export function AskChecklist({ asks }: { asks: ChatAsk[] }) {
  const { t } = useLanguage();
  if (!asks.length) return null;
  return <details open className="ask-checklist">
    <summary>{asks.length === 1 ? t("oneAsk") : t("askCount").replace("{n}", String(asks.length))}</summary>
    <ul>{asks.map((ask, i) => <li key={i} data-status={ask.status}>
      <span aria-hidden="true">{symbols[ask.status]}</span>
      <span>{ask.text}</span><small>{t(statusKeys[ask.status])}</small>
    </li>)}</ul>
  </details>;
}
