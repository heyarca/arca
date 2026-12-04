import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { SEASONAL_KEY } from "../data/season";
import { CHARACTER_NAME_KEY, CHARACTER_WALK_KEY, cleanName } from "../design/characterPrefs";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;

async function openSheet() {
  render(<App data={fixtureData()} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.characterEditorOpen }));
  return within(await screen.findByRole("dialog", { name: labels.characterEditor }));
}

describe("My Arca sheet", () => {
  it("trims the name to 24 characters and treats empty as the default", () => {
    expect(cleanName("  Pixel  ")).toBe("Pixel");
    expect(cleanName("x".repeat(40))).toHaveLength(24);
    expect(cleanName("   ")).toBe("");
  });

  it("saves the trimmed name on Enter and an empty name on blur", async () => {
    const sheet = await openSheet();
    const field = sheet.getByRole("textbox", { name: labels.characterName });
    fireEvent.change(field, { target: { value: "  Pixel  " } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(localStorage.getItem(CHARACTER_NAME_KEY)).toBe("Pixel");
    expect((field as HTMLInputElement).value).toBe("Pixel");
    fireEvent.change(field, { target: { value: "" } });
    fireEvent.blur(field);
    expect(localStorage.getItem(CHARACTER_NAME_KEY)).toBe("");
  });

  it("flips the same seasonal preference Settings uses", async () => {
    const sheet = await openSheet();
    const toggle = sheet.getByRole("switch", { name: "Seasonal effects" });
    expect((toggle as HTMLInputElement).checked).toBe(true);
    fireEvent.click(toggle);
    expect(JSON.parse(localStorage.getItem(SEASONAL_KEY)!).on).toBe(false);
    expect(sheet.getByRole("combobox", { name: "Season" }).hasAttribute("disabled")).toBe(true);
    fireEvent.click(toggle);
    expect(JSON.parse(localStorage.getItem(SEASONAL_KEY)!).on).toBe(true);
  });

  it("saves the walking switch", async () => {
    const sheet = await openSheet();
    fireEvent.click(sheet.getByRole("switch", { name: labels.characterWalk }));
    expect(localStorage.getItem(CHARACTER_WALK_KEY)).toBe("off");
  });
});

describe("the walking Arca", () => {
  const reduced = (on: boolean) => vi.spyOn(window, "matchMedia").mockImplementation(query => ({
    matches: on && query.includes("reduce"), media: query, onchange: null, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, dispatchEvent: () => false,
  }) as MediaQueryList);

  it("walks above the composer when motion is allowed, and opens the same sheet when pressed", async () => {
    reduced(false);
    render(<App data={fixtureData()} />);
    const walker = await screen.findByRole("button", { name: labels.characterWalk });
    fireEvent.click(walker);
    expect(await screen.findByRole("dialog", { name: labels.characterEditor })).toBeTruthy();
  });

  it("never appears under Reduce motion", async () => {
    reduced(true);
    render(<App data={fixtureData()} />);
    await screen.findByRole("button", { name: labels.characterEditorOpen });
    expect(document.querySelector(".walking-arca")).toBeNull();
  });

  it("is off when switched off", async () => {
    reduced(false);
    localStorage.setItem(CHARACTER_WALK_KEY, "off");
    render(<App data={fixtureData()} />);
    await screen.findByRole("button", { name: labels.characterEditorOpen });
    expect(document.querySelector(".walking-arca")).toBeNull();
  });
});
