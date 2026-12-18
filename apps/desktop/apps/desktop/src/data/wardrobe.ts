import { useSyncExternalStore } from "react";
import { BADGES, GLASSES, HATS, HELD, type BadgeId, type GlassesId, type HatId, type HeldId } from "../components/arcaWearArt";

// Arca's wardrobe and trainer card. Both live only in this app's local storage: nothing here is
// sent anywhere, and the trainer card shows exactly what the person typed or picked (nothing is
// filled in from their chats or meetings). The character color is not stored here; it is the
// existing "character color" setting, so the pet looks the same in Chat, World and Connect.

export type Wardrobe = { hat: HatId; glasses: GlassesId; held: HeldId; badge: BadgeId };
export type TrainerNotes = { building: string; skills: string[] };

export const WARDROBE_KEY = "arcaWardrobe";
export const TRAINER_KEY = "arcaTrainerCard";
export const NO_WEAR: Wardrobe = { hat: "none", glasses: "none", held: "none", badge: "none" };
export const NO_NOTES: TrainerNotes = { building: "", skills: [] };
export const BUILDING_LIMIT = 60;
export const SKILL_LIMIT = 3;

const pick = <T extends string>(all: readonly T[], value: unknown, fallback: T): T =>
  typeof value === "string" && (all as readonly string[]).includes(value) ? (value as T) : fallback;

/** A stored (or received) wardrobe: unknown ids fall back to nothing, never throw. */
export function parseWardrobe(value: unknown): Wardrobe {
  const raw = value && typeof value === "object" ? value as Record<string, unknown> : {};
  return { hat: pick(HATS, raw.hat, "none"), glasses: pick(GLASSES, raw.glasses, "none"), held: pick(HELD, raw.held, "none"), badge: pick(BADGES, raw.badge, "none") };
}

export function parseTrainerNotes(value: unknown): TrainerNotes {
  const raw = value && typeof value === "object" ? value as Record<string, unknown> : {};
  const building = typeof raw.building === "string" ? raw.building.replace(/\s+/g, " ").trim().slice(0, BUILDING_LIMIT) : "";
  const skills = Array.isArray(raw.skills) ? [...new Set(raw.skills.filter((id): id is string => typeof id === "string" && id.length > 0 && id.length <= 80))].slice(0, SKILL_LIMIT) : [];
  return { building, skills };
}

function read<T>(key: string, parse: (value: unknown) => T, fallback: T): T {
  try {
    const stored = localStorage.getItem(key);
    return stored ? parse(JSON.parse(stored)) : fallback;
  } catch { return fallback; }
}

// One snapshot per key, replaced only when the stored text changes (useSyncExternalStore needs a stable value).
const cache = new Map<string, { text: string | null; value: unknown }>();
const listeners = new Set<() => void>();
function snapshot<T>(key: string, parse: (value: unknown) => T, fallback: T): T {
  let text: string | null = null;
  try { text = localStorage.getItem(key); } catch { /* storage is unavailable: keep the default */ }
  const hit = cache.get(key);
  if (hit && hit.text === text) return hit.value as T;
  const value = read(key, parse, fallback);
  cache.set(key, { text, value });
  return value;
}
function write(key: string, value: unknown) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* not saved; the screen still shows the choice until reload */ }
  cache.delete(key);
  listeners.forEach((listener) => listener());
}
function subscribe(listener: () => void) {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => { if (event.key === WARDROBE_KEY || event.key === TRAINER_KEY || event.key === null) { cache.clear(); listener(); } };
  window.addEventListener("storage", onStorage);
  return () => { listeners.delete(listener); window.removeEventListener("storage", onStorage); };
}

export const readWardrobe = () => snapshot(WARDROBE_KEY, parseWardrobe, NO_WEAR);
export const writeWardrobe = (next: Wardrobe) => write(WARDROBE_KEY, parseWardrobe(next));
export const readTrainerNotes = () => snapshot(TRAINER_KEY, parseTrainerNotes, NO_NOTES);
export const writeTrainerNotes = (next: TrainerNotes) => write(TRAINER_KEY, parseTrainerNotes(next));

export function useWardrobe() {
  const wear = useSyncExternalStore(subscribe, readWardrobe);
  return [wear, writeWardrobe] as const;
}
export function useTrainerNotes() {
  const notes = useSyncExternalStore(subscribe, readTrainerNotes);
  return [notes, writeTrainerNotes] as const;
}
