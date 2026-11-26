import { attention, list } from "micromark-core-commonmark";
import { gfm } from "micromark-extension-gfm";
import type { Code, Construct, Extension, State, TokenizeContext } from "micromark-util-types";
import { arcaTables } from "./tables.js";

declare module "micromark-util-types" {
  interface TokenTypeMap {
    arcaMath: "arcaMath";
    arcaMathData: "arcaMathData";
    arcaLegacyHeading: "arcaLegacyHeading";
    arcaLegacyMarker: "arcaLegacyMarker";
  }
}

const eol = (code: Code) => code === -4 || code === -5 || code === -3;
const lineEnd = (source: string, start: number) => {
  const end = source.indexOf("\n", start);
  return end < 0 ? source.length : end;
};

export function grammar(source: string): readonly Extension[] {
  const base = gfm();
  const one = base.flow?.null;
  const table = Array.isArray(one) ? one.find((construct) => construct.name === "table") : one;
  if (!table) throw new Error("The pinned GFM grammar does not provide its table construct.");
  const display = math(source, true);
  const inline = math(source, false);
  const ordered = Object.fromEntries(Array.from({ length: 10 }, (_, i) => [48 + i, arcaList(source)]));
  return [
    { ...base, flow: { ...base.flow, null: arcaTables(source, table) } },
    {
      flow: { 36: display, 92: display, 42: legacyHeading(source), null: noLazyList },
      text: { 36: inline, 92: inline, 42: koreanStrong(source) },
      document: { ...ordered, 42: arcaList(source), 43: arcaList(source), 45: arcaList(source) },
    },
  ];
}

function koreanStrong(source: string): Construct {
  return {
    ...attention,
    tokenize(effects, ok, nok) {
      const start = this.now().offset;
      const prefix = source.slice(Math.max(0, start - 2), start);
      const repair = /\p{P}$/u.test(prefix) && /^\*\*(?=\p{Script=Hangul})/u.test(source.slice(start, start + 4)) &&
        this.events.some(([phase, token]) => phase === "exit" && token.type === "attentionSequence" && token._open &&
          source.slice(token.start.offset, token.end.offset) === "**");
      if (!repair) return attention.tokenize.call(this, effects, ok, nok);
      let closing: ReturnType<typeof effects.exit> | undefined;
      return attention.tokenize.call(this, {
        ...effects,
        exit(type) {
          const token = effects.exit(type);
          if (type === "attentionSequence") {
            // Set this after the built-in tokenizer classifies the sequence.
            closing = token;
          }
          return token;
        },
      }, (code) => {
        if (closing && closing.end.offset - closing.start.offset === 2) {
          closing._close = true;
          closing._open = false;
        }
        return ok(code);
      }, nok);
    },
  };
}

function math(source: string, display: boolean): Construct {
  return {
    concrete: display,
    tokenize(effects, ok, nok) {
      const now = () => this.now();
      const start = now().offset;
      const continuation = effects.check(nonLazyLine, consumeNewline, finish);
      const head = source.slice(start, start + 2);
      const close = head === "$$" ? "$$" : head === "\\[" ? "\\]" :
        !display && head === "\\(" ? "\\)" : !display && /^\$[^\s]/u.test(head) ? "$" : null;
      if (!close) return nok;
      if (head === "\\[" && /^\\\[[ xX]\]/.test(source.slice(start, start + 4))) return nok;
      const width = close.length;
      let opens = width;
      let ends = 0;
      let dataOpen = false;
      if (width === 1) {
        const line = source.slice(start + 1, lineEnd(source, start));
        const end = /^(?:\\.|[^$\\])*\$/.exec(line)?.[0].length;
        if (end === undefined || /\s/u.test(line[end - 2] ?? "") || /\p{N}/u.test(line[end] ?? "")) return nok;
      }
      return (code) => {
        effects.enter("arcaMath");
        beginData();
        return opening(code);
      };

      function opening(code: Code): State | undefined {
        if (--opens < 0) return inside(code);
        effects.consume(code);
        return opening;
      }
      function inside(code: Code): State | undefined {
        if (code === null || (width === 1 && eol(code))) return finish(code);
        if (eol(code)) return display ? continuation(code) : consumeNewline(code);
        beginData();
        const offset = now().offset;
        if (source.startsWith(close!, offset)) {
          ends = width;
          return closing(code);
        }
        effects.consume(code);
        return code === 92 ? escaped : inside;
      }
      function beginData() {
        if (!dataOpen) {
          dataOpen = true;
          effects.enter("arcaMathData");
        }
      }
      function endData() {
        if (dataOpen) {
          effects.exit("arcaMathData");
          dataOpen = false;
        }
      }
      function consumeNewline(code: Code): State {
        endData();
        effects.enter("lineEnding");
        effects.consume(code);
        effects.exit("lineEnding");
        return inside;
      }
      function escaped(code: Code): State | undefined {
        if (code === null || eol(code)) return inside(code);
        effects.consume(code);
        return inside;
      }
      function closing(code: Code): State | undefined {
        if (--ends < 0) return display ? restOfLine(code) : finish(code);
        effects.consume(code);
        return closing;
      }
      function restOfLine(code: Code): State | undefined {
        if (code === null || eol(code)) return finish(code);
        effects.consume(code);
        return restOfLine;
      }
      function finish(code: Code): State | undefined {
        endData();
        effects.exit("arcaMath");
        return ok(code);
      }
    },
  };
}

