import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatThread } from "../data/contract";
import type { MyNote, MyNoteRow, MyNotesData } from "../data/myNotes";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-12-08T09:00:00Z";
// One finished reply with a link and a fenced code block, saved exactly as written.
const reply = ["Launch checklist", "", "Plan: [the brief](https://example.invalid/brief).", "", "```ts", "const ready = true;", "```"].join("\n");

function thread(): ChatThread {
  return { id: "t3-plan", title: "Launch plan", createdAt: at, updatedAt: at, messages: [
    { id: "q1", role: "user", markdown: "Draft the launch checklist.", createdAt: at },
    { id: "a1", role: "assistant", markdown: reply, createdAt: at },
  ] };
}

/** An in-memory My Notes daemon. Synthetic text only. */
function notesApi() {
  const notes = new Map<string, MyNote>();
  const rowOf = (note: MyNote): MyNoteRow => { const row: Partial<MyNote> = { ...note }; delete row.markdown; return row as MyNoteRow; };
  return {
    notes,
    api: {
      list: vi.fn(async () => [...notes.values()].sort((a, b) => b.updatedAt - a.updatedAt).map(rowOf)),
      search: vi.fn(async (q: string) => [...notes.values()].filter((n) => n.markdown.includes(q)).map(rowOf)),
      read: vi.fn(async (id: string) => { const n = notes.get(id); if (!n) throw { code: "notFound", message: "no such note" }; return { ...n }; }),
      save: vi.fn(async (id: string, markdown: string) => {
        const prev = notes.get(id);
        const n: MyNote = { id, markdown, title: markdown.split("\n")[0]!.replace(/^#+\s*/, ""), preview: "", createdAt: prev?.createdAt ?? Date.now(), updatedAt: Date.now(), sorting: prev?.sorting ?? null };
        notes.set(id, n);
        return rowOf(n);
      }),
      settle: vi.fn(async () => ({ sorting: { state: "queued" } as const })),
      remove: vi.fn(async () => {}),
      undoSorting: vi.fn(async () => ({ sorting: { state: "undone" } as const })),
    } satisfies MyNotesData,
  };
}

async function openChat(data: ReturnType<typeof fixtureData>) {
  render(<App data={data} />);
  fireEvent.click(await screen.findByRole("button", { name: "Launch plan" }));
}

describe("saving a finished reply to My Notes", () => {
  it("saves the reply once, verbatim, and opens the note through the My Notes flow", async () => {
    const { api, notes } = notesApi();
    await openChat(fixtureData({ listChatThreads: async () => [thread()], readChatThread: async () => structuredClone(thread()), myNotes: api }));
    const groups = await screen.findAllByRole("group", { name: labels.messageActions });
    // The reply offers Save; the user message offers only Copy.
    expect(groups.map((g) => within(g).queryByRole("button", { name: labels.noteSaveToNotes }) !== null)).toEqual([false, true]);
    fireEvent.click(within(groups[1]!).getByRole("button", { name: labels.noteSaveToNotes }));
    await waitFor(() => expect(within(groups[1]!).getByRole("status").textContent).toBe(labels.noteSavedToNotes));
    expect(api.save).toHaveBeenCalledTimes(1);
    expect(api.save.mock.calls[0]![1]).toBe(reply);
    expect(notes.size).toBe(1);
    // The saved note opens in the Wiki through the existing My Notes flow.
    fireEvent.click(within(groups[1]!).getByRole("button", { name: labels.noteOpenInMemoryTitle }));
    const editor = await screen.findByRole("textbox", { name: labels.memoryMyNote });
    expect(editor.textContent).toContain("Launch checklist");
    expect(editor.textContent).toContain("const ready = true;");
    expect(editor.textContent).toContain("the brief");
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.agent })); });
    expect(api.save).toHaveBeenCalledTimes(1);
    expect(api.settle).not.toHaveBeenCalled();
  });

  it("retries on the same note id after a failure, so one reply never becomes two notes", async () => {
    const { api, notes } = notesApi();
    api.save.mockImplementationOnce(async () => Promise.reject(new Error("daemon down")));
    await openChat(fixtureData({ listChatThreads: async () => [thread()], readChatThread: async () => structuredClone(thread()), myNotes: api }));
    const group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    expect((await within(group).findByRole("alert")).textContent).toBe(labels.noteSaveToNotesFailed);
    expect(screen.queryByText(labels.noteSavedToNotes)).toBeNull();
    expect(notes.size).toBe(0);
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    await waitFor(() => expect(within(group).getByRole("status").textContent).toBe(labels.noteSavedToNotes));
    expect(api.save).toHaveBeenCalledTimes(2);
    expect(api.save.mock.calls[0]![0]).toBe(api.save.mock.calls[1]![0]);
    expect(notes.size).toBe(1);
  });

  it("comes back to a plain Wiki after opening a saved reply", async () => {
    const { api, notes } = notesApi();
    await openChat(fixtureData({ listChatThreads: async () => [thread()], readChatThread: async () => structuredClone(thread()), myNotes: api }));
    const group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    fireEvent.click(await within(group).findByRole("button", { name: labels.noteOpenInMemoryTitle }));
    await screen.findByRole("textbox", { name: labels.memoryMyNote });
    // The note is deleted meanwhile; the Wiki must not try to reopen it.
    notes.clear();
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.agent })); });
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.notetaker })); });
    fireEvent.click(await screen.findByRole("button", { name: labels.libraryUiWiki }));
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 300)); });
    expect(screen.queryByText(labels.noteLoadError)).toBeNull();
    expect(screen.queryByRole("textbox", { name: labels.memoryMyNote })).toBeNull();
  });

  it("keeps one note for a reply saved again after leaving the chat", async () => {
    const { api, notes } = notesApi();
    const other = { ...thread(), id: "t3-other", title: "Other chat", messages: [{ id: "q9", role: "user" as const, markdown: "hi", createdAt: at }] };
    await openChat(fixtureData({ listChatThreads: async () => [thread(), other],
      readChatThread: async (id: string) => structuredClone(id === "t3-other" ? other : thread()), myNotes: api }));
    let group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    await waitFor(() => expect(within(group).getByRole("status").textContent).toBe(labels.noteSavedToNotes));
    const [id] = [...notes.keys()];
    await api.save(id!, "Edited in Memory");
    fireEvent.click(await screen.findByRole("button", { name: "Other chat" }));
    await screen.findByText("hi");
    fireEvent.click(await screen.findByRole("button", { name: "Launch plan" }));
    await waitFor(async () => expect((await screen.findAllByRole("group", { name: labels.messageActions })).length).toBe(2));
    group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    await waitFor(() => expect(within(group).getByRole("status").textContent).toBe(labels.noteSavedToNotes));
    expect([...notes.keys()]).toEqual([id]);
    expect(notes.get(id!)!.markdown).toBe("Edited in Memory");
  });

  it("never overwrites a saved note when the note cannot be read for another reason", async () => {
    const { api, notes } = notesApi();
    const other = { ...thread(), id: "t3-other", title: "Other chat", messages: [{ id: "q9", role: "user" as const, markdown: "hi", createdAt: at }] };
    await openChat(fixtureData({ listChatThreads: async () => [thread(), other],
      readChatThread: async (id: string) => structuredClone(id === "t3-other" ? other : thread()), myNotes: api }));
    let group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    await waitFor(() => expect(within(group).getByRole("status").textContent).toBe(labels.noteSavedToNotes));
    const [id] = [...notes.keys()];
    await api.save(id!, "Edited in Memory");
    fireEvent.click(await screen.findByRole("button", { name: "Other chat" }));
    await screen.findByText("hi");
    fireEvent.click(await screen.findByRole("button", { name: "Launch plan" }));
    await waitFor(async () => expect((await screen.findAllByRole("group", { name: labels.messageActions })).length).toBe(2));
    api.read.mockRejectedValueOnce({ code: "unavailable", message: "" });
    group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    expect((await within(group).findByRole("alert")).textContent).toBe(labels.noteSaveToNotesFailed);
    expect(notes.get(id!)!.markdown).toBe("Edited in Memory");
  });

  it("saves the reply as shown, without Arca's hidden choice block", async () => {
    const { api } = notesApi();
    const fence = "`".repeat(3);
    const choice = [reply, "", "Which one should we ship first?", "", fence + "arca-choice",
      JSON.stringify({ kind: "choices", title: "Ship first", options: [{ label: "Checklist" }, { label: "Brief" }] }), fence].join("\n");
    const withChoice = () => ({ ...thread(), messages: [thread().messages[0]!, { ...thread().messages[1]!, markdown: choice }] });
    await openChat(fixtureData({ listChatThreads: async () => [withChoice()], readChatThread: async () => withChoice(), myNotes: api }));
    const group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    await waitFor(() => expect(api.save).toHaveBeenCalledTimes(1));
    expect(api.save.mock.calls[0]![1]).toBe(`${reply}\n\nWhich one should we ship first?`);
  });

  it("does not open a blank editor when a saved note cannot be read", async () => {
    const { api } = notesApi();
    api.list.mockResolvedValue([]);
    await openChat(fixtureData({ listChatThreads: async () => [thread()], readChatThread: async () => structuredClone(thread()), myNotes: api }));
    const group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    fireEvent.click(within(group).getByRole("button", { name: labels.noteSaveToNotes }));
    const open = await within(group).findByRole("button", { name: labels.noteOpenInMemoryTitle });
    api.read.mockRejectedValue(new Error("daemon unavailable"));
    fireEvent.click(open);
    expect(await screen.findByText(labels.noteLoadError)).toBeTruthy();
    expect(screen.queryByRole("textbox", { name: labels.memoryMyNote })).toBeNull();
    expect(api.settle).not.toHaveBeenCalled();
  });

  it("shows the pending state while the write runs, and the reply keeps its text after saving", async () => {
    const { api } = notesApi();
    let release: (row: MyNoteRow) => void = () => undefined;
    const pending = new Promise<MyNoteRow>((resolve) => { release = resolve; });
    api.save.mockImplementationOnce(() => pending);
    await openChat(fixtureData({ listChatThreads: async () => [thread()], readChatThread: async () => structuredClone(thread()), myNotes: api }));
    const group = (await screen.findAllByRole("group", { name: labels.messageActions }))[1]!;
    const save = within(group).getByRole("button", { name: labels.noteSaveToNotes }) as HTMLButtonElement;
    fireEvent.click(save);
    expect((await within(group).findByRole("status")).textContent).toBe(labels.noteSaving);
    expect(save.disabled).toBe(true);
    release({ id: "n1", title: "Launch checklist", preview: "", createdAt: 0, updatedAt: 0, sorting: null });
    await waitFor(() => expect(within(group).getByRole("button", { name: labels.noteOpenInMemoryTitle })).toBeTruthy());
    // The reply itself is untouched: same heading and the code block still on the timeline.
    expect(screen.getByText("Launch checklist")).toBeTruthy();
    const bubble = document.querySelector('.chat-bubble [data-message-id="a1"]');
    expect(bubble?.textContent).toContain("const ready = true;");
    expect(bubble?.textContent).toContain("Plan: the brief.");
  });
});
