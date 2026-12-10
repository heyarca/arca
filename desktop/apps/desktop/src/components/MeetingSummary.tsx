import { useLayoutEffect, useRef, useState } from "react";
import type { DesktopData } from "../data/contract";
import { useLanguage } from "../strings/language";
import { MarkdownContent } from "./MarkdownContent";

const BULLET = /^\s*(?:[-*•]|\d+[.)])\s+/;
const SHOWN = 5;
const PROSE_SHOWN = 3;

// Markdown that is more than flat bullets or one paragraph: headings, quotes, code, tables, nested or mixed lists.
const BLOCK = /^\s*(?:#{1,6}\s|>|```|~~~|\||[-*•+]\s|\d+[.)]\s)/m;

/** A summary with its own structure (headings, mixed lists, several paragraphs, nesting): shown whole, never flattened. */
export function isStructured(text: string): boolean {
  const raw = text.split("\n").filter((row) => row.trim());
  const flat = raw.length > 1 && raw.every((row) => BULLET.test(row) && !/^\s{2,}|^\t/.test(row));
  if (flat) return false;
  return BLOCK.test(text) || /\n\s*\n/.test(text.trim());
}

/** The summary as short lines: its own bullets, or for older prose notes its first sentences. */
export function summaryLines(text: string): { lines: string[]; bulleted: boolean; rows: string[] } {
  const rows = text.split("\n").map((row) => row.trim()).filter(Boolean);
  if (rows.length > 1 && rows.every((row) => BULLET.test(row))) return { lines: rows.map((row) => row.replace(BULLET, "")), bulleted: true, rows };
  const sentences = text.replace(/\s+/g, " ").trim().split(/(?<=[.!?。])\s+/).filter(Boolean);
  return { lines: sentences, bulleted: false, rows: [] };
}

/** A 3–5 bullet TL;DR; the full text sits behind "Show more" only when there is more than the bullets say. */
export function MeetingSummary({ data, text }: { data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">; text: string }) {
  if (isStructured(text)) return <StructuredSummary data={data} text={text} />;
  return <FlatSummary data={data} text={text} />;
}

/** The whole Markdown, cut by height with Show more when it runs long, so headings and lists keep their shape. */
function StructuredSummary({ data, text }: { data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">; text: string }) {
  const { t } = useLanguage();
  const [full, setFull] = useState(false);
  const [long, setLong] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (el && !full) setLong(el.scrollHeight > el.clientHeight + 1);
  }, [text, full]);
  return <>
    <div ref={box} className="meeting-summary-structured" data-clamped={!full}>
      <MarkdownContent data={data} variant="wiki" source={text} />
    </div>
    {(long || full) && <button type="button" className="meeting-summary-more" aria-expanded={full} onClick={() => setFull(!full)}>{t(full ? "workShowLess" : "memoryShowMore")}</button>}
  </>;
}

function FlatSummary({ data, text }: { data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">; text: string }) {
  const { t } = useLanguage();
  const [full, setFull] = useState(false);
  const { lines, bulleted, rows } = summaryLines(text);
  const limit = bulleted ? SHOWN : PROSE_SHOWN;
  const more = lines.length > limit;
  if (full || lines.length === 0) return <>
    <MarkdownContent data={data} variant="wiki" source={text} />
    {more && <button type="button" className="meeting-summary-more" aria-expanded onClick={() => setFull(false)}>{t("workShowLess")}</button>}
  </>;
  // The same Markdown renderer as the full text, so links and bold in a line read as links and bold.
  // Bullets keep their own markers, so a numbered list stays an <ol>.
  const shown = (bulleted ? rows : lines).slice(0, limit);
  return <>
    <div className="meeting-summary-list">
      <MarkdownContent data={data} variant="wiki" source={shown.join(bulleted ? "\n" : " ")} />
    </div>
    {more && <button type="button" className="meeting-summary-more" aria-expanded={false} onClick={() => setFull(true)}>{t("memoryShowMore")}</button>}
  </>;
}
