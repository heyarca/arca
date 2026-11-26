import type { Heading, Html, PhrasingContent, Text } from "mdast";
import type { Extension } from "mdast-util-from-markdown";
import type { Token } from "micromark-util-types";
import type { Atom } from "./source.js";

const textTokens = new Set([
  "data", "characterEscape", "characterReference", "lineEnding", "autolinkEmail", "autolinkProtocol",
  "literalAutolinkEmail", "literalAutolinkHttp", "literalAutolinkWww",
  "codeTextData", "codeFlowValue", "htmlTextData", "htmlFlowData",
]);

export const tokenAtom = (token: Token, text: string): Atom => ({
  start: token.start.offset,
  end: token.type === "lineEnding" ? token.start.offset + 1 : token.end.offset,
  text,
});

export function provenance(arcaSource: string | undefined) {
  const mapped = new WeakMap<object, Atom[]>();
  const lengths = new WeakMap<Text, number>();
  const labels = new WeakMap<object, readonly PhrasingContent[]>();
  const math = new WeakSet<Html>();
  const legacyHeadings = new WeakSet<object>();
  const openedFences = new WeakSet<Token>();
  const closingFenceOffsets = new WeakMap<Token, number>();
  const extension: Extension = {
    enter: {
      arcaMath(token) {
        const node: Html = { type: "html", value: "" };
        math.add(node);
        mapped.set(node, []);
        this.enter(node, token);
      },
      arcaLegacyHeading(token) {
        const heading: Heading = { type: "heading", depth: 3, children: [] };
        legacyHeadings.add(heading);
        this.enter(heading, token);
      },
    },
    exit: {
      arcaMath(token) { this.exit(token); },
      arcaLegacyHeading(token) { this.exit(token); },
    },
    afterExit(token) {
      const parent = this.stack.at(-1);
      const owner = this.stack.at(-2);
      const tail = parent && "children" in parent ? parent.children.at(-1) : undefined;
      if (parent?.type === "html" && math.has(parent) && (token.type === "arcaMathData" || token.type === "lineEnding")) {
        const text = this.sliceSerialize(token);
        mapped.get(parent)!.push(tokenAtom(token, text));
        parent.value += text;
      }
      if (token.type === "labelText" && parent?.type === "fragment" && owner?.type === "image") {
        labels.set(owner, parent.children);
      }
      if (textTokens.has(token.type) && tail?.type === "text" && tail.position?.end.offset === token.end.offset) {
        const length = lengths.get(tail) ?? 0;
        if (length === tail.value.length) return;
        const atom = tokenAtom(token, tail.value.slice(length));
        const prior = mapped.get(tail);
        if (prior) prior.push(atom);
        else mapped.set(tail, [atom]);
        lengths.set(tail, tail.value.length);
      }
      if (token.type === "paragraph" && parent?.type === "listItem" && parent.checked !== null && tail?.type === "paragraph") {
        const head = tail.children[0];
        const start = head?.position?.start.offset;
        if (head?.type === "text" && start !== undefined) {
          const original = mapped.get(head);
          if (original?.[0] && original[0].start < start) {
            const atoms = original.filter((atom) => atom.end > start);
            const first = atoms[0];
            if (first && first.start < start) atoms[0] = { ...first, start, text: first.text.slice(start - first.start) };
            mapped.set(head, atoms);
          }
        }
      }
      if ((token.type === "codeText" || token.type === "codeFenced" || token.type === "codeIndented" ||
           token.type === "htmlText" || token.type === "htmlFlow") && tail) {
        let atoms = buffered.get(token) ?? [];
        if (token.type === "codeFenced" && arcaSource !== undefined) {
          const closing = closingFenceOffsets.get(token) ?? Number.POSITIVE_INFINITY;
          // The initial flow prefixes are outside this buffer. Inside it, keep
          // code-line prefixes but not the prefix of the closing fence itself.
          atoms = atoms.filter((atom) => atom.start < closing && atom.start < atom.end)
            .map((atom) => ({ ...atom, text: arcaSource.slice(atom.start, atom.end) }));
        }
        if (token.type === "codeText") {
          mapped.set(tail, parent?.type === "tableCell" || this.data.inTable ? atoms.flatMap(unescapePipe) : atoms);
        } else {
          if (token.type === "codeFenced" && atoms[0]?.text === "\n") atoms.shift();
          if ((token.type === "codeFenced" || token.type === "codeIndented") && atoms.at(-1)?.text === "\n") atoms.pop();
          if (arcaSource !== undefined && (token.type === "codeIndented" || token.type === "codeFenced") && tail.type === "code") {
            tail.value = atoms.map((atom) => atom.text).join("");
          }
          mapped.set(tail, atoms);
        }
      }
      const active = this.tokenStack.at(-1)?.[0];
      if (token.type === "codeFencedFence" && active?.type === "codeFenced") {
        if (openedFences.has(active)) closingFenceOffsets.set(active, token.start.offset);
        else openedFences.add(active);
      }
      if (arcaSource !== undefined && token.type === "linePrefix" && owner?.type === "code" &&
          (active?.type === "codeIndented" || active?.type === "codeFenced")) {
        const atoms = buffered.get(active) ?? [];
        atoms.push(tokenAtom(token, this.sliceSerialize(token)));
        buffered.set(active, atoms);
      }
      if (textTokens.has(token.type) && parent?.type === "fragment" && tail?.type === "text" && owner &&
          (owner.type === "inlineCode" || owner.type === "code" || owner.type === "html")) {
        const atom = mapped.get(tail)?.at(-1);
        if (active && atom && atom.start === token.start.offset &&
            (owner.type !== "code" || token.type === "codeFlowValue" || token.type === "lineEnding")) {
          const atoms = buffered.get(active) ?? [];
          atoms.push(token.type === "lineEnding" && owner.type === "inlineCode" ? { ...atom, text: " " } : atom);
          buffered.set(active, atoms);
        }
      }
    },
  };
  const buffered = new WeakMap<Token, Atom[]>();
  return { extension, mapped, labels, math, legacyHeadings };
}

function unescapePipe(atom: Atom): readonly Atom[] {
  if (!atom.text.includes("\\")) return [atom];
  const output: Atom[] = [];
  let cursor = 0;
  for (const match of atom.text.matchAll(/\\([\\|])/g)) {
    if (match[1] !== "|") continue;
    if (cursor < match.index) {
      output.push({ start: atom.start + cursor, end: atom.start + match.index, text: atom.text.slice(cursor, match.index) });
    }
    cursor = match.index + 2;
    output.push({ start: atom.start + match.index, end: atom.start + cursor, text: "|" });
  }
  if (cursor < atom.text.length) output.push({ start: atom.start + cursor, end: atom.end, text: atom.text.slice(cursor) });
  return output;
}
