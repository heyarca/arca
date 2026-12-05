import { memo } from "react";
import characterBody from "../assets/character/arca-character-body.png";
import type { WorldAgent } from "../data/contract";
import { agentMark, modelPin, modelShort, tool } from "../data/worldAgents";
import type { AgentRole } from "../data/worldAgents";
import { useCharacterId } from "../design/appearance";
import { swatchById } from "../design/chatColor";
import { characterTables, DEFAULT_CHARACTER_ID } from "../design/characterColor";
import { ProviderLogo } from "./ModelPicker";
import { AskBubble, Gear, RaisedHand, Smoke, Sparkles } from "./worldGear";
import "../styles/world-floor.css";

// A little Arca on World's floor: the character's own art (so it is the same Arca), tinted by role,
// with its face redrawn as SVG so it can look happy, worried or neutral, and its gear and pose as
// an SVG overlay. Static: every motion is a CSS animation on a part, so a quiet floor costs nothing.

/** The color a role's Arca takes. Builders are "my Arca": they wear the saved character color (default: the original orange). */
export const ROLE_COLOR: Record<AgentRole, string> = { builder: DEFAULT_CHARACTER_ID, reviewer: "slate", content: "pink", researcher: "pine", ops: "blue" };
const SKIN: Record<AgentRole, string> = { builder: "#ee5a1c", reviewer: "#8ba5b6", content: "#ed77ac", researcher: "#418e7a", ops: "#4a8af7" };
export const tintId = (color: string) => `world-tint-${color}`;
/** The swatch a role really wears: the builder follows the saved character color, the rest keep their own. */
const colorFor = (role: AgentRole, mine: string) => (role === "builder" ? mine : ROLE_COLOR[role]);

const LUMINANCE = ".2126 .7152 .0722 0 0 .2126 .7152 .0722 0 0 .2126 .7152 .0722 0 0 0 0 0 1 0";

/** The recolor filters, once per floor: the role colors as gradient maps over the body's own shading. */
export function WorldTints() {
  const mine = useCharacterId();
  const colors = [...new Set(Object.keys(ROLE_COLOR).map((role) => colorFor(role as AgentRole, mine)))];
  return <svg className="world-tints" width="0" height="0" aria-hidden="true" focusable="false"><defs>
    {colors.filter((color) => color !== DEFAULT_CHARACTER_ID).map((color) => {
      const tables = characterTables(swatchById(color).hex);
      return <filter key={color} id={tintId(color)} colorInterpolationFilters="sRGB">
        <feColorMatrix type="matrix" values={LUMINANCE} />
        <feComponentTransfer>
          <feFuncR type="table" tableValues={tables.r} /><feFuncG type="table" tableValues={tables.g} /><feFuncB type="table" tableValues={tables.b} />
        </feComponentTransfer>
      </filter>;
    })}
  </defs></svg>;
}

// The eyes are the character's own `>` and `|`, in the 100-unit box ArcaPet draws them in.
const LEFT_EYE = "M34 44 C37 45.5 41 47.5 43.5 49.5 C45 51 39 53.5 35 56.5";
const RIGHT_EYE = "M67.3 46.6 C67.3 49 67.3 50 67.3 51 C67.3 52 67.3 53 67.3 54.2";
const HAPPY_LEFT = "M32 52 C34 48 36 46.5 38.5 46.5 C41 46.5 43 48 45 52";
const HAPPY_RIGHT = "M61 52 C63 48 65 46.5 67.5 46.5 C70 46.5 72 48 74 52";

function Face({ mood }: { mood: "neutral" | "happy" | "worried" }) {
  return <svg className="mini-face" viewBox="0 0 100 100" aria-hidden="true" focusable="false" fill="none" stroke="#fafafa" strokeLinecap="round">
    {mood === "happy" ? <>
      <path d={HAPPY_LEFT} strokeWidth="4.2" /><path d={HAPPY_RIGHT} strokeWidth="4.2" />
    </> : <>
      <path d={LEFT_EYE} strokeWidth="5.5" /><path d={RIGHT_EYE} strokeWidth="10" />
    </>}
    {mood === "worried" && <>
      <path d="M31 38 L45 33 M62 33 L76 38" strokeWidth="3.4" stroke="#fafafa" />
      <path className="mini-tear" d="M71 62 q-3 4 0 6 q3 -2 0 -6 Z" fill="#8cc8ff" stroke="none" />
    </>}
  </svg>;
}

export const MiniArca = memo(function MiniArca({ agent }: { agent: Pick<WorldAgent, "id" | "role" | "status" | "model" | "provider"> }) {
  const { role, status } = agent;
  const color = colorFor(role, useCharacterId());
  const mark = agentMark(agent);
  const mood = status === "done" ? "happy" : status === "failed" ? "worried" : "neutral";
  return <span className="mini" data-role={role} data-status={status} style={{ "--mini-skin": role === "builder" && color !== DEFAULT_CHARACTER_ID ? swatchById(color).hex : SKIN[role] } as React.CSSProperties}>
    <span className="mini-shadow" />
    <span className="mini-lift"><span className="mini-body">
      <img className="mini-art" src={characterBody} alt="" draggable={false} style={color === DEFAULT_CHARACTER_ID ? undefined : { filter: `url(#${tintId(color)})` }} />
      <Face mood={mood} />
      <svg className="mini-wear" viewBox="0 0 512 512" aria-hidden="true" focusable="false">
        <Gear role={role} tool={tool(agent)} />
        {status === "approval" && <RaisedHand />}
        {status === "approval" && <AskBubble />}
        {status === "failed" && <Smoke />}
        {status === "done" && <Sparkles />}
      </svg>
    </span></span>
    <span className="mini-pin" data-pin={role} title={modelShort(agent.model)}>
      <ProviderLogo mark={mark} size={12} />
      <span className="mini-pin-name">{modelPin(agent.model)}</span>
    </span>
  </span>;
});
