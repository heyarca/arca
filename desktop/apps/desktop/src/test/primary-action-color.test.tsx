import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatColorSection } from "../components/ChatColorSection";
import { Composer } from "../components/Composer";
import { RecordControl } from "../components/RecordControl";
import { AppearanceProvider } from "../design/appearance";
import { applyChatColor, contrast, SWATCHES, swatchById } from "../design/chatColor";
import { CHARACTER_STORAGE_KEY } from "../design/characterColor";
import type { useRecording } from "../data/recording";
import { LanguageProvider } from "../strings/language";
import { readFileSync } from "node:fs";

const sourceStyles = ["../design/tokens.css", "../design/base.css", "../styles/swift-shell.css",
  "../styles/swift-chat.css", "../styles/chat-motion.css", "../styles/thread-list.css", "../styles/first-run.css", "../styles/talk.css", "../styles/quest-panel.css"]
  .map((path) => readFileSync(new URL(path, import.meta.url), "utf8")).join("\n");

const root = document.documentElement;
const token = (name: string) => getComputedStyle(root).getPropertyValue(name).trim();
let styles: HTMLStyleElement;

beforeEach(() => {
  styles = document.createElement("style");
  styles.textContent = sourceStyles;
  document.head.append(styles);
});

afterEach(() => {
  styles.remove();
  applyChatColor(null);
  delete root.dataset.appearance;
});

function controller(phase: "idle" | "recording" = "idle"): ReturnType<typeof useRecording> {
  return {
    state: { phase, elapsedMs: 0, sessionId: null, recoverable: false, generation: 0 },
    issue: null, busy: false, isCurrent: true, start: vi.fn(), pause: vi.fn(), resume: vi.fn(), stop: vi.fn(), stopPrivate: vi.fn(), recover: vi.fn(),
  };
}

function renderControls() {
  return render(<LanguageProvider><AppearanceProvider>
    <ChatColorSection />
    <RecordControl variant="sidebar" controller={controller()} />
    <RecordControl variant="sidebar" controller={controller("recording")} />
    <Composer initialDraft="Synthetic draft" onSend={() => {}} />
    <button type="button" className="changed-action git-primary">Commit changes</button>
    <div className="phone-offer"><button type="button" className="button-pill">Link iPhone</button></div>
    <button type="button" className="composer-talk" data-live="true">Stop talking</button>
    <div className="thread-confirm"><button type="button" className="button danger">Delete chat</button></div>
  </AppearanceProvider></LanguageProvider>);
}

function pickColor(group: "Chat color" | "Character color", name: string) {
  fireEvent.click(within(screen.getByRole("radiogroup", { name: group })).getByRole("radio", { name }));
}

describe("primary action chat color", () => {
  it.each(["light", "dark"])("keeps every exact swatch readable in %s appearance", (appearance) => {
    root.dataset.appearance = appearance;
    for (const swatch of SWATCHES) {
      applyChatColor(swatch.id);
      expect(token("--accent"), swatch.id).toBe(swatch.hex);
      expect(contrast(token("--accent"), token("--onAccent")), swatch.id).toBeGreaterThanOrEqual(4.5);
    }
    applyChatColor("arca");
    expect(root.style.getPropertyValue("--accent")).toBe("");
    expect(root.style.getPropertyValue("--onAccent")).toBe("");
    expect(root.style.getPropertyValue("--onAccentFilter")).toBe("");
  });

  it.each(["light", "dark"])("pairs the Quest count with readable cream and black ink in %s appearance", (appearance) => {
    root.dataset.appearance = appearance;
    render(<span className="quest-count">1</span>);
    const count = screen.getByText("1");
    for (const id of ["cream", "black"]) {
      applyChatColor(id);
      expect(getComputedStyle(count).background).toBe("var(--agent)");
      expect(getComputedStyle(count).color).toBe("var(--onAccent)");
      expect(contrast(token("--accent"), token("--onAccent"))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(["light", "dark"])("updates Record and primary actions live and restores them in %s appearance", (appearance) => {
    localStorage.setItem("arcaAppearance", appearance);
    localStorage.setItem(CHARACTER_STORAGE_KEY, "pine");
    let view = renderControls();
    const record = screen.getByRole("button", { name: "Record" });
    const send = screen.getByRole("button", { name: "Send" });
    const commit = screen.getByRole("button", { name: "Commit changes" });
    const phone = screen.getByRole("button", { name: "Link iPhone" });
    const talk = screen.getByRole("button", { name: "Stop talking" });
    const semanticTokens = ["--rec", "--recording", "--o1", "--ember", "--live"].map(token);

    // jsdom preserves var() references, so check the control rules and root values separately.
    for (const action of [record, send, commit, phone, talk]) {
      expect(getComputedStyle(action).background).toBe("var(--primaryButton)");
      expect(getComputedStyle(action).color).toBe("var(--primaryGlyph)");
    }
    expect(token("--primaryButton")).toBe("var(--accent)");
    expect(token("--primaryGlyph")).toBe("var(--onAccent)");
    expect(token("--agent")).toBe("var(--accent)");

    for (const [name, id, foreground, filter] of [
      ["Cream", "cream", "#101113", "brightness(0)"],
      ["Black", "black", "#f4f5f7", "brightness(0) invert(1)"],
    ] as const) {
      pickColor("Chat color", name);
      expect(token("--accent")).toBe(swatchById(id).hex);
      expect(token("--onAccent")).toBe(foreground);
      expect(token("--onAccentFilter")).toBe(filter);
      const microphone = screen.getByRole("button", { name: "Record" }).querySelector("img")!;
      expect(getComputedStyle(microphone).filter).toBe("var(--onAccentFilter)");
      expect(root.dataset.appearance).toBe(appearance);
      expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("pine");
      expect(["--rec", "--recording", "--o1", "--ember", "--live"].map(token)).toEqual(semanticTokens);
      expect(getComputedStyle(document.querySelector(".recording-dot")!).background).toBe("var(--rec)");
      expect(getComputedStyle(screen.getByRole("button", { name: "Delete chat" })).background).toBe("var(--rec)");
      view.unmount();
      view = renderControls();
      expect(token("--accent")).toBe(swatchById(id).hex);
      expect(token("--onAccent")).toBe(foreground);
      expect((within(screen.getByRole("radiogroup", { name: "Chat color" })).getByRole("radio", { name }) as HTMLInputElement).checked).toBe(true);
      expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("pine");
    }
    pickColor("Character color", "Blue");
    expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("blue");
    expect(token("--accent")).toBe(swatchById("black").hex);
    expect(token("--onAccent")).toBe("#f4f5f7");
    view.unmount();

    renderControls();
    expect(root.dataset.appearance).toBe(appearance);
    expect(token("--accent")).toBe(swatchById("black").hex);
    expect(token("--onAccent")).toBe("#f4f5f7");
    expect((within(screen.getByRole("radiogroup", { name: "Chat color" })).getByRole("radio", { name: "Black" }) as HTMLInputElement).checked).toBe(true);
    expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("blue");
  });
});
