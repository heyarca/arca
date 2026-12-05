import { createElement } from "react";
import type { ReactNode } from "react";
import { ArcaPet } from "./ArcaPet";
import { BADGE_ART, GLASSES_ART, HAT_ART, HELD_ART, type Shape } from "./arcaWearArt";
import type { Wardrobe } from "../data/wardrobe";
import { swatchById } from "../design/chatColor";
import "../styles/arca-wear.css";

// Arca's wardrobe, drawn as SVG on top of the pet. Shared on purpose: World, Connect and anything
// else that shows a dressed Arca imports this one module (the drawings live in arcaWearArt.ts).
// Accessories sit above the pet and never change it; the pet keeps its own color and motion.

function node(shape: Shape, key: number): ReactNode {
  return createElement(shape.tag, { key, ...shape.attrs }, shape.kids?.map(node));
}

/** The pet's accessories as one 512 x 512 overlay: held item behind the glasses, glasses behind the hat. */
export function WearOverlay({ wear }: { wear: Wardrobe }) {
  const parts = [
    wear.held !== "none" ? HELD_ART[wear.held] : null,
    wear.glasses !== "none" ? GLASSES_ART[wear.glasses] : null,
    wear.hat !== "none" ? HAT_ART[wear.hat] : null,
  ];
  return <svg className="worn-arca-wear" viewBox="0 0 512 512" aria-hidden="true" focusable="false">{parts.map((shapes, index) => shapes && <g key={index}>{shapes.map(node)}</g>)}</svg>;
}

/** The stage behind an avatar: a colored scene, or the plain surface when no badge is chosen. */
export function BadgeScene({ badge }: { badge: Wardrobe["badge"] }) {
  if (badge === "none") return null;
  const scene = BADGE_ART[badge];
  return <svg className="worn-arca-scene" viewBox="0 0 100 100" preserveAspectRatio="xMidYMid slice" aria-hidden="true" focusable="false"
    style={{ background: `linear-gradient(160deg, ${scene.from}, ${scene.to})` }}>{scene.art.map(node)}</svg>;
}

/** A dressed Arca at any square size. `live` lets the pet blink, look around and react; lists keep it still. */
export function WornArca({ wear, colorId, px = 64, live = false, mood }: {
  wear: Wardrobe; colorId?: string; px?: number; live?: boolean; mood?: "idle" | "listening" | "thinking";
}) {
  return (
    <span className="worn-arca" style={{ width: px, height: px }} data-hat={wear.hat} data-glasses={wear.glasses} data-held={wear.held}>
      <ArcaPet size={live ? "card" : "nav"} colorId={colorId} mood={mood} />
      <WearOverlay wear={wear} />
    </span>
  );
}

/** Round avatar: the person's Arca on their background badge, with an optional online dot. */
export function ArcaAvatar({ wear, colorId, px = 44, online, live = false, label }: {
  wear: Wardrobe; colorId?: string; px?: number; online?: boolean; live?: boolean; label?: string;
}) {
  const accent = colorId ? swatchById(colorId).hex : undefined;
  return (
    <span className="arca-avatar" style={{ width: px, height: px, ...(accent ? { "--avatar-accent": accent } : {}) }} role={label ? "img" : undefined} aria-label={label}
      aria-hidden={label ? undefined : true} data-badge={wear.badge}>
      <span className="arca-avatar-disc">
        <BadgeScene badge={wear.badge} />
        <span className="arca-avatar-pet"><WornArca wear={wear} colorId={colorId} px={px * 0.92} live={live} /></span>
      </span>
      {online !== undefined && <span className="arca-avatar-dot" data-online={online || undefined} />}
    </span>
  );
}

/** A person without an Arca: their initial on a quiet disc. */
export function InitialAvatar({ name, px = 44 }: { name: string; px?: number }) {
  return <span className="arca-avatar arca-avatar--initial" style={{ width: px, height: px, fontSize: px * 0.4 }} aria-hidden="true">
    <span className="arca-avatar-disc">{name.trim().slice(0, 1).toUpperCase()}</span></span>;
}
