import type { ReactNode } from "react";
import type { ReactionId } from "../data/reaction";
import "../styles/reaction.css";

// Arca's own reaction glyphs: flat 24px marks in the orange family plus neutral, drawn here so no
// system emoji font is involved. Each has a spring pop-in (the pill) and one signature motion
// (styles/reaction.css) that plays once for a fresh message and again on hover.
// Classes: o = Arca orange, l = light orange, w = white feature, n = neutral ink.
const GLYPHS: Record<ReactionId, ReactNode> = {
  heart: <g className="g-body"><path className="o" d="M12 21.2C6.2 17.3 3 13.9 3 9.9 3 7.2 5 5.2 7.6 5.2c1.8 0 3.3 1 4.4 2.6 1.1-1.6 2.6-2.6 4.4-2.6C19 5.2 21 7.2 21 9.9c0 4-3.2 7.4-9 11.3Z" /><path className="stroke-l" d="M6.4 9.4c.2-1.2 1-2 2.1-2.2" /></g>,
  wave: <g className="g-body"><rect className="l" x="6.4" y="3.2" width="3" height="10.4" rx="1.5" transform="rotate(-8 7.9 13)" /><rect className="l" x="9.5" y="2.2" width="3" height="11.4" rx="1.5" /><rect className="l" x="12.6" y="2.8" width="3" height="10.8" rx="1.5" transform="rotate(6 14 13)" /><rect className="l" x="15.4" y="4.8" width="2.8" height="9" rx="1.4" transform="rotate(14 16.8 13)" /><path className="o" d="M5.4 12.6c0-1.1.9-1.7 1.8-1.7h9.9c1 0 1.7.8 1.7 1.8 0 4.5-2.7 8.1-7 8.1-3.2 0-6.4-2.4-6.4-5.3Z" /><path className="o" d="M3.4 13.4c-.6-1.1.1-2.3 1.1-2.4.9-.1 1.5.5 2.3 1.9l.5 3.6c-1.3-.3-3.1-1.9-3.9-3.1Z" /></g>,
  wrench: <g className="g-body"><path className="o" d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" /><circle className="w" cx="5.7" cy="18.3" r="1" /></g>,
  bolt: <g className="g-body"><path className="o" d="M13.6 1.8 4.6 13.2h6.1l-1.1 9 9.2-12h-6.2Z" /><path className="stroke-l" d="M12.6 5.2 8.6 10.6h3.1" /><g className="spark"><path className="stroke-n" d="M20 2.6v3M18.5 4.1h3" /></g></g>,
  laugh: <g className="g-body"><circle className="o" cx="6.4" cy="6.4" r="2.8" /><circle className="o" cx="17.6" cy="6.4" r="2.8" /><rect className="o" x="3.6" y="5.6" width="16.8" height="15.2" rx="7.6" /><path className="stroke-w" d="M7.4 11.6c.5-1.3 1.9-1.3 2.4 0M14.2 11.6c.5-1.3 1.9-1.3 2.4 0" /><path className="w" d="M8.2 14.4h7.6c0 2.2-1.7 3.6-3.8 3.6s-3.8-1.4-3.8-3.6Z" /></g>,
  fire: <g className="g-body"><path className="o" d="M12.4 1.6c.5 3-1 4.3-2.6 6-1.9 2-3.4 3.9-3.4 7 0 3.6 2.6 6.4 5.6 6.4 3.3 0 5.8-2.6 5.8-6.2 0-2.4-1-4.2-2.4-5.4.1 1.4-.5 2.3-1.3 2.9.2-3.7-.6-7.8-1.7-10.7Z" /><path className="l" d="M12.2 21.8c-2 0-3.5-1.6-3.5-3.7 0-2 1.5-3.1 2.5-4.5.4 1 1 1.4 1.7 2 .8.7 1.6 1.4 1.6 2.6 0 2-1.1 3.6-2.3 3.6Z" /></g>,
  think: <g className="g-body"><circle className="o" cx="6.4" cy="7.2" r="2.8" /><circle className="o" cx="17.6" cy="7.2" r="2.8" /><rect className="o" x="3.6" y="6.4" width="16.8" height="14.4" rx="7.2" /><circle className="w" cx="9.2" cy="13" r="1.5" /><circle className="w" cx="14.8" cy="13" r="1.5" /><path className="stroke-w" d="M9.6 17.2h4.8" /><g className="dots"><circle className="n" cx="21" cy="3.4" r="1.1" /><circle className="n" cx="22.6" cy="1" r=".6" /></g></g>,
  eyes: <g className="g-body"><ellipse className="w rim" cx="7.6" cy="12" rx="5" ry="6.4" /><ellipse className="w rim" cx="16.4" cy="12" rx="5" ry="6.4" /><circle className="o pupil" cx="8.4" cy="13" r="2.4" /><circle className="o pupil" cx="17.2" cy="13" r="2.4" /></g>,
};

/** Arca's reaction under the person's message. `fresh` plays the pop-in and signature motion once. */
export function ArcaReaction({ id, fresh, label }: { id: ReactionId; fresh?: boolean; label: string }) {
  return (
    <span className="arca-reaction" data-fresh={fresh || undefined} data-glyph={id} role="img" aria-label={label}>
      <svg className="reaction-glyph" viewBox="0 0 24 24" aria-hidden="true">{GLYPHS[id]}</svg>
    </span>
  );
}
