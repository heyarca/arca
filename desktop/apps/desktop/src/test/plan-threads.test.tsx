import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatSelection, ChatThread, ThreadAction } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
const thread = (id: string, title: string, extra: Partial<ChatThread> = {}): ChatThread => ({
  id, title, createdAt: at, updatedAt: at,
  messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }], ...extra,
});

async function sidebar() {
  return within(await screen.findByRole("region", { name: labels.recentChats }));
}

describe("plan mode", () => {
  it("sends plan turns from the toggle and ⇧Tab, and runs a proposed plan in default mode", async () => {
    const sends: (ChatSelection | undefined)[] = [];
    let current = thread("p", "Refactor", { interactionMode: "default" });
    const data = fixtureData({
      listChatThreads: async () => [current],
      readChatThread: async () => current,
      sendChatMessage: async (_id, text, onDelta, selection) => {
        sends.push(selection);
        if (selection?.interactionMode === "plan") {
          current = { ...current, interactionMode: "plan", plan: { id: "plan-1", runId: "r1", markdown: "# Plan\n1. Split the module" } };
        } else if (selection?.sourcePlanId) {
          current = { ...current, interactionMode: "default", plan: null };
        }
        onDelta("ok");
        return { id: `reply-${sends.length}`, role: "assistant", markdown: text, createdAt: at };
      },
    });
    render(<App data={data} />);
    fireEvent.click(await (await sidebar()).findByRole("button", { name: "Refactor" }));
    await screen.findByText("Body of Refactor");
    const toggle = screen.getByRole("button", { name: labels.planMode });
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    const field = screen.getByRole("textbox", { name: labels.talkToArca });
    fireEvent.keyDown(field, { key: "Tab", shiftKey: true });
    expect(toggle.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText(labels.planModeOn)).toBeTruthy();
    fireEvent.input(field, { target: { value: "Plan the refactor" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    await waitFor(() => expect(sends.at(-1)?.interactionMode).toBe("plan"));
    const card = within(await screen.findByRole("region", { name: labels.planCardTitle }));
    expect(card.getByText("Split the module")).toBeTruthy();
    fireEvent.click(card.getByRole("button", { name: labels.planRun }));
    await waitFor(() => expect(sends.at(-1)).toMatchObject({ interactionMode: "default", sourcePlanId: "plan-1" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: labels.planCardTitle })).toBeNull());
    expect(screen.getByRole("button", { name: labels.planMode }).getAttribute("aria-pressed")).toBe("false");
  });

  it("puts the plan in the composer to edit and keeps plan mode on", async () => {
    const current = thread("p", "Refactor", { interactionMode: "plan", plan: { id: "plan-1", markdown: "1. Split the module" } });
    render(<App data={fixtureData({ listChatThreads: async () => [current], readChatThread: async () => current })} />);
    fireEvent.click(await (await sidebar()).findByRole("button", { name: "Refactor" }));
    const card = within(await screen.findByRole("region", { name: labels.planCardTitle }));
    expect(screen.getByRole("button", { name: labels.planMode }).getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(card.getByRole("button", { name: labels.planEdit }));
    await waitFor(() => expect((screen.getByRole("textbox", { name: labels.talkToArca }) as HTMLTextAreaElement).value).toBe("1. Split the module"));
    expect(screen.getByRole("button", { name: labels.planMode }).getAttribute("aria-pressed")).toBe("true");
  });
});

describe("thread management", () => {
  function setup() {
    let threads = [thread("a", "Release notes"), thread("b", "Weekend plan"), thread("c", "Design review")];
    let archived: ChatThread[] = [];
    const manageChatThread = vi.fn(async (id: string, action: ThreadAction) => {
      const row = [...threads, ...archived].find((t) => t.id === id)!;
      if (action.action === "rename") threads = threads.map((t) => t.id === id ? { ...t, title: action.title } : t);
      if (action.action === "pin" || action.action === "unpin") threads = threads.map((t) => t.id === id ? { ...t, pinned: action.action === "pin" } : t);
      if (action.action === "archive") { threads = threads.filter((t) => t.id !== id); archived = [{ ...row, archived: true }, ...archived]; }
      if (action.action === "unarchive") { archived = archived.filter((t) => t.id !== id); threads = [...threads, { ...row, archived: false }]; }
    });
    const deleteChatThread = vi.fn(async (id: string) => { threads = threads.filter((t) => t.id !== id); });
    const searchChatThreads = vi.fn(async (query: string) => query.includes("rollout") ? [{ threadId: "c", snippet: "…the rollout checklist…" }] : []);
    render(<App data={fixtureData({
      listChatThreads: async () => threads,
      listArchivedChatThreads: async () => archived,
      manageChatThread, deleteChatThread, searchChatThreads,
    })} />);
    return { manageChatThread, deleteChatThread, searchChatThreads };
  }
  const titles = (list: Awaited<ReturnType<typeof sidebar>>) =>
    list.getAllByRole("button").filter((b) => b.classList.contains("thread-row")).map((b) => b.getAttribute("aria-label"));

  it("renames by double-click, pins to the top and reorders ⌘1", async () => {
    const { manageChatThread } = setup();
    const list = await sidebar();
    const row = await list.findByRole("button", { name: "Weekend plan" });
    fireEvent.doubleClick(row.querySelector(".thread-title")!);
    const field = list.getByRole("textbox", { name: labels.threadRenameLabel });
    fireEvent.change(field, { target: { value: "  Weekend trip  " } });
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(manageChatThread).toHaveBeenCalledWith("b", { action: "rename", title: "Weekend trip" }));
    fireEvent.contextMenu(await list.findByRole("button", { name: "Design review" }), { clientX: 20, clientY: 20 });
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadPin }));
    await waitFor(() => expect(manageChatThread).toHaveBeenCalledWith("c", { action: "pin" }));
    await waitFor(() => expect(titles(list)[0]).toBe("Design review"));
    expect(within(list.getByRole("region", { name: labels.pinnedThread })).getByText("Design review")).toBeTruthy();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(await screen.findByText("Body of Design review")).toBeTruthy();
    fireEvent.contextMenu(list.getByRole("button", { name: "Design review" }));
    expect(screen.getByRole("menuitem", { name: labels.threadUnpin })).toBeTruthy();
  });

  it("archives into the Archived section, restores, and deletes only after confirming", async () => {
    const { manageChatThread, deleteChatThread } = setup();
    const list = await sidebar();
    fireEvent.contextMenu(await list.findByRole("button", { name: "Release notes" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadArchive }));
    await waitFor(() => expect(manageChatThread).toHaveBeenCalledWith("a", { action: "archive" }));
    await waitFor(() => expect(list.queryByRole("button", { name: "Release notes" })).toBeNull());
    fireEvent.click(list.getByRole("button", { name: labels.archivedChats }));
    const archive = within(list.getByRole("region", { name: labels.archivedChats }));
    fireEvent.contextMenu(await archive.findByRole("button", { name: "Release notes" }));
    expect(screen.queryByRole("menuitem", { name: labels.threadArchive })).toBeNull();
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadUnarchive }));
    await waitFor(() => expect(manageChatThread).toHaveBeenCalledWith("a", { action: "unarchive" }));
    await waitFor(() => expect(archive.getByText(labels.archivedEmpty)).toBeTruthy());

    fireEvent.contextMenu(list.getByRole("button", { name: "Weekend plan" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadDelete }));
    const confirm = within(list.getByRole("alertdialog", { name: labels.threadDelete }));
    fireEvent.click(confirm.getByRole("button", { name: labels.cancel }));
    expect(deleteChatThread).not.toHaveBeenCalled();
    fireEvent.contextMenu(list.getByRole("button", { name: "Weekend plan" }));
    fireEvent.click(screen.getByRole("menuitem", { name: labels.threadDelete }));
    fireEvent.click(within(list.getByRole("alertdialog")).getByRole("button", { name: labels.threadDelete }));
    await waitFor(() => expect(deleteChatThread).toHaveBeenCalledWith("b"));
    await waitFor(() => expect(list.queryByRole("button", { name: "Weekend plan" })).toBeNull());
  });

  it("⌘F opens search, which matches message text through the engine and shows the snippet", async () => {
    const { searchChatThreads } = setup();
    const list = await sidebar();
    await list.findByRole("button", { name: "Design review" });
    fireEvent.keyDown(window, { key: "f", metaKey: true });
    const box = list.getByRole("searchbox");
    expect(document.activeElement).toBe(box);
    fireEvent.change(box, { target: { value: "rollout" } });
    await waitFor(() => expect(searchChatThreads).toHaveBeenCalledWith("rollout"));
    await waitFor(() => expect(titles(list)).toEqual(["Design review"]));
    expect(list.getByText("…the rollout checklist…")).toBeTruthy();
    // One character stays a title-only filter and never asks the engine.
    searchChatThreads.mockClear();
    fireEvent.change(box, { target: { value: "w" } });
    await act(() => new Promise((resolve) => setTimeout(resolve, 300)));
    expect(searchChatThreads).not.toHaveBeenCalled();
    expect(titles(list)).toEqual(["Weekend plan", "Design review"]);
  });
});
