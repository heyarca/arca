import { parse, type BlockNode, type InlineNode } from "@arca/markdown/core";
import type { RecordingExport, RecordingText } from "./localMeetings";

export type NoteFormat = "markdown" | "slack" | "plain";
export type RecordingLabels = { untitled: string; summary: string; decisions: string; promises: string; mic: string; system: string; mixed: string; numbered: string; uncertain: string };
type Segment = RecordingText["segments"][number];
const oneLine = (value: string) => value.replace(/\s+/g, " ").trim();
const inlineMarkdown = (value: string) => oneLine(value).replace(/[\\`*_{}[\]<>#]/g, "\\$&");
const escapeSlack = (text: string) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const title = (recording: RecordingText, labels: RecordingLabels) => oneLine(recording.notes?.title ?? "") || labels.untitled;
const date = (at: number, lang: string) => new Date(at).toLocaleString(lang, { dateStyle: "medium", timeStyle: "short" });

function inlineText(nodes: readonly InlineNode[], slack: boolean): string {
  return nodes.map(node => {
    if ("run" in node) {
      const text = slack ? escapeSlack(node.run.text) : node.run.text;
      return slack && node.kind === "inlineCode" ? `\`${text}\`` : text;
    }
    const text = inlineText(node.children, slack);
    if (node.kind === "link" && node.target.kind === "external") {
      const url = node.target.url;
      return slack ? `<${escapeSlack(url)}|${text}>` : `${text} (${url})`;
    }
    if (!slack) return text;
    if (node.kind === "strong") return `*${text}*`;
    if (node.kind === "emphasis") return `_${text}_`;
    if (node.kind === "strike") return `~${text}~`;
    return text;
  }).join("");
}

function blocksText(blocks: readonly BlockNode[], slack: boolean, separator = "\n\n"): string {
  return blocks.map(block => {
    switch (block.kind) {
      case "heading": {
        const text = inlineText(block.children, false);
        return slack ? `*${escapeSlack(text).replace(/\*/g, "") }*` : text;
      }
      case "paragraph": return inlineText(block.children, slack);
      case "code": return slack ? `\`\`\`\n${escapeSlack(block.copyText)}\n\`\`\`` : block.copyText;
      case "literal": return slack ? escapeSlack(block.run.text) : block.run.text;
      case "quote": return blocksText(block.blocks, slack).split("\n").map(line => slack ? `> ${line}` : line).join("\n");
      case "list": return block.items.map((item, i) => {
        const marker = item.checked !== null ? (item.checked ? "✓" : slack ? "☐" : "•") : block.ordered ? `${(block.start ?? 1) + i}.` : "•";
        return `${marker} ${blocksText(item.blocks, slack, "\n").replace(/\n/g, "\n  ")}`;
      }).join("\n");
      case "table": return [block.header, ...block.rows].map(row => row.map(cell => inlineText(cell.children, slack)).join("\t")).join("\n");
      case "thematicBreak": return "";
    }
  }).filter(Boolean).join(separator);
}

function noteBody(recording: RecordingText, labels: RecordingLabels): string[] {
  const notes = recording.notes;
  if (!notes) return [];
  const { tldr, decisions, promises, topics } = notes;
  const parts = [];
  const visibleDecisions = decisions.filter(d => d.trim());
  const visiblePromises = promises.filter(p => p.what.trim());
  if (tldr.trim()) parts.push(`## ${labels.summary}\n${tldr.trim()}`);
  if (visibleDecisions.length) parts.push(`## ${labels.decisions}\n${visibleDecisions.map(d => `- ${oneLine(d)}`).join("\n")}`);
  if (visiblePromises.length) parts.push(`## ${labels.promises}\n${visiblePromises.map(p => {
    const who = inlineMarkdown(p.who);
    const due = inlineMarkdown(p.due ?? "");
    return `- [ ] ${who ? `**${who}**: ` : ""}${oneLine(p.what)}${due ? ` (${due})` : ""}`;
  }).join("\n")}`);
  for (const topic of topics) if (topic.body.trim()) {
    const heading = inlineMarkdown(topic.title);
    parts.push(heading ? `## ${heading}\n${topic.body.trim()}` : topic.body.trim());
  }
  return parts;
}

export function hasRecordingNotes(recording: RecordingText) {
  const n = recording.notes;
  return !!n && (!!n.tldr.trim() || n.decisions.some(d => d.trim()) || n.promises.some(p => p.what.trim()) || n.topics.some(topic => topic.body.trim()));
}

export function copyRecordingNotes(recording: RecordingText, labels: RecordingLabels, lang: string, format: NoteFormat) {
  const body = noteBody(recording, labels);
  if (!body.length) return "";
  const markdown = [`# ${inlineMarkdown(title(recording, labels))}`, date(recording.createdAt, lang), ...body].join("\n\n");
  return format === "markdown" ? markdown : blocksText(parse(markdown, { profile: "arca" }).blocks, format === "slack");
}

export function hasRecordingTranscript(recording: RecordingText) {
  return recording.segments.some(segment => segment.text.trim());
}

function turns(recording: RecordingText) {
  return recording.segments.filter(segment => segment.text.trim()).sort((a, b) => a.startMs - b.startMs);
}

function speakerName(segment: Segment, labels: RecordingLabels) {
  if (segment.speaker) return oneLine(segment.speaker);
  if (segment.speakerNumber) return labels.numbered.replace("{number}", String(segment.speakerNumber));
  if (segment.channel === "mic" || segment.channel === "microphone") return labels.mic;
  if (segment.channel === "system" || segment.channel === "systemAudio") return labels.system;
  return labels.mixed;
}

function speaker(segment: Segment, labels: RecordingLabels) {
  const name = speakerName(segment, labels);
  return segment.speakerUncertain ? labels.uncertain.replace("{name}", name) : name;
}

export function copyRecordingTranscript(recording: RecordingText, labels: RecordingLabels): string {
  const lines = turns(recording).map(turn => `**${inlineMarkdown(speaker(turn, labels))}**: ${turn.text}`);
  return lines.length ? [`# ${inlineMarkdown(title(recording, labels))}`, "", ...lines].join("\n") : "";
}

function timecode(ms: number) {
  const seconds = Math.max(0, Math.round(ms / 1000));
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60].map(n => String(n).padStart(2, "0")).join(":");
}

export function recordingExport(recording: RecordingText, labels: RecordingLabels, lang: string, format: RecordingExport["format"]): RecordingExport | null {
  const lines = turns(recording).map(turn => {
    const name = speaker(turn, labels);
    const hhmmss = timecode(turn.startMs);
    return format === "md" ? `**${inlineMarkdown(name)}** _(${hhmmss})_: ${turn.text}` : `${name} (${hhmmss}): ${turn.text}`;
  });
  if (!lines.length) return null;
  const heading = title(recording, labels);
  const when = date(recording.createdAt, lang);
  const text = format === "md" ? `# ${inlineMarkdown(heading)}\n\n_${when}_\n\n${lines.join("\n\n")}` : `${heading}\n${when}\n\n${lines.join("\n")}`;
  return { format, title: heading, text };
}
