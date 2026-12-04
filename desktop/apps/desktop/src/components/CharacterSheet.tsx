import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import { cleanName, DEFAULT_CHARACTER_NAME, MAX_NAME_LENGTH, useCharacterName, useCharacterWalk } from "../design/characterPrefs";
import { SEASONS, useSeasonal } from "../data/season";
import type { SeasonChoice } from "../data/season";
import { useLanguage } from "../strings/language";
import { useSeasonalCopy } from "../strings/seasonalCopy";
import { ChatColorSection } from "./ChatColorSection";
import { Icon } from "./Icon";
import "../styles/settings-admin.css";

/** The name field: saved when you leave it or press Enter, so typing never repaints the header. */
function NameField() {
  const { t } = useLanguage();
  const { name, setName } = useCharacterName();
  const [draft, setDraft] = useState(name);
  useEffect(() => setDraft(name), [name]);
  const commit = () => { setName(draft); setDraft(cleanName(draft)); };
  return <label className="sa-row character-name">
    <span>{t("characterName")}</span>
    <input type="text" value={draft} maxLength={MAX_NAME_LENGTH} placeholder={DEFAULT_CHARACTER_NAME} aria-label={t("characterName")} autoComplete="off" spellCheck={false}
      onChange={event => setDraft(event.currentTarget.value)} onBlur={commit}
      onKeyDown={event => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); commit(); } }} />
  </label>;
}

/** The same switch and season pick as Settings → Appearance, on the same store. */
function SeasonRows() {
  const copy = useSeasonalCopy();
  const { prefs, setPrefs } = useSeasonal();
  return <>
    <label className="sa-row"><span>{copy("effects")}</span>
      <input type="checkbox" role="switch" aria-label={copy("effects")} checked={prefs.on} onChange={event => setPrefs({ on: event.currentTarget.checked })} /></label>
    <label className="sa-row"><span>{copy("season")}</span>
      <select aria-label={copy("season")} value={prefs.choice} disabled={!prefs.on} onChange={event => setPrefs({ choice: event.currentTarget.value as SeasonChoice })}>
        {(["auto", ...SEASONS] as const).map(id => <option key={id} value={id}>{copy(id)}</option>)}
      </select></label>
  </>;
}

function WalkRow() {
  const { t } = useLanguage();
  const { walk, setWalk } = useCharacterWalk();
  return <label className="sa-row"><span>{t("characterWalk")}<small>{t("characterWalkNote")}</small></span>
    <input type="checkbox" role="switch" aria-label={t("characterWalk")} checked={walk} onChange={event => setWalk(event.currentTarget.checked)} /></label>;
}

/** "My Arca": a small sheet fixed under whatever opened it (the hero character or the walking one). */
export function CharacterPopover({ anchor, onClose }: { anchor: RefObject<HTMLElement | null>; onClose: () => void }) {
  const { t } = useLanguage();
  const panel = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ top: number; left: number } | null>(null);
  // Fixed under the anchor, so a scrolling welcome area never clips it.
  useLayoutEffect(() => {
    const measure = () => {
      const box = anchor.current?.getBoundingClientRect();
      if (!box) return;
      // Below the anchor when it fits; otherwise slide up over it, staying on screen.
      const height = panel.current?.offsetHeight ?? 0;
      const half = Math.min(440, window.innerWidth - 48) / 2;
      setPlace({ top: Math.max(16, Math.min(box.bottom + 8, window.innerHeight - height - 16)),
        left: Math.max(half + 24, Math.min(box.left + box.width / 2, window.innerWidth - half - 24)) });
    };
    measure();
    const frame = requestAnimationFrame(measure);
    window.addEventListener("resize", measure);
    return () => { cancelAnimationFrame(frame); window.removeEventListener("resize", measure); };
  }, [anchor]);
  useEffect(() => {
    panel.current?.querySelector<HTMLInputElement>("input:checked")?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.preventDefault();
      onClose();
    }
    function onPointer(event: PointerEvent) {
      const target = event.target as Node;
      if (!panel.current?.contains(target) && !anchor.current?.contains(target)) onClose();
    }
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointer);
    return () => { window.removeEventListener("keydown", onKey); window.removeEventListener("pointerdown", onPointer); };
  }, [anchor, onClose]);
  return <div ref={panel} className="character-popover" role="dialog" aria-label={t("characterEditor")}
    style={place ? { top: place.top, left: place.left, maxHeight: "calc(100vh - 32px)" } : undefined}>
    <header className="character-popover-header">
      <h2>{t("characterEditor")}</h2>
      <button type="button" className="icon-button subtle" aria-label={t("closeSheet")} onClick={onClose}><Icon name="close" /></button>
    </header>
    <NameField />
    <ChatColorSection compact />
    <div className="character-popover-switches"><SeasonRows /><WalkRow /></div>
  </div>;
}
