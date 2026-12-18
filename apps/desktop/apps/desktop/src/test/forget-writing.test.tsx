import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { MemoryClaim, MemoryIndex, MemoryPage } from "../data/memory";
import { MemoryWiki } from "../screens/MemoryWiki";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = 1_765_000_000_000;

/** Quotes the person saved with Remember in one synthetic thread: their own words
 * (Writings) and one saved from an assistant reply (Saved highlights). The store
 * forgets like the daemon does. */
function store() {
  const writing = (id: string, value: string, revision: number): MemoryClaim => ({
    id, subjectId: "me", slotKey: `me\u001fnote\u001f${id}`, predicate: "note", value, objectEntityId: null,
    validFrom: at, validTo: null, provenance: "user", superseded: false, revision, why: null, decidedBy: null,
    evidence: [{ eventId: `e-${id}`, channel: "t3", occurredAt: at, threadId: "t3-chat", title: "Pilot planning",
      quote: value, before: "", after: "" }],
  });
  const rows = [writing("c1", "Hana Kim prefers evening calls", 2), writing("c2", "Ship the pilot on Friday", 3)];
  const highlights = [writing("c3", "Arca suggested this wording", 3)];
  let seq = 4;
  const forgetOne = (group: MemoryClaim[], claimId: string, expectedRevision: number) => {
    const row = group.find((r) => r.id === claimId);
    if (!row) throw new Error("no such saved quote");
    if (row.revision !== expectedRevision) throw new Error("version conflict");
    group.splice(group.indexOf(row), 1);
    seq += 1;
    return { forgotten: true as const, revision: seq };
  };
  return {
    rows,
    highlights,
    forgetWriting: vi.fn(async (claimId: string, expectedRevision: number) =>
      forgetOne(rows.some((r) => r.id === claimId) ? rows : highlights, claimId, expectedRevision)),
    data: (overrides: object = {}) => fixtureData({
      memorySequence: async () => seq,
      memoryIndex: async (): Promise<MemoryIndex> => ({ ownerId: "me", entries: [], promises: [], decisions: [] }),
      memoryEntity: async (id: string): Promise<MemoryPage> =>
        ({ entity: { id, kind: "person", name: "Me" }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
      memorySearch: async () => ({ claims: [...rows, ...highlights] }),
      memoryWritings: async () => ({ writings: rows, highlights }),
      forgetWriting: undefined,
      ...overrides,
    }),
  };
}

async function openWriting(name: string) {
  fireEvent.click(await screen.findByRole("tab", { name: labels.memoryWritings }));
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(name) }));
  return await within(screen.getByRole("article")).findByText(name);
}

