/** The sidebar's places, in order. The first one is what a first launch opens. */
export const PLACES = ["notetaker", "agent"] as const;
export type Place = typeof PLACES[number];

/** Where the person was: the place, the Notetaker's Wiki side, and the chat that was open. */
export type Spot = { place: Place; wiki: boolean; thread: string | null };

const KEY = "arca:lastSpot";
/** Names saved by older versions, and the place that holds their content now. Any other name opens the first place. */
const RENAMED: Record<string, Place> = { library: "notetaker", memory: "notetaker", chat: "agent", insights: "agent", actions: "agent", world: "agent" };

export function readSpot(): Spot {
  let saved: { place?: unknown; wiki?: unknown; thread?: unknown } = {};
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (value && typeof value === "object") saved = value;
  } catch { /* nothing usable saved: a first launch */ }
  const name = typeof saved.place === "string" ? saved.place : "";
  return {
    place: PLACES.find((place) => place === name) ?? (Object.hasOwn(RENAMED, name) ? RENAMED[name]! : PLACES[0]),
    wiki: saved.wiki === true || name === "memory",
    thread: typeof saved.thread === "string" ? saved.thread : null,
  };
}

export function saveSpot(spot: Spot) {
  try { localStorage.setItem(KEY, JSON.stringify(spot)); } catch { /* not remembered: the next launch opens the first place */ }
}
