import { useId } from "react";
import { useAppearance } from "../design/appearance";
import { bubbleFor, DEFAULT_COLOR_ID, SWATCHES } from "../design/chatColor";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import "../styles/swift-color.css";

// Chat color and character color: two independent picks over the same 18 swatches. The preview
// reads the same tokens the chat paints (--userBubble / --userInk) and the saved character color,
// so what you see here is what the app draws. Used in Settings and in the hero character popover.
export function ChatColorSection({ compact = false }: { compact?: boolean }) {
  const { t } = useLanguage();
  const { colorId, setColorId, characterId, setCharacterId } = useAppearance();
  return (
    <section className="swift-profile-section color-section" data-compact={compact || undefined}>
      {!compact && <h2 className="swift-profile-section-header">{t("chatColor")}</h2>}
      <div className="color-preview" aria-hidden="true">
        <ArcaPet size={compact ? "card" : "avatar"} />
        <div className="color-preview-bubbles">
          <p className="color-preview-bubble">{t("chatColorPreviewAgent")}</p>
          <p className="color-preview-bubble" data-mine="">{t("chatColorPreviewMine")}</p>
        </div>
      </div>
      <SwatchRow name="chat-color" label={t("chatColor")} picked={colorId} onPick={setColorId} showLabel={compact} />
      <SwatchRow name="character-color" label={t("characterColor")} picked={characterId} onPick={setCharacterId} character showLabel />
    </section>
  );
}

function SwatchRow({ name, label, picked, onPick, character = false, showLabel }: {
  name: string; label: string; picked: string; onPick: (id: string) => void; character?: boolean; showLabel: boolean;
}) {
  const { t } = useLanguage();
  const group = `${name}-${useId()}`;
  return (
    <div className="color-row">
      {showLabel && <h3 className="color-row-label">{label}</h3>}
      <div role="radiogroup" aria-label={label} className="color-swatches">
        {SWATCHES.map((swatch) => {
          const isPicked = swatch.id === picked;
          const swatchLabel = t(`chatColor.${swatch.id}` as StringKey);
          const isDefault = swatch.id === DEFAULT_COLOR_ID;
          return (
            <label key={swatch.id} className="color-swatch" title={swatchLabel}>
              <input type="radio" name={group} className="visually-hidden" value={swatch.id}
                checked={isPicked} aria-label={swatchLabel} onChange={() => onPick(swatch.id)} />
              <span className="color-swatch-dot" data-picked={isPicked || undefined} data-character={character || undefined}
                style={isDefault || character ? undefined : { background: swatch.hex, color: bubbleFor(swatch.hex).fg }}>
                {character ? <ArcaPet size="nav" colorId={swatch.id} />
                  : isDefault ? <ArcaPet size="nav" colorId={DEFAULT_COLOR_ID} />
                    : isPicked ? <span className="color-swatch-check" /> : null}
              </span>
            </label>
          );
        })}
      </div>
    </div>
  );
}
