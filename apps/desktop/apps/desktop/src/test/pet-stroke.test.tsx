import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { App } from "../App";
import { detectStroke, isTapBurst, trimSamples, type StrokeSample } from "../components/petStroke";
import { catalogs } from "../strings/catalog";
import { fixtureData, startOnAgent } from "./fixtures";

const labels = catalogs.en;
const path = (xs: number[], gap = 80): StrokeSample[] => xs.map((x, i) => ({ x, y: 0, t: i * gap }));

describe("detectStroke", () => {
  it("reads a back-and-forth rub as a stroke", () => {
    const reading = detectStroke(path([0, 20, 40, 10, -10, 20, 45]), { minTravel: 10 });
    expect(reading).toEqual({ turns: 2, stroking: true });
  });

  it("needs two direction changes: one swipe or a single reversal is not petting", () => {
    expect(detectStroke(path([0, 20, 40, 60]), { minTravel: 10 }).stroking).toBe(false);
    expect(detectStroke(path([0, 30, 60, 20]), { minTravel: 10 })).toEqual({ turns: 1, stroking: false });
  });

  it("ignores jitter below the travel threshold", () => {
    expect(detectStroke(path([0, 3, -2, 4, -3, 2, -4]), { minTravel: 10 }).turns).toBe(0);
  });

  it("only counts the last window: a slow wander is not a stroke", () => {
    expect(detectStroke(path([0, 30, 0, 30, 0], 500), { minTravel: 10, windowMs: 1_200 }).stroking).toBe(false);
    expect(detectStroke(path([0, 30, 0, 30, 0], 250), { minTravel: 10, windowMs: 1_200 }).stroking).toBe(true);
  });

  it("works on vertical and empty input", () => {
    expect(detectStroke([], { minTravel: 5 })).toEqual({ turns: 0, stroking: false });
    const up = [0, 20, 0, 20, 0].map((y, i) => ({ x: 0, y, t: i * 100 }));
    expect(detectStroke(up, { minTravel: 10 }).stroking).toBe(true);
  });

  it("trims old samples in place", () => {
    const samples = path([0, 1, 2, 3], 500);
    expect(trimSamples(samples, 1_500, 1_000)).toHaveLength(3);
  });
});

describe("isTapBurst", () => {
  it("is dizzy only for four quick taps", () => {
    expect(isTapBurst([0, 300, 600])).toBe(false);
    expect(isTapBurst([0, 300, 600, 900])).toBe(true);
    expect(isTapBurst([0, 900, 1_800, 2_700])).toBe(false);
  });
});

describe("the hero character", () => {
  beforeEach(startOnAgent);

  it("is petted by a click or a stroke, and only the pencil opens My Arca", async () => {
    render(<App data={fixtureData()} />);
    const pencil = await screen.findByRole("button", { name: labels.characterEditorOpen });
    const pet = document.querySelector<HTMLElement>(".chat-hero .arca-pet")!;
    expect(pet).toBeTruthy();
    expect(pet.closest("button")).toBeNull();
    fireEvent.click(pet);
    fireEvent.pointerDown(pet, { pointerId: 1, isPrimary: true, button: 0, clientX: 10, clientY: 10 });
    fireEvent.pointerUp(pet, { pointerId: 1, isPrimary: true, clientX: 10, clientY: 10 });
    expect(screen.queryByRole("dialog", { name: labels.characterEditor })).toBeNull();
    expect(pencil.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(pencil);
    expect(within(await screen.findByRole("dialog", { name: labels.characterEditor })).getByRole("radiogroup", { name: labels.characterColor })).toBeTruthy();
  });
});
