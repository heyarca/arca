import { useEffect, useState } from "react";
import { ArcaAvatar } from "../arcaWear";
import { BADGES, GLASSES, HATS, HELD } from "../arcaWearArt";
import { Icon } from "../Icon";
import { TrainerCard } from "./TrainerCard";
import type { CardFace } from "./TrainerCard";
import type { SkillEntry } from "../../data/contract";
import { BUILDING_LIMIT, SKILL_LIMIT, useTrainerNotes, useWardrobe } from "../../data/wardrobe";
import type { Wardrobe } from "../../data/wardrobe";
import { useAppearance } from "../../design/appearance";
import { SWATCHES } from "../../design/chatColor";
import { useCopy } from "../../strings/connectCopy";
import type { CopyKey } from "../../strings/connectCopy";
import { useLanguage } from "../../strings/language";

const LABELS: Record<string, CopyKey> = {
  none: "none", beanie: "hatBeanie", cap: "hatCap", crown: "hatCrown", party: "hatParty", bow: "hatBow",
  round: "glassesRound", shades: "glassesShades", goggles: "glassesGoggles",
  coffee: "heldCoffee", book: "heldBook", flower: "heldFlower", capsule: "heldCapsule",
  sky: "badgeSky", meadow: "badgeMeadow", dusk: "badgeDusk", city: "badgeCity", spark: "badgeSpark",
};

/** My side: the trainer card as others will see it, and the wardrobe and card details that change it. Saved on this Mac only. */
export function WardrobePane({ stats, skills, onBack }: { stats: { level: number; streak: number } | null; skills: SkillEntry[] | null; onBack?: () => void }) {
  const copy = useCopy();
  const { lang } = useLanguage();
  const { characterId, setCharacterId } = useAppearance();
  const [wear, setWear] = useWardrobe();
  const [notes, setNotes] = useTrainerNotes();
  // The text field edits freely; the saved copy trims and clamps, so typing a space never fights the input.
  const [building, setBuilding] = useState(notes.building);
  useEffect(() => { setBuilding(notes.building); }, [notes.building]);
  const labelOf = new Map((skills ?? []).map((skill) => [skill.id, lang === "ko" ? skill.nameKo : skill.nameEn]));
  const set = <K extends keyof Wardrobe>(key: K, value: Wardrobe[K]) => setWear({ ...wear, [key]: value });
  const face: CardFace = { name: copy("me"), color: characterId, wear, level: stats?.level ?? null, streak: stats?.streak ?? null, skills: notes.skills.flatMap((id) => labelOf.get(id) ?? []), building: notes.building || null };
  const group = <K extends keyof Wardrobe>(key: K, title: CopyKey, ids: readonly Wardrobe[K][]) => (
    <fieldset className="wardrobe-group">
      <legend>{copy(title)}</legend>
      <div className="wardrobe-options" role="radiogroup" aria-label={copy(title)}>
        {ids.map((id) => {
          const preview: Wardrobe = key === "badge" ? { hat: "none", glasses: "none", held: "none", badge: id as Wardrobe["badge"] }
            : { hat: "none", glasses: "none", held: "none", badge: "none", [key]: id } as Wardrobe;
          return <button key={id} type="button" role="radio" aria-checked={wear[key] === id} className="wardrobe-option" data-on={wear[key] === id || undefined}
            onClick={() => set(key, id)}>
            {id === "none" ? <span className="wardrobe-none" aria-hidden="true"><Icon name="close" /></span> : <ArcaAvatar wear={preview} colorId={characterId} px={46} />}
            <span>{copy(LABELS[id as string]!)}</span>
          </button>;
        })}
      </div>
    </fieldset>
  );
  return (
    <div className="wardrobe">
      <div className="wardrobe-preview">
        {onBack && <button type="button" className="cm-pill wardrobe-back" onClick={onBack}><Icon name="back" /><span>{copy("back")}</span></button>}
        <TrainerCard face={face} heading={copy("myCard")} />
      </div>
      <div className="wardrobe-controls">
        <h2>{copy("wardrobe")}</h2>
        <p className="wardrobe-saved">{copy("wardrobeSaved")}</p>
        <fieldset className="wardrobe-group">
          <legend>{copy("color")}</legend>
          <div className="wardrobe-swatches" role="radiogroup" aria-label={copy("color")}>
            {SWATCHES.map((swatch) => <button key={swatch.id} type="button" role="radio" aria-checked={characterId === swatch.id} aria-label={swatch.id}
              className="wardrobe-swatch" data-on={characterId === swatch.id || undefined} style={{ background: swatch.hex }} onClick={() => setCharacterId(swatch.id)} />)}
          </div>
        </fieldset>
        {group("hat", "hat", HATS)}
        {group("glasses", "glasses", GLASSES)}
        {group("held", "held", HELD)}
        {group("badge", "badge", BADGES)}
        <section className="wardrobe-group" aria-label={copy("cardDetails")}>
          <h3>{copy("cardDetails")}</h3>
          <p className="wardrobe-saved">{copy("cardDetailsHint")}</p>
          <label className="wardrobe-field"><span>{copy("workingOnLabel")}</span>
            <input value={building} maxLength={BUILDING_LIMIT} placeholder={copy("workingOnPlaceholder", { count: BUILDING_LIMIT })}
              onChange={(event) => setBuilding(event.target.value)} onBlur={() => setNotes({ ...notes, building })} />
          </label>
          <fieldset className="wardrobe-group wardrobe-skills">
            <legend>{copy("pickSkills", { count: SKILL_LIMIT })}</legend>
            {labelOf.size === 0 ? <p className="wardrobe-saved">{copy("noSkillCatalog")}</p>
              : <div className="wardrobe-chips">{[...labelOf].map(([id, name]) => {
                const on = notes.skills.includes(id);
                return <button key={id} type="button" aria-pressed={on} className="wardrobe-chip" data-on={on || undefined}
                  disabled={!on && notes.skills.length >= SKILL_LIMIT}
                  onClick={() => setNotes({ ...notes, skills: on ? notes.skills.filter((skill) => skill !== id) : [...notes.skills, id] })}>{name}</button>;
              })}</div>}
          </fieldset>
        </section>
      </div>
    </div>
  );
}
