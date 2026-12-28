import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ChatColorSection } from "../components/ChatColorSection";
import { AppearanceProvider } from "../design/appearance";
import { accentTextFor, applyChatColor, bubbleFor, contrast, SWATCHES, swatchById } from "../design/chatColor";
import { LanguageProvider } from "../strings/language";

const root = document.documentElement;
const near = (a: string, b: string, step: number) =>
  [1, 3, 5].every((i) => Math.abs(Number.parseInt(a.slice(i, i + 2), 16) - Number.parseInt(b.slice(i, i + 2), 16)) <= step);

function renderPicker() {
  return render(<LanguageProvider><AppearanceProvider><ChatColorSection /></AppearanceProvider></LanguageProvider>);
}

describe("chat color", () => {
  it("softens the reference orange the way the reference does (#f0923c -> #f3b382)", () => {
    const { bg, fg } = bubbleFor("#f0923c");
    expect(near(bg, "#f3b382", 8)).toBe(true);
    expect(fg).toBe("#101113");
  });

  it("keeps text on the softened bubble at 4.5:1 or better for every swatch", () => {
    for (const swatch of SWATCHES) {
      const { bg, fg } = bubbleFor(swatch.hex);
      expect(contrast(bg, fg), swatch.id).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("keeps small accent text at 4.5:1 or better on both appearances for every swatch", () => {
    for (const swatch of SWATCHES) {
      const { light, dark } = accentTextFor(swatch.hex);
      for (const surface of ["#ffffff", "#f1f2f5", "#e8e9ed"]) expect(contrast(light, surface), `${swatch.id} light`).toBeGreaterThanOrEqual(4.5);
      for (const surface of ["#101113", "#25272d", "#353536"]) expect(contrast(dark, surface), `${swatch.id} dark`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("gives black and brown light ink, and the rest dark ink", () => {
    expect(bubbleFor(swatchById("black").hex).fg).toBe("#f4f5f7");
    expect(bubbleFor(swatchById("brown").hex).fg).toBe("#f4f5f7");
    expect(bubbleFor(swatchById("blue").hex).fg).toBe("#101113");
  });

  it("has 18 swatches in reference order, Arca first; unknown ids fall back to Arca", () => {
    expect(SWATCHES).toHaveLength(18);
    expect(SWATCHES.map(({ id }) => id).slice(0, 4)).toEqual(["arca", "cream", "sky", "slate"]);
    expect(swatchById("nope").id).toBe("arca");
  });

  it("writes tokens for a picked color and leaves the deep-orange defaults for Arca", () => {
    applyChatColor("pink");
    expect(root.style.getPropertyValue("--accent")).toBe("#ed77ac");
    expect(root.style.getPropertyValue("--userBubble")).toBe(bubbleFor("#ed77ac").bg);
    expect(root.dataset.chatColor).toBe("pink");
    expect(root.dataset.chatInk).toBe("dark");
    applyChatColor("black");
    expect(root.dataset.chatInk).toBe("light");
    applyChatColor("arca");
    expect(root.dataset.chatInk).toBeUndefined();
    expect(root.style.getPropertyValue("--userBubble")).toBe("");
    expect(root.dataset.chatColor).toBeUndefined();
  });

  it("updates Arca's body and ambient color independently of the chat bubble", () => {
    const { container } = renderPicker();
    const bubble = root.style.getPropertyValue("--userBubble");
    const character = within(screen.getByRole("radiogroup", { name: "Character color" }));
    for (const label of ["Blue", "Pink"]) {
      fireEvent.click(character.getByRole("radio", { name: label }));
      const swatch = swatchById(label.toLowerCase());
      expect(container.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe(swatch.id);
      expect(root.style.getPropertyValue("--character-glow")).toBe(swatch.hex);
      expect(root.style.getPropertyValue("--userBubble")).toBe(bubble);
    }
  });

  it("picks a swatch in Settings, repaints the root, and remembers it across a remount", () => {
    const first = renderPicker();
    fireEvent.click(within(screen.getByRole("radiogroup", { name: "Chat color" })).getByRole("radio", { name: "Blue" }));
    expect(root.dataset.chatColor).toBe("blue");
    expect(root.style.getPropertyValue("--userBubble")).toBe(bubbleFor("#4a8af7").bg);
    first.unmount();
    expect(root.style.getPropertyValue("--userBubble")).toBe("");
    renderPicker();
    expect((within(screen.getByRole("radiogroup", { name: "Chat color" })).getByRole("radio", { name: "Blue" }) as HTMLInputElement).checked).toBe(true);
    expect(root.dataset.chatColor).toBe("blue");
  });
});
