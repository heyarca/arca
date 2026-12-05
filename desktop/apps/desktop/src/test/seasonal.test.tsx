import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Composer } from "../components/Composer";
import { SeasonalSection } from "../components/settings/SeasonalSection";
import { hemisphereOf, MAX_PARTICLES, particlesFor, readSeasonal, resolveSeason, SEASONAL_KEY, SEASONS, seasonFor } from "../data/season";
import { LanguageProvider } from "../strings/language";

const on = { on: true, choice: "auto" } as const;

describe("season by date and hemisphere", () => {
  it("maps months to seasons in the north and flips them in the south", () => {
    const at = (m: number, d = 15) => new Date(2026, m, d);
    expect(SEASONS.map((_, i) => seasonFor(at(i * 3 + 2), "north"))).toEqual(["spring", "summer", "autumn", "winter"]);
    expect([0, 1, 2, 4, 5, 7, 8, 10, 11].map(m => seasonFor(at(m), "north"))).toEqual(["winter", "winter", "spring", "spring", "summer", "summer", "autumn", "autumn", "winter"]);
    expect([0, 3, 6, 9].map(m => seasonFor(at(m), "south"))).toEqual(["summer", "autumn", "winter", "spring"]);
    expect(seasonFor(new Date(2026, 11, 1), "north")).toBe("winter");
    expect(seasonFor(new Date(2026, 1, 28), "north")).toBe("winter");
    expect(seasonFor(new Date(2026, 2, 1), "north")).toBe("spring");
  });

  it("reads the hemisphere from the time zone, then the language region, and defaults north", () => {
    expect(hemisphereOf("Australia/Sydney", "en-US")).toBe("south");
    expect(hemisphereOf("America/Sao_Paulo")).toBe("south");
    expect(hemisphereOf("Pacific/Auckland")).toBe("south");
    expect(hemisphereOf("Asia/Seoul", "en-AU")).toBe("north");
    expect(hemisphereOf("America/New_York")).toBe("north");
    expect(hemisphereOf(undefined, "en-AU")).toBe("south");
    expect(hemisphereOf(undefined, "ko-KR")).toBe("north");
    expect(hemisphereOf(undefined, undefined)).toBe("north");
  });

  it("lets the override win over the date", () => {
    const july = new Date(2026, 6, 4);
    expect(resolveSeason(on, july, "north")).toBe("summer");
    expect(resolveSeason({ on: true, choice: "winter" }, july, "north")).toBe("winter");
  });

  it("keeps every season to 20 particles or fewer", () => {
    for (const season of SEASONS) expect(particlesFor(season).length).toBeLessThanOrEqual(MAX_PARTICLES);
  });

  it("falls back to on + automatic for anything unreadable", () => {
    expect(readSeasonal(null)).toEqual(on);
    expect(readSeasonal("{nope")).toEqual(on);
    expect(readSeasonal('{"on":false,"choice":"autumn"}')).toEqual({ on: false, choice: "autumn" });
    expect(readSeasonal('{"choice":"monsoon"}')).toEqual(on);
  });
});

function composer() {
  return render(<LanguageProvider><Composer onSend={() => {}} /></LanguageProvider>);
}
const edge = (c: HTMLElement) => c.querySelector(".composer > .seasonal");

describe("the seasonal edge on the composer", () => {
  it("draws the edge and particles by default, as decoration that cannot take a click", () => {
    vi.useFakeTimers({ toFake: ["Date"], now: new Date(2026, 11, 4) });
    vi.spyOn(Intl, "DateTimeFormat").mockImplementation(() => ({ resolvedOptions: () => ({ timeZone: "Asia/Seoul" }) }) as Intl.DateTimeFormat);
    const { container } = composer();
    const el = edge(container)!;
    expect(el.getAttribute("data-season")).toBe("winter");
    expect(el.getAttribute("aria-hidden")).toBe("true");
    expect(el.getAttribute("data-motion")).toBe("on");
    expect(el.querySelectorAll(".seasonal-sky > i").length).toBeGreaterThan(0);
    expect(el.querySelector(".seasonal-rim")).not.toBeNull();
  });

  it("follows the override", () => {
    localStorage.setItem(SEASONAL_KEY, JSON.stringify({ on: true, choice: "autumn" }));
    const { container } = composer();
    expect(edge(container)!.getAttribute("data-season")).toBe("autumn");
    expect(edge(container)!.querySelectorAll(".sx-leaf").length).toBeGreaterThan(0);
  });

  it("draws nothing when switched off", () => {
    localStorage.setItem(SEASONAL_KEY, JSON.stringify({ on: false, choice: "auto" }));
    const { container } = composer();
    expect(edge(container)).toBeNull();
  });

  it("keeps only the still edge, no particles, under Reduce motion", () => {
    document.documentElement.dataset.motion = "reduced";
    try {
      const { container } = composer();
      const el = edge(container)!;
      expect(el.getAttribute("data-motion")).toBe("still");
      expect(el.querySelector(".seasonal-rim")).not.toBeNull();
      expect(el.querySelectorAll(".seasonal-sky > i")).toHaveLength(0);
    } finally { delete document.documentElement.dataset.motion; }
  });

  it("pauses its animation while the window is hidden", () => {
    const { container } = composer();
    const el = edge(container)!;
    expect(el.getAttribute("data-paused")).toBe("false");
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    try {
      act(() => { document.dispatchEvent(new Event("visibilitychange")); });
      expect(el.getAttribute("data-paused")).toBe("true");
    } finally { Reflect.deleteProperty(document, "hidden"); }
  });
});

describe("Settings: seasonal effects", () => {
  it("saves the switch and the season, and the composer follows at once", () => {
    const { container } = render(<LanguageProvider><SeasonalSection /><Composer onSend={() => {}} /></LanguageProvider>);
    const toggle = screen.getByRole("switch", { name: "Seasonal effects" });
    expect((toggle as HTMLInputElement).checked).toBe(true);
    fireEvent.change(screen.getByRole("combobox", { name: "Season" }), { target: { value: "spring" } });
    expect(edge(container)!.getAttribute("data-season")).toBe("spring");
    expect(JSON.parse(localStorage.getItem(SEASONAL_KEY)!)).toEqual({ on: true, choice: "spring" });
    fireEvent.click(toggle);
    expect(edge(container)).toBeNull();
    expect(JSON.parse(localStorage.getItem(SEASONAL_KEY)!)).toEqual({ on: false, choice: "spring" });
    expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "Season" }).disabled).toBe(true);
  });

  it("is still off after a reload, and speaks Korean 해요체", () => {
    localStorage.setItem(SEASONAL_KEY, JSON.stringify({ on: false, choice: "winter" }));
    localStorage.setItem("appLanguage", "ko");
    render(<LanguageProvider><SeasonalSection /></LanguageProvider>);
    expect((screen.getByRole("switch", { name: "계절 효과" }) as HTMLInputElement).checked).toBe(false);
    expect(screen.getByText(/나타나요/)).toBeTruthy();
    expect(screen.getByRole<HTMLSelectElement>("combobox", { name: "계절" }).value).toBe("winter");
    expect([...screen.getByRole("combobox", { name: "계절" }).querySelectorAll("option")].map(o => o.textContent)).toEqual(["자동", "봄", "여름", "가을", "겨울"]);
  });
});
