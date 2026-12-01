import { useState } from "react";
import type { ChatMessage, DesktopData } from "../data/contract";
import { dateAndTime } from "../strings/format";
import { useLanguage } from "../strings/language";

const SOURCE_KINDS = {
  promise: "briefingSourcePromise",
  memory: "briefingSourceMemory",
  weather: "briefingSourceWeather",
  web: "briefingSourceWeb",
} as const;

/// Under a delivered brief: the expandable provenance (quotes, fetched dates
/// and only the snapshot URLs the daemon validated) and the "Ask about this"
/// action, which drafts an ordinary chat and never runs anything on its own.
export function BriefingAside({ message, data, onAsk }: {
  message: ChatMessage;
  data: Pick<DesktopData, "openMarkdownLink">;
  onAsk?: (message: ChatMessage) => void;
}) {
  const { t, lang } = useLanguage();
  const meta = message.briefing;
  const [open, setOpen] = useState(false);
  if (!meta) return null;
  const regionId = `briefing-sources-${meta.id}`;
  return <div className="briefing-aside">
    <div className="briefing-actions">
      {meta.sources.length > 0 && <button type="button" className="text-button" aria-expanded={open} aria-controls={regionId}
        onClick={() => setOpen((was) => !was)}>{t("briefingSources")}</button>}
      {onAsk && <button type="button" className="text-button" onClick={() => onAsk(message)}>{t("briefingAskAbout")}</button>}
    </div>
    {open && <div id={regionId} role="region" aria-label={t("briefingSources")} className="briefing-sources">
      <ul>
        {meta.sources.map((source) => <li key={source.id}>
          <div className="briefing-source-head">
            <span>{source.title}</span>
            <span className="briefing-source-kind">{t(SOURCE_KINDS[source.kind])}</span>
          </div>
          <blockquote>{source.excerpt}</blockquote>
          <footer>
            <time>{t("briefingSourceFetched").replace("{time}", dateAndTime(source.fetchedAt, lang))}</time>
            {source.url && <button type="button" className="text-button" onClick={() => void data.openMarkdownLink(source.url!)}>{source.url}</button>}
          </footer>
        </li>)}
      </ul>
    </div>}
  </div>;
}
