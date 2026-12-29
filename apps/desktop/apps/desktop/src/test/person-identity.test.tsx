import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { MemoryWiki } from "../screens/MemoryWiki";
import { LanguageProvider } from "../strings/language";
import type { MemoryData, MemoryEntryRow } from "../data/memory";
import { fixtureData } from "./fixtures";

const person = (id: string, name: string): MemoryEntryRow => ({
  id, name, kind: "person", lastAt: null, role: null, org: null,
});
const remy = person("remy", "Remy Cole");
const alias = person("alias", "Remy");
const jordan = person("jordan", "Jordan");

function wiki(review: NonNullable<MemoryData["reviewPerson"]>, joined = () => false, onRead = () => {}) {
  const data = fixtureData({
    memorySequence: async () => Number(joined()),
    memoryIndex: async () => ({
      ownerId: "owner", entries: joined() ? [remy, jordan] : [remy, alias, jordan], promises: [], decisions: [],
    }),
    memoryEntity: async (id) => ({
      entity: id === jordan.id ? jordan : remy, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [],
    }),
    personIdentity: async (id) => {
      onRead();
      return { suggestion: id === remy.id && !joined() ? alias : null, aliases: [], undo: joined() ? 1 : null };
    },
    reviewPerson: review,
  });
  const { container } = render(<LanguageProvider><MemoryWiki data={data} initialPersonId={remy.id} /></LanguageProvider>);
  return within(container.querySelector(".memory-list")! as HTMLElement);
}

it("refreshes the sidebar and picker immediately after joining and undoing", async () => {
  let joined = false;
  const sidebar = wiki(async (id, review) => {
    joined = review.action === "join";
    return { id };
  }, () => joined);
  fireEvent.click(await screen.findByRole("button", { name: "Same person" }));
  const undo = await screen.findByRole("button", { name: "Undo join" });
  await vi.waitFor(() => expect(sidebar.queryByRole("button", { name: /^Remy$/ })).toBeNull(), { timeout: 700 });
  fireEvent.click(screen.getByRole("button", { name: "Pick someone to join" }));
  expect(within(screen.getByRole("combobox")).queryByRole("option", { name: /^Remy$/ })).toBeNull();
  fireEvent.click(undo);
  await sidebar.findByRole("button", { name: /^Remy$/ }, { timeout: 700 });
  fireEvent.click(screen.getByRole("button", { name: "Pick someone to join" }));
  expect(within(screen.getByRole("combobox")).getByRole("option", { name: /^Remy$/ })).toBeTruthy();
});

it("does not navigate after a join finishes on a page the user left", async () => {
  let complete!: (result: { id: string }) => void;
  const sidebar = wiki(() => new Promise((resolve) => { complete = resolve; }));
  fireEvent.click(await screen.findByRole("button", { name: "Same person" }));
  fireEvent.click(sidebar.getByRole("button", { name: "Jordan" }));
  await screen.findByRole("heading", { name: "Jordan" });
  await act(async () => complete({ id: remy.id }));
  expect(screen.getByRole("heading", { name: "Jordan" })).toBeTruthy();
});

it("explains that a more recent join must be undone first", async () => {
  wiki(async () => { throw { code: "personUndoNewerFirst" }; }, () => true);
  fireEvent.click(await screen.findByRole("button", { name: "Undo join" }));
  expect((await screen.findByRole("alert")).textContent).toBe("Undo the more recent join first.");
});

it("coalesces two undo activations before the first render", async () => {
  let complete!: (result: { id: string }) => void;
  const review = vi.fn(() => new Promise<{ id: string }>((resolve) => { complete = resolve; }));
  wiki(review, () => true);
  const undo = await screen.findByRole("button", { name: "Undo join" });
  act(() => {
    undo.click();
    undo.click();
  });
  expect(review).toHaveBeenCalledTimes(1);
  await act(async () => complete({ id: remy.id }));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("does not reload person identity on unchanged three-second polls", async () => {
  vi.useFakeTimers();
  try {
    const read = vi.fn();
    let joined = false;
    wiki(async (id) => ({ id }), () => joined, read);
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(read).toHaveBeenCalledTimes(1);
    await act(() => vi.advanceTimersByTimeAsync(6000));
    expect(read).toHaveBeenCalledTimes(1);
    joined = true;
    await act(() => vi.advanceTimersByTimeAsync(3000));
    expect(read).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("button", { name: "Undo join" })).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});
