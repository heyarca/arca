import { useSyncExternalStore } from "react";

// The season around the composer: which one it is (date + hemisphere, or the user's pick), the
// saved on/off + override, and the fixed set of particles that drift down. Nothing here runs a
// timer; the motion itself is CSS (styles/seasonal.css).

export type Season = "spring" | "summer" | "autumn" | "winter";
export type SeasonChoice = "auto" | Season;
export type Hemisphere = "north" | "south";
export type SeasonalPrefs = { on: boolean; choice: SeasonChoice };

export const SEASONS: readonly Season[] = ["spring", "summer", "autumn", "winter"];
export const SEASONAL_KEY = "arcaSeasonal";
export const DEFAULT_SEASONAL: SeasonalPrefs = { on: false, choice: "auto" };
/** The most particles any season draws at once. */
export const MAX_PARTICLES = 20;

// Temperate southern zones; the equatorial ones (Nairobi, Singapore, Quito) have no clear seasons, so they stay "north".
const SOUTH_ZONE = /^(Australia|Antarctica)\/|^Pacific\/(Auckland|Chatham|Fiji|Tongatapu|Apia|Noumea|Norfolk|Rarotonga|Tahiti)$|^America\/(Argentina\/|Buenos_Aires$|Cordoba$|Mendoza$|Santiago$|Punta_Arenas$|Montevideo$|Asuncion$|La_Paz$|Lima$|Sao_Paulo$|Campo_Grande$|Cuiaba$|Bahia$)|^Africa\/(Johannesburg|Maseru|Mbabane|Gaborone|Windhoek|Harare|Maputo|Lusaka)$|^Indian\/(Mauritius|Reunion|Antananarivo)$/;
const SOUTH_REGION = new Set(["AU", "NZ", "ZA", "AR", "CL", "UY", "PY", "BO", "PE", "BR", "ZW", "NA", "BW", "LS", "SZ", "MZ", "ZM", "MG", "MU", "FJ"]);

/** From the time zone first (it follows the person when they travel), then the language's region; north when neither says south. */
export function hemisphereOf(timeZone?: string, language?: string): Hemisphere {
  if (timeZone && SOUTH_ZONE.test(timeZone)) return "south";
  if (timeZone?.includes("/")) return "north";
  try {
    const region = language ? new Intl.Locale(language).maximize().region : undefined;
    if (region && SOUTH_REGION.has(region)) return "south";
  } catch { /* an odd language tag: north */ }
  return "north";
}

export function detectHemisphere(): Hemisphere {
  let zone: string | undefined;
  try { zone = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch { /* default */ }
  return hemisphereOf(zone, typeof navigator === "undefined" ? undefined : navigator.language);
}

/** Meteorological seasons by the local month: Mar–May spring, Jun–Aug summer, Sep–Nov autumn, Dec–Feb winter; flipped in the south. */
export function seasonFor(date: Date, hemisphere: Hemisphere): Season {
  const north = Math.floor(((date.getMonth() + 10) % 12) / 3);
  return SEASONS[hemisphere === "north" ? north : (north + 2) % 4]!;
}

export function resolveSeason(prefs: SeasonalPrefs, date: Date, hemisphere: Hemisphere): Season {
  return prefs.choice === "auto" ? seasonFor(date, hemisphere) : prefs.choice;
}

/** A stored value read back safely: anything unknown falls back to the default (off, automatic). */
export function readSeasonal(raw: string | null): SeasonalPrefs {
  let value: Record<string, unknown> = {};
  try { const parsed: unknown = JSON.parse(raw ?? "null"); if (parsed && typeof parsed === "object") value = parsed as Record<string, unknown>; } catch { /* defaults */ }
  const choice = value.choice;
  return { on: value.on === true, choice: choice === "spring" || choice === "summer" || choice === "autumn" || choice === "winter" ? choice : "auto" };
}

// One external store, so the Settings switch and every composer on screen change together.
const listeners = new Set<() => void>();
let snapshot = { raw: null as string | null, value: DEFAULT_SEASONAL };

function current(): SeasonalPrefs {
  let raw: string | null = null;
  try { raw = localStorage.getItem(SEASONAL_KEY); } catch { /* private mode: default */ }
  if (raw !== snapshot.raw) snapshot = { raw, value: readSeasonal(raw) };
  return snapshot.value;
}

export function saveSeasonal(next: SeasonalPrefs): void {
  try { localStorage.setItem(SEASONAL_KEY, JSON.stringify(next)); } catch { /* applies until the window closes */ }
  snapshot = { raw: JSON.stringify(next), value: next };
  listeners.forEach(notify => notify());
}

function subscribe(notify: () => void) {
  listeners.add(notify);
  window.addEventListener("storage", notify);
  return () => { listeners.delete(notify); window.removeEventListener("storage", notify); };
}

export function useSeasonal(): { prefs: SeasonalPrefs; setPrefs: (patch: Partial<SeasonalPrefs>) => void } {
  const prefs = useSyncExternalStore(subscribe, current, () => DEFAULT_SEASONAL);
  return { prefs, setPrefs: patch => saveSeasonal({ ...current(), ...patch }) };
}

export type ParticleKind = "flake" | "petal" | "leaf" | "gull" | "glint";
export type Particle = {
  kind: ParticleKind;
  /** Left edge as a percent of the composer's width. */
  x: number;
  /** Seconds per cycle, and a negative start offset so the first paint is already mid-air. */
  dur: number;
  delay: number;
  /** Size in px. */
  size: number;
  /** Sideways travel while falling, px. */
  dx: number;
  /** Peak opacity. */
  o: number;
  /** Which of the season's colors. */
  tone: number;
};

const rand = (i: number, k: number) => { const s = Math.sin(i * 127.1 + k * 311.7) * 43758.5453; return s - Math.floor(s); };
const range = (i: number, k: number, lo: number, hi: number) => lo + rand(i, k) * (hi - lo);

function many(count: number, kind: ParticleKind, spec: { dur: [number, number]; size: [number, number]; dx: [number, number]; o: [number, number]; tones?: number }): Particle[] {
  return Array.from({ length: count }, (_, i) => {
    const dur = range(i, 2, ...spec.dur);
    // Spread across the width with a little jitter, so it never looks like a grid.
    return { kind, x: ((i + 0.2 + rand(i, 1) * 0.6) / count) * 100, dur, delay: -rand(i, 3) * dur, size: range(i, 4, ...spec.size), dx: range(i, 5, ...spec.dx), o: range(i, 6, ...spec.o), tone: Math.floor(rand(i, 7) * (spec.tones ?? 1)) };
  });
}

/** What drifts above the composer: a few, small and slow. Never more than MAX_PARTICLES. */
export function particlesFor(season: Season): Particle[] {
  switch (season) {
    case "winter": return many(8, "flake", { dur: [15, 26], size: [2, 4], dx: [-18, 18], o: [0.45, 0.8] });
    case "spring": return many(4, "petal", { dur: [20, 30], size: [6, 9], dx: [-40, 40], o: [0.5, 0.75], tones: 2 });
    case "autumn": return many(5, "leaf", { dur: [18, 28], size: [10, 14], dx: [-30, 30], o: [0.6, 0.85], tones: 4 });
    case "summer": return [
      { kind: "gull", x: 0, dur: 70, delay: -18, size: 12, dx: 0, o: 0.7, tone: 0 },
      { kind: "glint", x: 22, dur: 7, delay: -2, size: 5, dx: 0, o: 0.9, tone: 0 },
      { kind: "glint", x: 71, dur: 9, delay: -6, size: 4, dx: 0, o: 0.9, tone: 0 },
    ];
  }
}
