import type { Code, Construct, State, TokenizeContext } from "micromark-util-types";

const pipe = 124;
const ordinary = 97;
const delimiter = /^[ \t>]*\|?[ \t]*:?-+:?[ \t]*(?:\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/;

export function arcaTables(source: string, gfmTable: Construct): Construct {
  const cache = new Map<number, LinePipes>();
  function at(offset: number) {
    const start = source.lastIndexOf("\n", offset - 1) + 1;
    let row = cache.get(start);
    if (!row) {
      const end = source.indexOf("\n", start);
      row = linePipes(source.slice(start, end === -1 ? undefined : end), start);
      cache.set(start, row);
    }
    return row;
  }
  return {
    ...gfmTable,
    tokenize(effects, ok, nok) {
      const offset = this.now().offset;
      const row = at(offset);
      if (!row.structural.some((index) => index >= offset)) return nok;
      const events = this.events;
      let index = events.length;
      while (index && ["lineEnding", "linePrefix"].includes(events[index - 1]![1].type)) index--;
      const tail: string | undefined = events[index - 1]?.[1].type;
      const afterTable = tail === "tableHead" || tail === "tableRow";
      const nextLine = source.indexOf("\n", offset) + 1;
      const nextEnd = nextLine && source.indexOf("\n", nextLine);
      const maybeNextTable = nextLine && delimiter.test(source.slice(nextLine, nextEnd === -1 ? undefined : nextEnd));
      const now = () => this.now();
      const headerContext = () => Object.assign(Object.create(this) as TokenizeContext, { events: events.slice(0, index - 1) });

      function tokenizeWithShield(
        parser: TokenizeContext, success: State, failure: State,
      ): State {
        let raw: Code;
        let finished = false;
        const finish = (boundary: State): State => () => {
          finished = true;
          return boundary(raw);
        };
        let state = gfmTable.tokenize.call(parser, {
          ...effects,
          consume() { effects.consume(raw); },
        }, finish(success), finish(failure));
        return advance;
        function advance(code: Code): State | undefined {
          raw = code;
          const shielded = code === pipe && row.shielded.has(now().offset);
          const next = state(shielded ? ordinary : code);
          if (!next || finished) return next;
          state = next;
          return advance;
        }
      }

      if (afterTable && maybeNextTable) {
        // The pinned table construct chooses body vs. header from the last event.
        // Try its normal header parser before consuming this line as a body row.
        return effects.attempt({
          partial: true,
          tokenize(_innerEffects, headOk, headNok) {
            return tokenizeWithShield(headerContext(), headOk, headNok);
          },
        }, ok, tokenizeWithShield(this, ok, nok));
      }
      return tokenizeWithShield(this, ok, nok);
    },
  };
}

interface LinePipes {
  readonly structural: readonly number[];
  readonly shielded: ReadonlySet<number>;
}

function linePipes(line: string, start: number): LinePipes {
  // Match equal-length backtick runs. An unmatched opener does not hide later pipes.
  const backticks = [...line.matchAll(/`+/g)];
  const nextSame = new Map<number, number>();
  const close = new Map<number, number>();
  for (let i = backticks.length - 1; i >= 0; i--) {
    const tick = backticks[i]!;
    const next = nextSame.get(tick[0].length);
    if (next !== undefined) close.set(tick.index, next);
    nextSame.set(tick[0].length, tick.index);
  }
  const structural: number[] = [];
  const shielded = new Set<number>();
  for (let i = 0; i < line.length; i++) {
    const char = line[i];
    if (char === "\\" && /[\\|`]/.test(line[i + 1] ?? "")) {
      i++;
    } else if (char === "`") {
      const end = close.get(i);
      if (end !== undefined) {
        for (let inner = line.indexOf("|", i + 1); inner !== -1 && inner < end; inner = line.indexOf("|", inner + 1)) {
          shielded.add(start + inner);
        }
        i = end;
      }
      while (line[i + 1] === "`") i++;
    } else if (char === "|") structural.push(start + i);
  }
  return { structural, shielded };
}
