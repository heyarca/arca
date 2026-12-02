import { useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import character from "../assets/character/arca-character.png";
import characterBody from "../assets/character/arca-character-body.png";
import characterFace from "../assets/character/arca-character-face.png";
import { useCharacterId } from "../design/appearance";
import { swatchById } from "../design/chatColor";
import { characterTables, DEFAULT_CHARACTER_ID } from "../design/characterColor";
import { usePetLife } from "./usePetLife";
import "../styles/pet.css";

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
  const [bodyMissing, setBodyMissing] = useState(false);
  const [faceMissing, setFaceMissing] = useState(false);
  const live = size !== "nav" || colorId === undefined;
  const { root, face, reaction, gestures } = usePetLife({ live, idle: mood === "idle", typing });
  return (
    <span ref={root} className={`arca-pet arca-pet--${size}`} data-mood={mood} data-character={swatch.id}
      data-reaction={reaction} aria-hidden="true" {...gestures}>
      <span className="arca-pet-morph" ref={motion}><span className="arca-pet-art">
        {tables && (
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
        )}
        {faceMissing || (!live && !tables && !typing) ? <Layer key="finished" src={character} /> :
          <Layer key="body" src={characterBody} fallback={character} filter={tables ? `url(#${filterId})` : undefined}
            onFallback={() => setBodyMissing(true)} />}
        {typing && !bodyMissing && <><span className="typing-eye typing-eye--left" /><span className="typing-eye typing-eye--right" /></>}
        {!typing && !bodyMissing && !faceMissing && (live || tables) && (
          <span className="arca-pet-look" ref={face}>
            <span className="arca-pet-lids">
              <Layer src={characterFace} onFallback={() => setFaceMissing(true)} />
              {live && <svg className="arca-pet-smile" viewBox="0 0 100 100" focusable="false">
                <path d="M32 53 Q38.5 43 45 53 M61 53 Q67.5 43 74 53" />
              </svg>}
            </span>
          </span>
        )}
        {live && !typing && <>
          <span className="arca-pet-blush" />
          <span className="arca-pet-z" />
        </>}
      </span></span>
    </span>
  );
}
