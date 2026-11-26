import { content } from "micromark-core-commonmark";
import type { Construct } from "micromark-util-types";

const codeIndent = 4;

export const arcaContent: Construct = {
  ...content,
  tokenize(effects, ok, nok) {
    if (this.interrupt) return nok;
    return content.tokenize.call(this, {
      ...effects,
      check(construct, continued, stopped) {
        if (Array.isArray(construct) || typeof construct.tokenize !== "function") return effects.check(construct, continued, stopped);
        const tokenize = construct.tokenize;
        // Content checks whether the paragraph can continue after its current
        // line ending. Read the lookahead prefix before micromark rolls it back.
        const continuation: Construct = {
          ...construct,
          tokenize(innerEffects, accepted, rejected) {
            return tokenize.call(this, innerEffects, (code) => {
              const edge = this.events.at(-1)?.[1];
              return edge?.type === "linePrefix" && this.sliceSerialize(edge, true).length >= codeIndent
                ? rejected(code) : accepted(code);
            }, rejected);
          },
        };
        return effects.check(continuation, continued, stopped);
      },
    }, ok, nok);
  },
};
