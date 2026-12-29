import { parse } from "@arca/markdown/core";
import { render } from "@arca/markdown/react";
import { createElement, type ReactNode } from "react";
import { MeetingDiagram } from "../components/MeetingDiagram";
import type { DiagramSpec, LocalMeeting } from "./localMeetings";

export interface PdfLabels { summary: string; decisions: string; promises: string; noDue: string; footer: string }

const escape = (text: string) => text.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;" })[c]!);

/** The printed page uses fixed light colors (paper), whatever the app theme is. */
const STYLE = `
@page { size: A4; margin: 18mm 16mm; }
* { box-sizing: border-box; }
html { color-scheme: light; }
body { margin: 0; color: #17151a; background: #fff; font: 400 11pt/1.6 "Satoshi", "Pretendard", -apple-system, "Apple SD Gothic Neo", sans-serif; word-break: keep-all; overflow-wrap: anywhere; }
h1 { margin: 0 0 2pt; font-size: 20pt; line-height: 1.25; }
.meta { margin: 0 0 14pt; color: #6b6570; font-size: 9.5pt; }
h2 { margin: 16pt 0 6pt; font-size: 13pt; border-bottom: 1px solid #ebe4dd; padding-bottom: 3pt; }
h3, h4 { margin: 10pt 0 4pt; font-size: 11.5pt; }
p, ul, ol { margin: 4pt 0; }
ul, ol { padding-left: 16pt; }
table { width: 100%; border-collapse: collapse; margin: 6pt 0; font-size: 10pt; }
th, td { border: 1px solid #ddd6cf; padding: 4pt 6pt; text-align: left; vertical-align: top; }
thead { background: #f4f1ee; }
.arca-markdown-table, .arca-markdown-code { border: 0; }
.arca-markdown-code-header { display: none; }
pre { white-space: pre-wrap; font-size: 9pt; background: #f6f4f2; padding: 6pt; border-radius: 4pt; }
.diagram { margin: 6pt 0 10pt; padding: 8pt; border: 1px solid #ebe4dd; border-radius: 8pt; break-inside: avoid; }
.diagram svg { display: block; max-width: 100%; height: auto; margin: 0 auto; font: 500 10pt/1 "Satoshi", "Pretendard", -apple-system, sans-serif; }
.meeting-diagram-node rect { fill: #fff; stroke: #cfc8c1; }
.meeting-diagram-node[data-accent] rect { stroke: #ff6000; stroke-width: 1.5; }
.meeting-diagram-node text { fill: #17151a; }
.meeting-diagram-edge path { fill: none; stroke: #8b8590; stroke-width: 1.2; }
.meeting-diagram-edge text { fill: #46414c; font-size: 8.5pt; paint-order: stroke; stroke: #fff; stroke-width: 4px; }
.meeting-diagram-arrowhead { fill: #8b8590; }
.meeting-diagram-dot { fill: #ff6000; }
.meeting-diagram-group { fill: #46414c; }
.promise small { color: #6b6570; }
footer { margin-top: 18pt; color: #a29ca6; font-size: 8.5pt; }
`;

/** One self-contained HTML document (no scripts, no network) for printing the meeting to PDF.
 *  The static renderer loads on first use, outside the app's startup bundle. */
export async function meetingPdfHtml(meeting: LocalMeeting, diagram: DiagramSpec | null | undefined, labels: PdfLabels, lang: string, untitled: string) {
  const { renderToStaticMarkup } = await import("react-dom/server");
  const markdown = (source: string) => renderToStaticMarkup(render(parse(source, { profile: "arca" }), "wiki", {
    labels: { copy: "", table: "", code: "", checkedTask: "", uncheckedTask: "" },
  }) as ReactNode);
  const notes = meeting.notes;
  const title = notes?.title || untitled;
  const when = new Date(meeting.createdAt).toLocaleString(lang, { dateStyle: "long", timeStyle: "short" });
  const parts = [`<h1>${escape(title)}</h1><p class="meta">${escape(when)} · Arca</p>`];
  if (diagram) parts.push(`<div class="diagram">${renderToStaticMarkup(createElement(MeetingDiagram, { spec: diagram }))}</div>`);
  if (notes) {
    parts.push(`<h2>${escape(labels.summary)}</h2>${markdown(notes.tldr)}`);
    if (notes.decisions.length) parts.push(`<h2>${escape(labels.decisions)}</h2><ul>${notes.decisions.map((d) => `<li>${escape(d)}</li>`).join("")}</ul>`);
    if (notes.promises.length) {
      parts.push(`<h2>${escape(labels.promises)}</h2><ul>${notes.promises.map((p) =>
        `<li class="promise">${p.who ? `<strong>${escape(p.who)}</strong> · ` : ""}${escape(p.what)} <small>${escape(p.due ?? labels.noDue)}</small></li>`).join("")}</ul>`);
    }
    for (const topic of notes.topics) parts.push(`<h2>${escape(topic.title)}</h2>${markdown(topic.body)}`);
  }
  parts.push(`<footer>${escape(labels.footer)}</footer>`);
  return `<!doctype html><html lang="${escape(lang)}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:"><title>${escape(title)}</title><style>${STYLE}</style></head><body>${parts.join("")}</body></html>`;
}

/** A file name for the attachment: the title without characters mail clients reject. */
export function pdfName(title: string) {
  const stem = title.replace(/[\\/:"<>|?*\p{Cc}]/gu, " ").replace(/\s+/g, " ").trim().slice(0, 120);
  return (stem || "Meeting notes") + ".pdf";
}

export function formatBytes(bytes: number, lang: string) {
  const kb = bytes / 1024;
  const value = kb < 1024 ? { n: Math.max(1, Math.round(kb)), unit: "KB" } : { n: Math.round(kb / 102.4) / 10, unit: "MB" };
  return new Intl.NumberFormat(lang).format(value.n) + " " + value.unit;
}