const nonLazyLine: Construct = {
  partial: true,
  tokenize(effects, ok, nok) {
    const isLazy = () => this.parser.lazy[this.now().line];
    return (code) => {
      effects.enter("lineEnding");
      effects.consume(code);
      effects.exit("lineEnding");
      return (next) => isLazy() ? nok(next) : ok(next);
    };
  },
};

function legacyHeading(source: string): Construct {
  return {
    tokenize(effects, ok, nok) {
      const start = this.now().offset;
      const end = lineEnd(source, start);
      const line = source.slice(start, end).replace(/[ \t]+$/, "");
      if (line.length <= 4 || !line.startsWith("**") || !line.endsWith("**") || line.slice(2, -2).includes("**")) return nok;
      const before = source.slice(source.lastIndexOf("\n", start - 1) + 1, start);
      if (/(?:^|[ \t>])(?:[*+-]|\d{1,9}[.)])[ \t]+$/.test(before)) return nok;
      if (/^[ \t]{0,3}(?:=+|-+)[ \t]*$/.test(source.slice(end + 1, lineEnd(source, end + 1)))) return nok;
      const contentEnd = start + line.length - 2;
      const offset = () => this.now().offset;
      return (code) => {
        effects.enter("arcaLegacyHeading");
        effects.enter("arcaLegacyMarker");
        return opening(code);
      };
      function opening(code: Code): State | undefined {
        if (offset() === start + 2) {
          effects.exit("arcaLegacyMarker");
          effects.enter("chunkText", { contentType: "text" });
          return inside(code);
        }
        effects.consume(code);
        return opening;
      }
      function inside(code: Code): State | undefined {
        if (offset() === contentEnd) {
          effects.exit("chunkText");
          effects.enter("arcaLegacyMarker");
          return closing(code);
        }
        effects.consume(code);
        return inside;
      }
      function closing(code: Code): State | undefined {
        if (offset() === end) {
          effects.exit("arcaLegacyMarker");
          effects.exit("arcaLegacyHeading");
          return ok(code);
        }
        effects.consume(code);
        return closing;
      }
    },
  };
}

const noLazyList: Construct = {
  tokenize(_effects, ok, nok) {
    if (!this.interrupt || !this.parser.lazy[this.now().line]) return nok;
    return ok;
  },
};

function arcaList(source: string): Construct {
  return {
    ...list,
    tokenize(effects, ok, nok) {
      const start = this.now().offset;
      const line = source.slice(start, lineEnd(source, start));
      if (/^(?:[*+-]|\d{1,9}[.)])[ \t]*$/.test(line) && start + line.length === source.length) return nok;
      let nested = false;
      const lineNumber = this.now().line;
      for (let i = this.events.length - 1; i >= 0; i--) {
        const token = this.events[i]![1];
        if (token.start.line !== lineNumber) break;
        if (token.type === "listItemIndent") {
          nested = true;
          break;
        }
      }
      const context = nested ? Object.assign(Object.create(this) as TokenizeContext, { interrupt: false }) : this;
      return list.tokenize.call(context, effects, ok, nok);
    },
  };
}
