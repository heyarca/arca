import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { App } from "../App";
import { SEASONAL_KEY } from "../data/season";
import { CHARACTER_NAME_KEY, cleanName } from "../design/characterPrefs";
import { catalogs } from "../strings/catalog";
import { fixtureData, startOnAgent } from "./fixtures";
import { selectTrigger } from "./select";

const labels = catalogs.en;

async function openSheet() {
  render(<App data={fixtureData()} />);
  fireEvent.click(await screen.findByRole("button", { name: labels.characterEditorOpen }));
  return within(await screen.findByRole("dialog", { name: labels.characterEditor }));
}

describe("My Arca sheet", () => {
  beforeEach(startOnAgent);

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
    expect((toggle as HTMLInputElement).checked).toBe(false);
    expect(selectTrigger("Season", sheet).disabled).toBe(true);
    fireEvent.click(toggle);
    expect(JSON.parse(localStorage.getItem(SEASONAL_KEY)!).on).toBe(true);
    expect(selectTrigger("Season", sheet).disabled).toBe(false);
    fireEvent.click(toggle);
    expect(JSON.parse(localStorage.getItem(SEASONAL_KEY)!).on).toBe(false);
  });
});