describe("forgetting one saved quote in Memory", () => {
  it("asks what will be forgotten, and cancel writes nothing", async () => {
    const s = store();
    render(<MemoryWiki data={s.data({ forgetWriting: s.forgetWriting })} />);
    await openWriting("Hana Kim prefers evening calls");
    const page = screen.getByRole("article");
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    expect(within(page).getByText(labels.memoryForgetQuestion)).toBeTruthy();
    fireEvent.click(within(page).getByRole("button", { name: labels.cancel }));
    expect(s.forgetWriting).not.toHaveBeenCalled();
    expect(within(page).getByText("Hana Kim prefers evening calls")).toBeTruthy();
  });

  it("forgets after confirm, keeps the other quote, and the forgotten one leaves Memory on refresh", async () => {
    const s = store();
    render(<MemoryWiki data={s.data({ forgetWriting: s.forgetWriting })} />);
    await openWriting("Hana Kim prefers evening calls");
    const page = screen.getByRole("article");
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    expect(s.forgetWriting).toHaveBeenCalledWith("c1", 2);
    expect((await within(page).findByRole("status")).textContent).toBe(labels.memoryForgotten);
    // The next writings refresh (poll) no longer lists the forgotten quote; the second one stays.
    await waitFor(() => expect(screen.queryByRole("button", { name: /Hana Kim prefers evening calls/ })).toBeNull(), { timeout: 5000 });
    expect(screen.getByRole("button", { name: /Ship the pilot on Friday/ })).toBeTruthy();
  });

  it("shows an assistant quote under Saved highlights, separate from Writings, and forgets it", async () => {
    const s = store();
    render(<MemoryWiki data={s.data({ forgetWriting: s.forgetWriting })} />);
    fireEvent.click(await screen.findByRole("tab", { name: labels.memoryWritings }));
    const highlightRow = await screen.findByRole("button", { name: /Arca suggested this wording/ });
    // The saved highlight has its own group; the owner-authored rows never duplicate it.
    const group = highlightRow.closest("section")!;
    expect(within(group).getByText(labels.memorySavedHighlights)).toBeTruthy();
    expect(within(group).getAllByRole("button").map((b) => b.querySelector(".memory-row-title")?.textContent))
      .toEqual(["Arca suggested this wording"]);
    fireEvent.click(highlightRow);
    const page = screen.getByRole("article");
    expect(await within(page).findByText(labels.memorySavedHighlights)).toBeTruthy();
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    expect(s.forgetWriting).toHaveBeenCalledWith("c3", 3);
    expect((await within(page).findByRole("status")).textContent).toBe(labels.memoryForgotten);
    await waitFor(() => expect(screen.queryByRole("button", { name: /Arca suggested this wording/ })).toBeNull(), { timeout: 5000 });
    // The person's own words keep their group untouched.
    expect(screen.getByRole("button", { name: /Hana Kim prefers evening calls/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /Ship the pilot on Friday/ })).toBeTruthy();
  });

  it("offers Forget again when the quote left Memory but its mirror cleanup failed, and rescans the notes", async () => {
    const s = store();
    let cleaned = false;
    const forgetWriting = vi.fn(async (claimId: string, expectedRevision: number) => {
      if (s.rows.some((r) => r.id === claimId)) s.forgetWriting(claimId, expectedRevision);
      if (!cleaned) { cleaned = true; throw new Error("could not remove the mirror"); }
      return { forgotten: true as const, revision: 9 };
    });
    const snapshot = vi.fn(async () => ({ vault: null, detected: [], notes: [], truncated: false }));
    const notes = { snapshot, connect: snapshot, disconnect: snapshot, search: async () => [], read: async () => { throw new Error("unused"); } };
    render(<MemoryWiki data={s.data({ forgetWriting, notes })} />);
    await openWriting("Hana Kim prefers evening calls");
    const page = screen.getByRole("article");
    await waitFor(() => expect(snapshot).toHaveBeenCalledTimes(1));
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    expect((await within(page).findByRole("alert")).textContent).toBe(labels.memoryForgetCleanupFailed);
    expect(snapshot).toHaveBeenCalledTimes(2);
    // The writings poll has dropped the quote; the page and its Forget stay for the retry.
    await waitFor(() => expect(screen.queryByRole("button", { name: /Hana Kim prefers evening calls/ })).toBeNull(), { timeout: 5000 });
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    expect((await within(page).findByRole("status")).textContent).toBe(labels.memoryForgotten);
    expect(forgetWriting).toHaveBeenNthCalledWith(2, "c1", 2);
    expect(snapshot).toHaveBeenCalledTimes(3);
  });

  it("reports a failed write and keeps the row when the forget is refused", async () => {
    const s = store();
    const refused = vi.fn(async () => Promise.reject(new Error("version conflict")));
    render(<MemoryWiki data={s.data({ forgetWriting: refused })} />);
    await openWriting("Hana Kim prefers evening calls");
    const page = screen.getByRole("article");
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    fireEvent.click(within(page).getByRole("button", { name: labels.memoryForget }));
    expect((await within(page).findByRole("alert")).textContent).toBe(labels.memoryForgetFailed);
    expect(refused).toHaveBeenCalledWith("c1", 2);
    expect(screen.getByRole("button", { name: /Hana Kim prefers evening calls/ })).toBeTruthy();
  });
});
