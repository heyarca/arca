import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import type { ChatThread, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
const threads: ChatThread[] = [
  { id: "one", title: "First", createdAt: at, updatedAt: at, messages: [{ id: "m1", role: "assistant", markdown: "Keep the release notes short", createdAt: at }] },
  { id: "two", title: "Second", createdAt: at, updatedAt: at, messages: [{ id: "m2", role: "assistant", markdown: "Second body", createdAt: at }] },
];
const providers = [
  { id: "claude", name: "Claude", models: [{ id: "fable-5.2", name: "Fable 5.2", reasoningLevels: ["low", "medium", "high", "max"], speeds: ["standard", "fast"], accessModes: ["full"] },
    { id: "opus-5.5", name: "Opus 5.5", reasoningLevels: ["high"] }] },
  { id: "codex", name: "Codex", models: [{ id: "gpt-6.2-sol", name: "GPT-6.2 Sol" }] },
  { id: "signed-out", name: "Gemini", signedIn: false, models: [{ id: "g", name: "Gemini" }] },
];
const withProviders = (extra: Partial<DesktopData> = {}) => ({ ...fixtureData({ listChatThreads: async () => threads, ...extra }), listChatProviders: async () => providers }) as DesktopData;

function selectText(text: string) {
  const host = [...document.querySelectorAll("[data-message-id]")].find((element) => element.textContent?.includes(text))!;
  const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  let node = walker.nextNode();
  while (node && !node.textContent?.includes(text)) node = walker.nextNode();
  if (!node) throw new Error(`no text node for ${text}`);
  const range = document.createRange();
  range.setStart(node, 5);
  range.setEnd(node, 12);
  const selection = document.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  fireEvent.mouseUp(document);
}

describe("composer controls", () => {
  it("shows an honest empty state when no providers are signed in", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: `${labels.modelPicker}: ${labels.modelPickerNone}` }));
    expect(within(screen.getByRole("dialog", { name: labels.modelPicker })).getByText(labels.modelPickerEmpty)).toBeTruthy();
  });

  it("lists signed-in providers, picks with ⌘N while open, and keeps the choice per thread", async () => {
    render(<App data={withProviders()} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    const button = await screen.findByRole("button", { name: `${labels.modelPicker}: Fable 5.2 ${labels.modelReasoningMedium}` });
    fireEvent.click(button);
    const picker = within(screen.getByRole("dialog", { name: labels.modelPicker }));
    expect(picker.queryByRole("button", { name: "Gemini" })).toBeNull();
    fireEvent.click(picker.getByRole("button", { name: "Codex" }));
    expect(picker.getByText("GPT-6.2 Sol")).toBeTruthy();
    fireEvent.click(picker.getByRole("button", { name: "Claude" }));
    // ⌘2 picks the second model while the picker is open, not the second thread.
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: labels.modelPicker })).toBeNull());
    expect(screen.getByText("Keep the release notes short")).toBeTruthy();
    expect(screen.getByRole("button", { name: `${labels.modelPicker}: Opus 5.5 ${labels.modelReasoningHigh}` })).toBeTruthy();
    // Closed, ⌘2 switches threads again; the other thread keeps its own default.
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(await screen.findByText("Second body")).toBeTruthy();
    expect(screen.getByRole("button", { name: `${labels.modelPicker}: Fable 5.2 ${labels.modelReasoningMedium}` })).toBeTruthy();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(await screen.findByRole("button", { name: `${labels.modelPicker}: Opus 5.5 ${labels.modelReasoningHigh}` })).toBeTruthy();
  });

  it("opens the plus menu and says attachments are not connected yet", async () => {
    render(<App data={fixtureData()} />);
    fireEvent.click(await screen.findByRole("button", { name: labels.attachMenu }));
    const menu = within(screen.getByRole("menu", { name: labels.attachMenu }));
    expect(menu.getByText(labels.attachUnavailable)).toBeTruthy();
    expect((menu.getByRole("menuitem") as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows Remember, Taste and Execute for a selection in a message and reports a missing handler as a failure", async () => {
    render(<App data={fixtureData({ listChatThreads: async () => threads })} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    await act(async () => selectText("Keep the release notes short"));
    const bar = within(await screen.findByRole("toolbar"));
    expect(bar.getAllByRole("button").map((b) => b.textContent)).toEqual(["📌Remember", "✨Taste", "⚡Execute"]);
    fireEvent.click(bar.getByRole("button", { name: /Remember/ }));
    expect((await screen.findByRole("alert")).textContent).toBe(labels.highlightFailed.replace("{action}", "Remember"));
  });

  it("sends the highlight through dispatchGesture when the engine provides it", async () => {
    const sent: unknown[] = [];
    const data = { ...fixtureData({ listChatThreads: async () => threads }),
      dispatchGesture: async (request: unknown) => { sent.push(request); return { gestureId: "g", acceptedSeq: 1, status: "accepted" }; } } as DesktopData;
    render(<App data={data} />);
    fireEvent.click(await screen.findByRole("button", { name: "First" }));
    await screen.findByText("Keep the release notes short");
    await act(async () => selectText("Keep the release notes short"));
    fireEvent.click(within(await screen.findByRole("toolbar")).getByRole("button", { name: /Execute/ }));
    expect((await screen.findByRole("status")).textContent).toBe(labels.highlightSaved.replace("{action}", "Execute"));
    expect(sent).toMatchObject([{ kind: "highlight", action: "execute", target: { threadId: "one", messageId: "m1", quote: "the rel" } }]);
  });
});
