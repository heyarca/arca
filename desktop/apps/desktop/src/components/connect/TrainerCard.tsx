import { useRef } from "react";
import type { PointerEvent } from "react";
import { ArcaAvatar, BadgeScene, WornArca } from "../arcaWear";
import { Icon } from "../Icon";
import type { Wardrobe } from "../../data/wardrobe";
import { swatchById } from "../../design/chatColor";
import { useCopy } from "../../strings/connectCopy";
import "../../styles/connect-messenger.css";

/** What a trainer card shows: only fields a person chose, or counts from their own Mac. */
export type CardFace = {
  name: string;
  role?: string | null;
  color: string;
  wear: Wardrobe;
  level: number | null;
  streak: number | null;
  skills: string[];
  building: string | null;
  online?: boolean;
};

/** The trainer card: their Arca on its own background, level and streak, a few skills, and one line about what they work on. */
export function TrainerCard({ face, onClose, onEdit, heading }: { face: CardFace; onClose?: () => void; onEdit?: () => void; heading?: string }) {
  const copy = useCopy();
  const card = useRef<HTMLElement>(null);
  const accent = swatchById(face.color).hex;
  // A little tilt that follows the pointer, like turning a trading card in your hand. Off under reduced motion.
  function tilt(event: PointerEvent<HTMLElement>) {
    const element = card.current;
    if (!element || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    const box = element.getBoundingClientRect();
    const x = (event.clientX - box.left) / box.width - 0.5;
    const y = (event.clientY - box.top) / box.height - 0.5;
    element.style.setProperty("--tilt-x", `${(-y * 5).toFixed(2)}deg`);
    element.style.setProperty("--tilt-y", `${(x * 6).toFixed(2)}deg`);
    element.style.setProperty("--sheen-x", `${Math.round((x + 0.5) * 100)}%`);
  }
  function rest() { card.current?.style.removeProperty("--tilt-x"); card.current?.style.removeProperty("--tilt-y"); }
  return (
    <article ref={card} className="trainer" style={{ "--card-accent": accent } as React.CSSProperties} onPointerMove={tilt} onPointerLeave={rest}
      aria-label={`${copy("trainerCard")}: ${face.name}`}>
      <header className="trainer-top">
        <span className="trainer-eyebrow">{heading ?? copy("trainerCard")}</span>
        {onClose && <button type="button" className="icon-button subtle" onClick={onClose} aria-label={copy("closeCard")}><Icon name="close" /></button>}
      </header>
      <div className="trainer-stage">
        <BadgeScene badge={face.wear.badge} />
        <WornArca wear={face.wear} colorId={face.color} px={176} live />
      </div>
      <div className="trainer-id">
        <h3>{face.name}</h3>
        {face.role && <p className="trainer-role">{face.role}</p>}
        <ul className="trainer-stats">
          {face.level !== null && <li><b>{copy("levelShort", { level: face.level })}</b></li>}
          {face.streak !== null && face.streak > 0 && <li>{copy("streakDays", { count: face.streak })}</li>}
          {face.online !== undefined && <li data-online={face.online || undefined}>{copy(face.online ? "online" : "offline")}</li>}
        </ul>
      </div>
      <section className="trainer-block" aria-label={copy("skills")}>
        <h4>{copy("skills")}</h4>
        {face.skills.length ? <ul className="trainer-chips">{face.skills.map((skill) => <li key={skill}>{skill}</li>)}</ul> : <p className="trainer-none">{copy("nothingShared")}</p>}
      </section>
      <section className="trainer-block" aria-label={copy("workingOn")}>
        <h4>{copy("workingOn")}</h4>
        {face.building ? <p className="trainer-building">{face.building}</p> : <p className="trainer-none">{copy("nothingShared")}</p>}
      </section>
      {onEdit && <button type="button" className="cm-pill trainer-edit" onClick={onEdit}><Icon name="brush" /><span>{copy("editCard")}</span></button>}
    </article>
  );
}

/** A mini avatar used where a card face is summarized (list rows). */
export function FaceAvatar({ face, px = 44 }: { face: Pick<CardFace, "wear" | "color" | "online">; px?: number }) {
  return <ArcaAvatar wear={face.wear} colorId={face.color} px={px} online={face.online} />;
}
