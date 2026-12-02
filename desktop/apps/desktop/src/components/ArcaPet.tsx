import { useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import character from "../assets/character/arca-character.png";
import characterBody from "../assets/character/arca-character-body.png";
import characterFace from "../assets/character/arca-character-face.png";
import { useCharacterId } from "../design/appearance";
import { swatchById } from "../design/chatColor";
import { characterTables, DEFAULT_CHARACTER_ID } from "../design/characterColor";
import "../styles/pet.css";

// The current Arca character (matte orange, two ears, white >| face). The art carries its own
// face, so mood is motion on the whole figure (styles/pet.css), never an overlay.
const LUMINANCE = ".2126 .7152 .0722 0 0 .2126 .7152 .0722 0 0 .2126 .7152 .0722 0 0 0 0 0 1 0";

/** One layer of the art. If its file fails to load, the browser's broken-image icon never shows:
 *  it falls back to `fallback` (the finished character) and, failing that, draws nothing. */
function Layer({ src, fallback, filter, onFallback }: { src: string; fallback?: string; filter?: string; onFallback?: () => void }) {
  const [failed, setFailed] = useState(0);
  const shown = failed === 0 ? src : failed === 1 ? fallback : undefined;
  if (!shown) return null;
  return <img src={shown} alt="" draggable={false} style={failed === 0 && filter ? { filter } : undefined}
    onError={() => { setFailed((n) => n + 1); if (failed === 0) onFallback?.(); }} />;
}

export function ArcaPet({ size = "hero", mood = "idle", colorId, typing = false }: {
  size?: "hero" | "avatar" | "nav" | "card" | "empty";
  mood?: "idle" | "listening" | "thinking";
  /** A fixed color (swatch previews); otherwise the saved character color. */
  colorId?: string;
  /** Draw the same colored body with animated eyes instead of its usual face. */
  typing?: boolean;
}) {
  const saved = useCharacterId();
  const swatch = swatchById(colorId ?? saved);
  const motion = useRef<HTMLSpanElement>(null);
  const lastColor = useRef(swatch.id);
  useLayoutEffect(() => {
    if (lastColor.current === swatch.id) return;
    lastColor.current = swatch.id;
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const bounce = motion.current?.animate?.([
      { transform: "scale(1, 1)" },
      { transform: "scale(1.10, .88)", offset: .22, easing: "cubic-bezier(.2,.75,.35,1)" },
      { transform: "translateY(-7%) scale(.93, 1.09)", offset: .56 },
      { transform: "scale(1.035, .97)", offset: .78 },
      { transform: "scale(1, 1)" },
    ], { duration: 370, easing: "ease-out" });
    return () => bounce?.cancel();
  }, [swatch.id]);
  const filterId = `arca-tint-${useId().replace(/[^\w-]/g, "")}`;
  const tables = useMemo(() => swatch.id === DEFAULT_CHARACTER_ID ? null : characterTables(swatch.hex), [swatch]);
  // The faceless body is only drawn while typing; if it is missing, the finished character stands in
  // (with its own face) and the animated eyes are skipped so the two faces never stack.
  const [bodyMissing, setBodyMissing] = useState(false);
  return (
    <span className={`arca-pet arca-pet--${size}`} data-mood={mood} data-character={swatch.id} aria-hidden="true">
      <span className="arca-pet-morph" ref={motion}><span className="arca-pet-art">
        {tables ? <>
          <svg className="arca-pet-defs" width="0" height="0" focusable="false">
            <filter id={filterId} colorInterpolationFilters="sRGB">
              <feColorMatrix type="matrix" values={LUMINANCE} />
              <feComponentTransfer>
                <feFuncR type="table" tableValues={tables.r} />
                <feFuncG type="table" tableValues={tables.g} />
                <feFuncB type="table" tableValues={tables.b} />
              </feComponentTransfer>
            </filter>
          </svg>
          <Layer src={characterBody} fallback={character} filter={`url(#${filterId})`} onFallback={() => setBodyMissing(true)} />
          {!typing && !bodyMissing && <Layer src={characterFace} />}
        </> : typing ? <Layer src={characterBody} fallback={character} onFallback={() => setBodyMissing(true)} /> : <Layer src={character} />}
        {typing && !bodyMissing && <><span className="typing-eye typing-eye--left" /><span className="typing-eye typing-eye--right" /></>}
      </span></span>
    </span>
  );
}
