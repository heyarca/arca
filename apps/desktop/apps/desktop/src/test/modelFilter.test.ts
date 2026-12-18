import { describe, expect, it } from "vitest";
import { baseName, currentModels, routeOf } from "../data/modelFilter";

const m = (name: string) => ({ id: name.toLowerCase().replace(/\W+/g, "-"), name });
const codex = ["GPT-6.2-Sol · Subscription", "GPT-6.2-Sol · API", "GPT-6.2-Astra · Subscription", "GPT-6.2-Astra · API", "GPT-6.1 Terra · Subscription",
  "GPT-6.1-Sol · Subscription", "GPT-6.1-Sol · API", "GPT-6-Astra · Subscription", "GPT-6-Astra · API", "GPT-6-Luna · API"].map(m);
const names = (list: { name: string }[]) => list.map(x => x.name);

describe("currentModels", () => {
  it("hides old generations and prefers the subscription route", () => {
    expect(names(currentModels(codex))).toEqual(["GPT-6.2-Sol · Subscription", "GPT-6.2-Astra · Subscription"]);
  });
  it("shows the API route only when the model has no subscription route, and knows Korean markers", () => {
    expect(names(currentModels(["GPT-6.2-Sol · API", "GPT-6.2-Astra · 구독", "GPT-6.2-Astra · API"].map(m))))
      .toEqual(["GPT-6.2-Sol · API", "GPT-6.2-Astra · 구독"]);
  });
  it("keeps each independently named Claude model's newest version", () => {
    const claude = ["Fable 5.2", "Opus 5.5", "Sonnet 5.5", "Haiku 5.5", "Opus 4.1", "Sonnet 4.5"].map(m);
    expect(names(currentModels(claude))).toEqual(["Fable 5.2", "Opus 5.5", "Sonnet 5.5", "Haiku 5.5"]);
  });
  it("leaves unversioned models alone and keeps the selected model even when old", () => {
    expect(names(currentModels(["Auto", "GPT-6.2-Sol", "GPT-6-Astra"].map(m), undefined, "gpt-6-astra"))).toEqual(["Auto", "GPT-6.2-Sol", "GPT-6-Astra"]);
  });
  it("uses the provider's billing when the name carries no marker", () => {
    expect(routeOf("Opus 5.5", true)).toBe("subscription");
    expect(routeOf("Opus 5.5", false)).toBe("metered");
    expect(routeOf("Opus 5.5")).toBeNull();
    expect(baseName("GPT-6.2-Sol · API")).toBe("GPT-6.2-Sol");
  });
});
