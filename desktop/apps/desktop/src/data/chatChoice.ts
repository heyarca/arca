import { parse, toPlainText, type BlockNode } from "@arca/markdown/core";

type Option = { label: string; reply: string; icon?: string; recommended: boolean };
export type ChatChoice = { kind: "choices"; title: string; options: Option[] } | { kind: "action"; option: Option };
type ChoiceContent = { markdown: string; card?: ChatChoice };

function field(value: unknown, limit: number) {
  return typeof value === "string" && value.length <= limit ? value.trim() : "";
}

function option(value: unknown): Option | null {
  if (!value || typeof value !== "object" || !("label" in value)) return null;
  const label = field(value.label, 400);
  if (!label) return null;
  const icon = "icon" in value ? field(value.icon, 12) : "";
  const reply = "reply" in value ? field(value.reply, 2000) : "";
  return { label, reply: reply || label, icon: icon || undefined, recommended: "recommended" in value && value.recommended === true };
}

function decode(source: string): ChatChoice | null {
  let value: unknown;
  try { value = JSON.parse(source); } catch { return null; }
  if (!value || typeof value !== "object" || !("kind" in value)) return null;
  if (value.kind === "action") {
    const action = option(value);
    return action ? { kind: "action", option: action } : null;
  }
  if (value.kind !== "choices" || !("title" in value) || !("options" in value) || !Array.isArray(value.options)) return null;
  const title = field(value.title, 300);
  const options = value.options.map(option);
  return title && options.length >= 2 && options.length <= 8 && options.every(item => item !== null)
    ? { kind: "choices", title, options } : null;
}

const choiceCue = /\b(?:pick|choose|select|which|options|next steps?|how (?:should|would) (?:we|you)|would you like|what (?:should|would) (?:we|you))\b|골라|고르|선택|옵션|어느|어떤 걸|할까요|다음 단계/i;
const recommendation = /\s*[（(](?:recommended|my recommendation|추천|권장)[)）]\s*/i;

export function readChatChoice(source: string, settled: boolean): ChoiceContent | null {
  const hasFence = source.includes("arca-choice");
  if (!hasFence && (!settled || !choiceCue.test(source))) return null;
  const doc = parse(source, { profile: "arca" });
  const tail = doc.blocks.at(-1);
  if (!tail) return null;
  if (tail.kind === "code" && tail.info === "arca-choice") {
    const markdown = source.slice(0, tail.sourceUtf16.start).trimEnd();
    if (!settled) return { markdown };
    const card = decode(tail.copyText);
    return card ? { markdown, card } : null;
  }
  if (!settled) return null;
  const prose = (block: BlockNode | undefined) => block &&
    (block.kind === "paragraph" || block.kind === "heading") ? toPlainText({ ...doc, blocks: [block] }, "search").trim() : "";
  const after = prose(tail);
  const index = doc.blocks.length - (after && choiceCue.test(after) ? 2 : 1);
  const list = doc.blocks[index];
  if (list?.kind !== "list" || list.items.length < 2 || list.items.length > 8) return null;
  const before = doc.blocks[index - 1];
  const question = prose(before);
  if (!choiceCue.test(question) && !choiceCue.test(after)) return null;
  const options = list.items.map(item => {
    if (item.checked !== null || item.blocks.length !== 1) return null;
    const text = prose(item.blocks[0]);
    const recommended = recommendation.test(text) || text.endsWith("👍");
    const label = text.replace(recommendation, " ").replace(/\s*👍$/, "").trim();
    return label && label.length <= 400 ? { label, reply: label, recommended } : null;
  });
  if (!options.every(item => item !== null)) return null;
  const titleBlock = before && choiceCue.test(question) && question.length <= 200 && !/\n/.test(question) ? before : null;
  const title = titleBlock ? question : after.length <= 200 ? after : "";
  const markdown = source.slice(0, (titleBlock ?? list).sourceUtf16.start).trimEnd();
  return { markdown, card: { kind: "choices", title, options } };
}
