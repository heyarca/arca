import type { ReactNode } from "react";
import type { AgentRole } from "../data/worldAgents";

// What a little Arca wears and carries on World's floor, drawn on the same 512 x 512 canvas as the
// character art (eyes near (203, 257) and (346, 252), lap at the lower right). Colors are literal:
// the character changes color, the tools keep theirs in light and dark.

const INK = "#1d1f24";
const WOOD = "#9a6a38";
const STEEL = "#8d97a4";

/** Glasses on the face: the reviewer's. */
const Glasses = () => <g className="gear-glasses" data-gear="glasses" fill="none" stroke={INK} strokeWidth="9" strokeLinecap="round">
  <circle cx="203" cy="258" r="60" fill="#ffffff" fillOpacity=".16" />
  <circle cx="346" cy="254" r="52" fill="#ffffff" fillOpacity=".16" />
  <path d="M262 250 Q276 236 294 248 M144 252 L104 240 M398 250 L440 238" />
</g>;

/** One held tool; `swing` turns it about the hand at the bottom of its handle. */
function Held({ children, className, gear }: { children: ReactNode; className?: string; gear: string }) {
  return <g className="gear-held" data-gear={gear}><g className={className}>{children}</g></g>;
}

const Magnifier = () => <Held gear="magnifier" className="gear-sweep">
  <path d="M452 478 L404 396" stroke={WOOD} strokeWidth="18" strokeLinecap="round" />
  <circle cx="378" cy="348" r="46" fill="#d6ecff" fillOpacity=".5" stroke={INK} strokeWidth="11" />
  <path d="M352 332 Q362 316 380 314" stroke="#ffffff" strokeWidth="8" strokeLinecap="round" fill="none" />
</Held>;

const Pickaxe = () => <Held gear="pickaxe" className="gear-swing">
  <path d="M410 484 L410 300" stroke={WOOD} strokeWidth="16" strokeLinecap="round" />
  <path d="M340 316 Q410 252 480 316 L466 332 Q410 288 354 332 Z" fill={STEEL} stroke={INK} strokeWidth="7" strokeLinejoin="round" />
</Held>;

const Hammer = () => <Held gear="hammer" className="gear-swing">
  <path d="M410 484 L410 312" stroke={WOOD} strokeWidth="16" strokeLinecap="round" />
  <rect x="354" y="278" width="112" height="56" rx="12" fill={STEEL} stroke={INK} strokeWidth="7" />
  <path d="M390 278 V334" stroke={INK} strokeWidth="6" strokeOpacity=".4" />
</Held>;

const Camera = () => <Held gear="camera" className="gear-camera">
  <rect x="296" y="338" width="156" height="108" rx="24" fill="#2c3139" stroke={INK} strokeWidth="6" />
  <rect x="328" y="318" width="58" height="26" rx="9" fill="#2c3139" />
  <circle cx="374" cy="392" r="34" fill="#14161a" stroke="#556070" strokeWidth="9" />
  <circle cx="374" cy="392" r="14" fill="#5b9bff" fillOpacity=".7" />
  <circle cx="426" cy="362" r="9" fill="#ffffff" />
  <circle cx="318" cy="362" r="5" fill="#ef4444" />
  <circle className="gear-flash" cx="426" cy="362" r="58" fill="#ffffff" />
</Held>;

const Book = () => <Held gear="book" className="gear-book">
  <path d="M286 436 Q338 408 392 436 V488 Q338 462 286 488 Z" fill="#f4efe2" stroke={INK} strokeWidth="6" strokeLinejoin="round" />
  <path d="M392 436 Q446 408 498 436 V488 Q446 462 392 488 Z" fill="#fbf8f0" stroke={INK} strokeWidth="6" strokeLinejoin="round" />
  <path d="M392 436 V488" stroke={INK} strokeWidth="6" />
  <path d="M308 450 Q338 436 370 450 M308 466 Q338 452 370 466 M414 450 Q446 436 476 450 M414 466 Q446 452 476 466" stroke="#9aa3ad" strokeWidth="5" fill="none" strokeLinecap="round" />
  <path className="gear-page" d="M392 436 Q446 408 498 436 V488 Q446 462 392 488 Z" fill="#ffffff" stroke={INK} strokeWidth="6" strokeLinejoin="round" />
</Held>;

const Wrench = () => <Held gear="wrench" className="gear-swing">
  <path d="M410 484 L424 330" stroke={STEEL} strokeWidth="24" strokeLinecap="round" />
  <path d="M398 288 L424 318 L450 288 A44 44 0 1 1 398 288 Z" fill={STEEL} stroke={INK} strokeWidth="7" strokeLinejoin="round" />
  <circle cx="424" cy="342" r="8" fill={INK} fillOpacity=".35" />
</Held>;

/** The accessories of a role. Builders alternate pickaxe and hammer, which `tool` decides. */
export function Gear({ role, tool }: { role: AgentRole; tool: "pickaxe" | "hammer" | null }) {
  switch (role) {
    case "reviewer": return <><Glasses /><Magnifier /></>;
    case "builder": return tool === "hammer" ? <Hammer /> : <Pickaxe />;
    case "content": return <Camera />;
    case "researcher": return <Book />;
    case "ops": return <Wrench />;
  }
}

/** The raised arm of an agent that waits for the person. Colored like the body it belongs to. */
export const RaisedHand = () => <g className="gear-hand">
  <path d="M108 372 Q70 320 84 196" fill="none" stroke="var(--mini-skin)" strokeWidth="46" strokeLinecap="round" />
  <circle cx="84" cy="176" r="38" fill="var(--mini-skin)" />
</g>;

/** The "!" bubble over the head of an agent that needs the person. */
export const AskBubble = () => <g className="gear-ask">
  <path d="M352 40 H470 Q494 40 494 64 V122 Q494 146 470 146 H430 L402 176 L408 146 H352 Q328 146 328 122 V64 Q328 40 352 40 Z" fill="#ffffff" stroke={INK} strokeWidth="8" strokeLinejoin="round" />
  <rect x="402" y="62" width="20" height="50" rx="10" fill="#ff6000" />
  <circle cx="412" cy="128" r="11" fill="#ff6000" />
</g>;

/** Smoke over the head of an agent that failed. */
export const Smoke = () => <g className="gear-smoke" fill="#6b7078">
  <circle className="puff1" cx="236" cy="52" r="30" />
  <circle className="puff2" cx="290" cy="40" r="24" />
  <circle className="puff3" cx="196" cy="34" r="20" />
</g>;

/** Sparkles around an agent that just finished. */
export const Sparkles = () => <g className="gear-sparkles" fill="#ffd25a" stroke="#b7791f" strokeWidth="5" strokeLinejoin="round">
  <path className="sp1" d="M92 90 l12 30 30 12 -30 12 -12 30 -12 -30 -30 -12 30 -12 Z" />
  <path className="sp2" d="M420 60 l9 22 22 9 -22 9 -9 22 -9 -22 -22 -9 22 -9 Z" />
  <path className="sp3" d="M444 200 l8 18 18 8 -18 8 -8 18 -8 -18 -18 -8 18 -8 Z" />
</g>;
