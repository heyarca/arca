import { useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { MarkdownContent } from "./MarkdownContent";

const BULLET = /^\s*(?:[-*•]|\d+[.)])\s+/;
const SHOWN = 5;
const PROSE_SHOWN = 3;

/** The summary as short lines: its own bullets, or for older prose notes its first sentences. */
export function summaryLines(text: string): { lines: string[]; bulleted: boolean } {
  const rows = text.split("\n").map((row) => row.trim()).filter(Boolean);
  if (rows.length > 1 && rows.every((row) => BULLET.test(row))) return { lines: rows.map((row) => row.replace(BULLET, "")), bulleted: true };
  const sentences = text.replace(/\s+/g, " ").trim().split(/(?<=[.!?。])\s+/).filter(Boolean);
  return { lines: sentences, bulleted: false };
}

/** A 3–5 bullet TL;DR; the full text sits behind "Show more" only when there is more than the bullets say. */
export function MeetingSummary({ data, text }: { data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">; text: string }) {
  const { t } = useLanguage();
  const [full, setFull] = useState(false);
  const { lines, bulleted } = summaryLines(text);
  const limit = bulleted ? SHOWN : PROSE_SHOWN;
  const more = lines.length > limit;
  if (full || lines.length === 0) return <>
    <MarkdownContent data={data} variant="wiki" source={text} />
    {more && <button type="button" className="meeting-summary-more" aria-expanded onClick={() => setFull(false)}>{t("workShowLess")}</button>}
  </>;
  // The same Markdown renderer as the full text, so links and bold in a line read as links and bold.
  const shown = lines.slice(0, limit);
  return <>
    <div className="meeting-summary-list">
      <MarkdownContent data={data} variant="wiki" source={bulleted ? shown.map((line) => `- ${line}`).join("\n") : shown.join(" ")} />
    </div>
    {more && <button type="button" className="meeting-summary-more" aria-expanded={false} onClick={() => setFull(true)}>{t("memoryShowMore")}</button>}
  </>;
}
