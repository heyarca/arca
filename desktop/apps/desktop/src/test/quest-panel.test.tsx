import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { App } from "../App";
import type { ChatProvider, ChatThread, DesktopData } from "../data/contract";
import { nativeHarnessData, type RunListItem, type RunState } from "../data/harness";
import type { MemoryIndex, MemoryPromise } from "../data/memory";
import labels from "../strings/en.json";
import { fixtureData } from "./fixtures";

const at = "2026-12-01T08:00:00Z";
const empty: MemoryIndex = { ownerId: "me", entries: [], decisions: [], promises: [] };
const promise = (id: string, action: string, extra: Partial<MemoryPromise> = {}): MemoryPromise => ({
  id, action, promisorId: "me", beneficiaryId: "colleague", projectIds: [], status: "open",
  dueAt: null, dueLocalDate: null, dueTimezone: null, source: null, ...extra,
});

function run(runId: string, state: RunState, title: string): RunListItem {
  return { title, run: { runId, state, projectId: "project", threadId: null, createdAt: at, updatedAt: at, lastEventSequence: 0 } };
}

function thread(id: string, status: string): ChatThread {
  return { id, status, title: id, createdAt: at, updatedAt: at, messages: [] };
}

function show(index: MemoryIndex, runs: RunListItem[] = [], extra: Partial<DesktopData> = {}) {
  const data = fixtureData({
    memoryIndex: async () => index,
    memorySearch: async () => ({ claims: [] }),
    memoryEntity: async () => ({ entity: { id: "colleague", kind: "person", name: "Colleague" },
      facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
    ...extra,
  });
  render(<App data={data} harness={{ ...nativeHarnessData, listRuns: async () => runs }} />);
  return within(screen.getByRole("region", { name: labels.quests }));
}

describe("Quests", () => {
  it("sorts open owner promises by deadline, keeps runs visible, and opens a promise in Memory", async () => {
    const panel = show({ ...empty, promises: [
      promise("upcoming", "Send the agenda", { dueAt: Date.now() + 3600000 }),
      promise("late", "Receive the estimates", { promisorId: "colleague", beneficiaryId: "me", dueAt: Date.now() - 3600000 }),
      promise("old", "Close the earlier invoice", { dueAt: Date.now() - 7200000 }),
      promise("other", "An unrelated promise", { promisorId: "another" }),
      promise("done", "A completed promise", { status: "done" }),
      promise("later", "Book the room"),
      promise("noDate", "Share the notes"),
    ] }, [run("approval", "awaitingApproval", "Approve the push")]);

    await panel.findByText("Close the earlier invoice");
    expect(panel.getAllByRole("listitem").map(row => row.querySelector(".quest-item-title")?.textContent))
      .toEqual(["Close the earlier invoice", "Receive the estimates", "Send the agenda", "Book the room", "Approve the push"]);
    expect(panel.getAllByText(labels.memoryOverdue)).toHaveLength(2);
    fireEvent.click(panel.getByRole("button", { name: labels.questAll }));
    expect(await screen.findByRole("heading", { name: labels.questAll })).toBeTruthy();
    const all = within(await screen.findByRole("list", { name: labels.memoryOpenPromises }));
    expect(all.getAllByRole("button").map(row => row.querySelector(".swift-caption-label")?.textContent))
      .toEqual(["Close the earlier invoice", "Receive the estimates", "Send the agenda", "Book the room", "Share the notes"]);
    expect(await screen.findByRole("button", { name: /Approve the push/ })).toBeTruthy();
    fireEvent.click(all.getByRole("button", { name: /Receive the estimates/ }));
    expect(await screen.findByRole("heading", { name: "Receive the estimates" })).toBeTruthy();
  });

  it("renders an inert sample for empty Memory and hides missing usage", async () => {
    const panel = show(empty);
    expect(await panel.findByText(labels.sampleTag)).toBeTruthy();
    expect(panel.getByText("Send Hana the price list").closest("[inert]")).toBeTruthy();
    expect(panel.queryByText(labels.questTodayEmpty)).toBeNull();
    expect(panel.queryByRole("heading", { name: labels.questUsage })).toBeNull();
    fireEvent.click(panel.getByRole("button", { name: labels.questAll }));
    expect(await screen.findByRole("heading", { name: labels.questAll })).toBeTruthy();
    expect(await screen.findByText(labels.sampleTag)).toBeTruthy();
  });

  it("keeps Today empty when Memory has data but no open owner promises", async () => {
    const panel = show({ ...empty, memoryCount: 1 });
    expect(await panel.findByText(labels.questTodayEmpty)).toBeTruthy();
    expect(panel.queryByText(labels.sampleTag)).toBeNull();
  });

  it("uses engine turn states and shows remaining quota only for signed-in providers", async () => {
    const provider: ChatProvider = { id: "codex", name: "Codex", available: true, authStatus: "authenticated",
      models: [], accessModes: [], usageWindows: [{ id: "five-hour", label: "5-hour window", usedPercent: 27.5 }] };
    const panel = show(empty, [run("run", "running", "Prepare the report")], {
      listChatThreads: async () => ["running", "waiting", "queued", "preparing", "starting", "completed", "streaming"].map(status => thread(status, status)),
      listChatProviders: async () => [provider, { ...provider, id: "signed-out", name: "Signed out", authStatus: "unauthenticated" }],
    });
    for (const title of ["running", "waiting", "queued", "preparing", "starting", "Prepare the report"]) {
      expect(await panel.findByRole("button", { name: new RegExp(title) })).toBeTruthy();
    }
    expect(panel.queryByRole("button", { name: /completed|streaming/ })).toBeNull();
    expect(await panel.findByText("72.5% left")).toBeTruthy();
    expect(panel.queryByText("Signed out")).toBeNull();
  });
});
