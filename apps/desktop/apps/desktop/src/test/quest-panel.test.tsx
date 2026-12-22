import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatProvider, ChatThread, DesktopData } from "../data/contract";
import type { MemoryIndex, MemoryPromise } from "../data/memory";
import labels from "../strings/en.json";
import { fixtureData, identity, snapshot, startOnAgent } from "./fixtures";

const at = "2026-12-01T08:00:00Z";
const empty: MemoryIndex = { ownerId: "me", entries: [], decisions: [], promises: [] };
const promise = (id: string, action: string, extra: Partial<MemoryPromise> = {}): MemoryPromise => ({
  id, action, promisorId: "me", beneficiaryId: "colleague", projectIds: [], status: "open",
  dueAt: null, dueLocalDate: null, dueTimezone: null, source: null, ...extra,
});

function thread(id: string, status: string): ChatThread {
  return { id, status, title: id, createdAt: at, updatedAt: at, messages: [] };
}

function show(index: MemoryIndex, extra: Partial<DesktopData> = {}) {
  const data = fixtureData({
    memoryIndex: async () => index,
    memorySearch: async () => ({ claims: [] }),
    memoryEntity: async () => ({ entity: { id: "colleague", kind: "person", name: "Colleague" },
      facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
    ...extra,
  });
  render(<App data={data} />);
  return within(screen.getByRole("region", { name: labels.quests }));
}

const titles = (panel: ReturnType<typeof show>) =>
  panel.getAllByRole("listitem").map(row => row.querySelector(".quest-item-title")?.textContent);

beforeEach(startOnAgent);

describe("Quests", () => {
  it("sorts open owner promises by deadline, shows the rest on request, and opens a promise in the Wiki", async () => {
    const panel = show({ ...empty, promises: [
      promise("upcoming", "Send the agenda", { dueAt: Date.now() + 3600000 }),
      promise("late", "Receive the estimates", { promisorId: "colleague", beneficiaryId: "me", dueAt: Date.now() - 3600000 }),
      promise("old", "Close the earlier invoice", { dueAt: Date.now() - 7200000 }),
      promise("other", "An unrelated promise", { promisorId: "another" }),
      promise("done", "A completed promise", { status: "done" }),
      promise("later", "Book the room"),
      promise("noDate", "Share the notes"),
      promise("sixth", "Water the plants"),
    ] });

    await panel.findByText("Close the earlier invoice");
    const first = ["Close the earlier invoice", "Receive the estimates", "Send the agenda", "Book the room", "Share the notes"];
    expect(titles(panel)).toEqual(first);
    expect(panel.getAllByText(labels.memoryOverdue)).toHaveLength(2);
    fireEvent.click(panel.getByRole("button", { name: labels.memoryShowMore }));
    expect(titles(panel)).toEqual([...first, "Water the plants"]);
    expect(panel.queryByRole("button", { name: labels.memoryShowMore })).toBeNull();
    fireEvent.click(panel.getByRole("button", { name: /Receive the estimates/ }));
    expect(await screen.findByRole("heading", { name: "Receive the estimates" })).toBeTruthy();
  });

  it.each([
    ["signed in as Dana Lee", "Dana Lee", ["Draft the announcement", "Book the demo room"]],
    ["signed out", null, ["Book the demo room"]],
  ])("lists what the person promised in recordings, and nobody else's, when %s", async (_state, name, mine) => {
    const person = (id: string, called: string) => ({ id, name: called, kind: "person" as const, lastAt: null, role: null, org: null });
    // A recording files each promise under whoever made it, never under the owner.
    const said = (by: string, action: string) => promise(by, action, { promisorId: by, beneficiaryId: "participants" });
    show({ ...empty, entries: [person("named", "Dana Lee"), person("self", "Me"), person("other", "Maya")], promises: [
      said("named", "Draft the announcement"), said("self", "Book the demo room"), said("other", "Record the walkthrough"), said("nameless", "Send the mockups"),
    ] }, name ? { signInState: async () => snapshot({ status: "linked", identity: { ...identity, name } }) } : {});

    await screen.findByText(mine[0]!);
    const panel = within(screen.getByRole("region", { name: labels.quests }));
    expect(titles(panel)).toEqual(mine);
    expect(panel.getAllByText(labels.memoryIOwe)).toHaveLength(mine.length);
    fireEvent.click(panel.getByRole("button", { name: /^Book the demo room/ }));
    expect(await within(await screen.findByRole("article")).findByText(labels.memoryIOwe)).toBeTruthy();
  });

  it("closes a checked promise after a few seconds, takes the check back until then, and says when it could not", async () => {
    const complete = vi.fn<(id: string) => Promise<void>>(async () => {});
    const panel = show({ ...empty, promises: [promise("room", "Book the room")] }, { completePromise: complete });
    const check = await panel.findByRole("button", { name: labels.todoCheck.replace("{title}", "Book the room") });
    vi.useFakeTimers();
    fireEvent.click(check);
    expect(check.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(check);
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    expect(complete).not.toHaveBeenCalled();
    fireEvent.click(check);
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    expect(complete.mock.calls).toEqual([["room"]]);
    expect(check.getAttribute("aria-pressed")).toBe("true");

    complete.mockRejectedValueOnce(new Error("busy"));
    fireEvent.click(check);
    fireEvent.click(check);
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    expect(panel.getByRole("alert").textContent).toBe(labels.todoFailed);
    expect(check.getAttribute("aria-pressed")).toBe("false");
  });

  it("writes a waiting check when the panel closes", async () => {
    const complete = vi.fn(async () => {});
    const panel = show({ ...empty, promises: [promise("room", "Book the room")] }, { completePromise: complete });
    fireEvent.click(await panel.findByRole("button", { name: labels.todoCheck.replace("{title}", "Book the room") }));
    fireEvent.click(panel.getByRole("button", { name: labels.questHide }));
    expect(complete).toHaveBeenCalledExactlyOnceWith("room");
  });

  it("says what will appear on a new Mac, without made-up promises, and hides missing usage", async () => {
    const panel = show(empty);
    expect(await panel.findByText(labels.questTodayNew)).toBeTruthy();
    expect(await panel.findByText(labels.questWorkersEmpty)).toBeTruthy();
    expect(panel.queryByRole("listitem")).toBeNull();
    expect(panel.queryByRole("heading", { name: labels.questUsage })).toBeNull();
  });

  it("keeps Today empty when Memory has data but no open owner promises", async () => {
    const panel = show({ ...empty, memoryCount: 1 });
    expect(await panel.findByText(labels.questTodayEmpty)).toBeTruthy();
    expect(panel.queryByText(labels.questTodayNew)).toBeNull();
  });

  it("never claims nothing is due or running when it could not read that", async () => {
    const panel = show(empty, { memoryIndex: async () => { throw new Error("locked"); }, listChatThreads: async () => { throw new Error("engine starting"); } });
    expect(await panel.findByText(labels.memoryUnavailable)).toBeTruthy();
    expect(panel.queryByText(labels.questTodayNew)).toBeNull();
    expect(panel.queryByText(labels.questTodayEmpty)).toBeNull();
    expect(panel.queryByText(labels.questWorkersEmpty)).toBeNull();
  });

  it("uses engine turn states and shows remaining quota only for signed-in providers", async () => {
    const provider: ChatProvider = { id: "codex", name: "Codex", available: true, authStatus: "authenticated",
      models: [], accessModes: [], usageWindows: [{ id: "five-hour", label: "5-hour window", usedPercent: 27.5 }] };
    const panel = show(empty, {
      listChatThreads: async () => ["running", "waiting", "queued", "preparing", "starting", "completed", "streaming"].map(status => thread(status, status)),
      listChatProviders: async () => [provider, { ...provider, id: "signed-out", name: "Signed out", authStatus: "unauthenticated" }],
    });
    for (const title of ["running", "waiting", "queued", "preparing", "starting"]) {
      expect(await panel.findByRole("button", { name: new RegExp(title) })).toBeTruthy();
    }
    expect(panel.queryByRole("button", { name: /completed|streaming/ })).toBeNull();
    expect(await panel.findByText("72.5% left")).toBeTruthy();
    expect(panel.queryByText("Signed out")).toBeNull();
  });
});
