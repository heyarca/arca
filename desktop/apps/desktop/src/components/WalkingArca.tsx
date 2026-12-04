import { useRef, useState } from "react";
import { useReducedMotion } from "../data/motion";
import { useCharacterWalk } from "../design/characterPrefs";
import { useLanguage } from "../strings/language";
import { ArcaPet } from "./ArcaPet";
import { CharacterPopover } from "./CharacterSheet";
import "../styles/walking-arca.css";

/**
 * A small Arca that strolls along the bottom of the chat, above the composer: walks, pauses,
 * turns around, hops now and then. Pure CSS transform animation, zero height (no layout shift),
 * and only the pet itself takes clicks. Pressing it opens "My Arca". It never appears while a run
 * is going or text is being typed, with Reduce motion, or when switched off in that sheet.
 */
export function WalkingArca({ hidden }: { hidden: boolean }) {
  const { t } = useLanguage();
  const { walk } = useCharacterWalk();
  const reduced = useReducedMotion();
  const [open, setOpen] = useState(false);
  const pet = useRef<HTMLButtonElement>(null);
  if (!walk || reduced || hidden) return null;
  return <div className="walking-arca">
    <div className="walking-arca-track"><span className="walking-arca-x"><span className="walking-arca-flip"><span className="walking-arca-hop">
      <button ref={pet} type="button" className="walking-arca-pet" aria-label={t("characterWalk")} title={t("characterEditorOpen")}
        aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen(!open)}><ArcaPet size="avatar" /></button>
    </span></span></span></div>
    {open && <CharacterPopover anchor={pet} onClose={() => { setOpen(false); pet.current?.focus(); }} />}
  </div>;
}
