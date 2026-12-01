import { useId, useMemo } from "react";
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
  const filterId = `arca-tint-${useId().replace(/[^\w-]/g, "")}`;
  const tables = useMemo(() => swatch.id === DEFAULT_CHARACTER_ID ? null : characterTables(swatch.hex), [swatch]);
  return (
    <span className={`arca-pet arca-pet--${size}`} data-mood={mood} data-character={swatch.id} aria-hidden="true">
      <span className="arca-pet-art">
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
          <img src={characterBody} alt="" draggable={false} style={{ filter: `url(#${filterId})` }} />
          {!typing && <img src={characterFace} alt="" draggable={false} />}
        </> : <img src={typing ? characterBody : character} alt="" draggable={false} />}
        {typing && <><span className="typing-eye typing-eye--left" /><span className="typing-eye typing-eye--right" /></>}
      </span>
    </span>
  );
}
