// Which models the composer picker shows by default. The engine reports every model it knows, often
// twice (a "· Subscription" and an "· API" route) and across old generations; the picker keeps the
// calm, current set and leaves the rest behind "Show all models" and search.
const SUBSCRIPTION = /\s*·\s*(구독|subscription)\s*$/i;
const API = /\s*·\s*API\s*$/i;

export type Route = "subscription" | "metered";
/** How a model is paid for: its own "· Subscription" / "· API" marker first, else the provider's. Null when unknown. */
export function routeOf(name: string, providerSubscription?: boolean): Route | null {
  if (SUBSCRIPTION.test(name)) return "subscription";
  if (API.test(name)) return "metered";
  return providerSubscription === true ? "subscription" : providerSubscription === false ? "metered" : null;
}
/** Eligibility for automatic selection. The harness verifies subscription auth at dispatch. */
export const canSelectAutomatically = (name: string, providerSubscription?: boolean) =>
  providerSubscription !== false && !API.test(name);

/** The model's name without the route marker. */
export const baseName = (name: string) => name.replace(SUBSCRIPTION, "").replace(API, "");

const NUMBER = /\d+(?:\.\d+)*/;
const versionOf = (name: string) => baseName(name).match(NUMBER)?.[0].split(".").map(Number);
const lineOf = (name: string) => baseName(name).replace(NUMBER, " ").toLowerCase().split(/[^\p{L}]+/u).filter(Boolean);
// Models that share a brand word ("GPT Sol", "GPT Astra") ship as one lineup, so only its newest
// version counts as current; independently named models ("Opus", "Fable") each keep their own newest.
const familyOf = (name: string) => { const words = lineOf(name); return words.length > 1 ? words[0]! : words.join(" "); };
const compare = (a: number[], b: number[]) => {
  for (let i = 0; i < Math.max(a.length, b.length); i++) if (a[i] !== b[i]) return (a[i] ?? 0) - (b[i] ?? 0);
  return 0;
};

/** One provider's models for the default list: current generation only, and a model's subscription route wins over its API route. */
export function currentModels<M extends { id: string; name: string }>(models: M[], providerSubscription?: boolean, keepId?: string): M[] {
  const key = (m: M) => baseName(m.name).toLowerCase().replace(/\s+/g, " ").trim();
  const subscribed = new Set(models.filter(m => routeOf(m.name, providerSubscription) === "subscription").map(key));
  const unique = models.filter(m => m.id === keepId || !subscribed.has(key(m)) || routeOf(m.name, providerSubscription) === "subscription");
  const newest = new Map<string, number[]>();
  for (const m of unique) {
    const version = versionOf(m.name), family = familyOf(m.name);
    if (version && (!newest.has(family) || compare(version, newest.get(family)!) > 0)) newest.set(family, version);
  }
  return unique.filter(m => {
    const version = versionOf(m.name);
    return m.id === keepId || !version || compare(version, newest.get(familyOf(m.name))!) === 0;
  });
}
