import { useAppearance } from "../design/appearance";
import { bubbleFor, SWATCHES } from "../design/chatColor";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import "../styles/swift-color.css";

// Settings > Chat color. The preview bubbles read the same --userBubble / --userInk tokens the
// chat does, so what you see here is what the thread paints.
export function ChatColorSection() {
  const { t } = useLanguage();
  const { colorId, setColorId } = useAppearance();
  return (
    <section className="swift-profile-section">
      <h2 className="swift-profile-section-header">{t("chatColor")}</h2>
      <div className="color-preview" aria-hidden="true">
        <p className="color-preview-bubble">{t("chatColorPreviewAgent")}</p>
        <p className="color-preview-bubble" data-mine="">{t("chatColorPreviewMine")}</p>
      </div>
      <div role="radiogroup" aria-label={t("chatColor")} className="color-swatches">
        {SWATCHES.map((swatch) => {
          const picked = swatch.id === colorId;
          const label = t(`chatColor.${swatch.id}` as StringKey);
          return (
            <label key={swatch.id} className="color-swatch" title={label}>
              <input type="radio" name="chat-color" className="visually-hidden" value={swatch.id}
                checked={picked} aria-label={label} onChange={() => setColorId(swatch.id)} />
              <span className="color-swatch-dot" data-picked={picked || undefined}
                style={swatch.id === "arca" ? undefined : { background: swatch.hex, color: bubbleFor(swatch.hex).fg }}>
                {swatch.id === "arca" ? <ArcaPet size="nav" /> : picked ? <span className="color-swatch-check" /> : null}
              </span>
            </label>
          );
        })}
      </div>
    </section>
  );
}
