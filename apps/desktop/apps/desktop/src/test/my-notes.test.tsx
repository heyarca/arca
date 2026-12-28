import { Editor } from "@tiptap/core";
import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { noteExtensions } from "../components/notes/extensions";
import { NoteChat, questionOf, withNote } from "../components/notes/NoteChat";
import { filterSlash, runSlash, SLASH_ITEMS } from "../components/notes/slash";
import { SortChips } from "../components/notes/SortChips";
import { appendItem, fileLine, itemOf } from "../data/capture";
import type { ChatThread } from "../data/contract";
import type { MyNote, MyNoteRow, MyNotesData, NoteSorting } from "../data/myNotes";
import { isBlankNote, SAVE_MS, SETTLE_MS, useNoteAutosave } from "../data/useMyNotes";
import { MemoryWiki } from "../screens/MemoryWiki";
import { catalogs } from "../strings/catalog";
import type { StringKey } from "../strings/catalog";
import { fixtureData, startOnAgent } from "./fixtures";

const en = catalogs.en;
const t = (key: StringKey) => en[key];
let editor: Editor | null = null;
afterEach(() => { editor?.destroy(); editor = null; });
const make = (markdown = "") => (editor = new Editor({ extensions: noteExtensions(""), content: markdown, contentType: "markdown" }));
/** Type into the editor the way a keystroke does, so input rules run. */
function type(e: Editor, text: string) {
  for (const ch of text) {
    const { from, to } = e.state.selection;
    const handled = e.view.someProp("handleTextInput", (f) => f(e.view, from, to, ch, () => e.state.tr.insertText(ch, from, to)));
    if (!handled) e.view.dispatch(e.state.tr.insertText(ch, from, to));
  }
}

// An in-memory notes daemon for the screen tests. Synthetic text only.
function notesApi(seed: MyNote[] = []) {
  const notes = new Map(seed.map((n) => [n.id, { ...n }]));
  const rowOf = (note: MyNote): MyNoteRow => { const row: Partial<MyNote> = { ...note }; delete row.markdown; return row as MyNoteRow; };
  const api = {
    list: vi.fn(async () => [...notes.values()].sort((a, b) => b.updatedAt - a.updatedAt).map(rowOf)),
    search: vi.fn(async (q: string) => [...notes.values()].filter((n) => n.markdown.includes(q)).map(rowOf)),
    read: vi.fn(async (id: string) => { const n = notes.get(id); if (!n) throw new Error("missing"); return { ...n }; }),
    save: vi.fn(async (id: string, markdown: string) => {
      if (!markdown.trim()) { notes.delete(id); return { deleted: true as const }; }
      const prev = notes.get(id);
      const n: MyNote = { id, markdown, title: markdown.split("\n")[0]!.replace(/^#+\s*/, ""), preview: "", createdAt: prev?.createdAt ?? Date.now(), updatedAt: Date.now(), sorting: prev?.sorting ?? null };
      notes.set(id, n);
      return rowOf(n);
    }),
    settle: vi.fn(async (id: string) => ({ sorting: (id ? { state: "queued" } : null) as NoteSorting })),
    remove: vi.fn(async (id: string) => { notes.delete(id); }),
    undoSorting: vi.fn(async (id: string) => {
      const n = notes.get(id)!;
      n.sorting = { state: "undone" };
      return { sorting: n.sorting };
    }),
  } satisfies MyNotesData;
  return { api, notes };
}

describe("the slash menu", () => {
  it("offers every block the founder listed, filtered by label or keyword in both languages", () => {
    expect(SLASH_ITEMS.map((i) => i.id)).toEqual(["text", "h1", "h2", "h3", "bullet", "numbered", "todo", "toggle", "quote", "callout", "code", "divider", "table", "image", "link", "date", "mention"]);
    expect(filterSlash("tab", t).map((i) => i.id)).toEqual(["table"]);
    expect(filterSlash("토글", (k) => catalogs.ko[k]).map((i) => i.id)).toEqual(["toggle"]);
    expect(filterSlash("head", t).map((i) => i.id)).toEqual(["h1", "h2", "h3"]);
    expect(filterSlash("zzz", t)).toEqual([]);
  });

  it("turns the /query into the chosen block and removes the typed command", () => {
    const e = make("");
    type(e, "/tab");
    runSlash(e, { from: 1, to: 5 }, "table", { link: async () => null, image: () => {}, today: () => "" });
    expect(e.getMarkdown()).not.toContain("/tab");
    expect(e.isActive("table")).toBe(true);
    for (const [id, md] of [["todo", "- [ ] "], ["toggle", "<details"], ["callout", "> [!NOTE]"], ["divider", "---"], ["h2", "## x"]] as const) {
      const f = make("x");
      runSlash(f, { from: 1, to: 1 }, id, { link: async () => null, image: () => {}, today: () => "" });
      expect(f.getMarkdown(), id).toContain(md.trim());
      f.destroy();
    }
    const d = make("");
    runSlash(d, { from: 1, to: 1 }, "date", { link: async () => null, image: () => {}, today: () => "December 4, 2026" });
    expect(d.getMarkdown()).toContain("December 4, 2026");
    d.destroy();
  });

  it("opens a popup at / and runs the highlighted item on Return", async () => {
    const { api } = notesApi();
    render(<MemoryWiki data={fixtureData({ myNotes: api })} newNote={1} />);
    const prose = await screen.findByRole("textbox", { name: en.memoryMyNote });
    const ed = (prose as HTMLElement & { editor?: Editor }).editor!;
    act(() => { ed.commands.focus(); type(ed, "/head"); });
    const menu = await screen.findByRole("listbox", { name: en.noteBlocks });
    expect(within(menu).getAllByRole("option").map((o) => o.textContent)).toEqual([`H1${en.noteBlockH1}#`, `H2${en.noteBlockH2}##`, `H3${en.noteBlockH3}###`]);
    act(() => { fireEvent.keyDown(prose, { key: "ArrowDown" }); });
    act(() => { fireEvent.keyDown(prose, { key: "Enter" }); });
    await waitFor(() => expect(screen.queryByRole("listbox", { name: en.noteBlocks })).toBeNull());
    expect(ed.isActive("heading", { level: 2 })).toBe(true);
  });
});

describe("markdown shortcuts", () => {
  const cases: [string, (e: Editor) => boolean][] = [
    ["# ", (e) => e.isActive("heading", { level: 1 })],
    ["## ", (e) => e.isActive("heading", { level: 2 })],
    ["### ", (e) => e.isActive("heading", { level: 3 })],
    ["- ", (e) => e.isActive("bulletList")],
    ["1. ", (e) => e.isActive("orderedList")],
    ["[ ] ", (e) => e.isActive("taskList")],
    ["> ", (e) => e.isActive("blockquote")],
    ["``` ", (e) => e.isActive("codeBlock")],
    ["---", (e) => e.state.doc.firstChild?.type.name === "horizontalRule"],
  ];
  for (const [typed, check] of cases) {
    it(`"${typed.trim()}" converts as it is typed`, () => {
      const e = make("");
      type(e, typed);
      expect(check(e)).toBe(true);
    });
  }
  it("inline marks and links convert as they close", () => {
    const e = make("");
    type(e, "**bold** *it* `code` [plan](https://example.com/p)");
    const md = e.getMarkdown();
    expect(md).toContain("**bold**");
    expect(md).toContain("*it*");
    expect(md).toContain("`code`");
    expect(md).toContain("[plan](https://example.com/p)");
    expect(e.state.doc.textContent).toBe("bold it code plan");
  });
  it("undo takes back a conversion", () => {
    const e = make("");
    type(e, "# ");
    expect(e.isActive("heading")).toBe(true);
    e.commands.undo();
    expect(e.isActive("heading")).toBe(false);
  });
});

describe("autosave", () => {
  it("debounces saves, settles after a pause, and never keeps a blank note", async () => {
    vi.useFakeTimers();
    const { api } = notesApi();
    const hooks = { onRow: vi.fn(), onDeleted: vi.fn(), onSorting: vi.fn() };
    const { result, unmount } = renderHook(() => useNoteAutosave(api, "n1", null, hooks));
    act(() => { result.current.change(() => "   "); });
    await act(async () => { await vi.advanceTimersByTimeAsync(SETTLE_MS + 10); });
    expect(api.save).not.toHaveBeenCalled();
    expect(api.settle).not.toHaveBeenCalled();
    act(() => { result.current.change(() => "H"); });
    act(() => { result.current.change(() => "Hi"); });
    act(() => { result.current.change(() => "Hi there"); });
    await act(async () => { await vi.advanceTimersByTimeAsync(SAVE_MS - 50); });
    expect(api.save).not.toHaveBeenCalled();
    await act(async () => { await vi.advanceTimersByTimeAsync(100); });
    expect(api.save).toHaveBeenCalledTimes(1);
    expect(api.save).toHaveBeenLastCalledWith("n1", "Hi there");
    expect(hooks.onRow).toHaveBeenCalled();
    await act(async () => { await vi.advanceTimersByTimeAsync(SETTLE_MS); });
    expect(api.settle).toHaveBeenCalledWith("n1");
    expect(hooks.onSorting).toHaveBeenCalledWith({ state: "queued" });
    // Emptied after it was saved: deleted, never kept blank.
    act(() => { result.current.change(() => "- [ ] "); });
    await act(async () => { await vi.advanceTimersByTimeAsync(SAVE_MS + 10); });
    expect(api.save).toHaveBeenLastCalledWith("n1", "");
    expect(hooks.onDeleted).toHaveBeenCalled();
    unmount();
  });

  it("saves and settles what is pending when the note is left", async () => {
    const { api } = notesApi();
    const { result, unmount } = renderHook(() => useNoteAutosave(api, "n2", null, { onRow() {}, onDeleted() {}, onSorting() {} }));
    act(() => { result.current.change(() => "Quick thought"); });
    unmount();
    await waitFor(() => expect(api.settle).toHaveBeenCalledWith("n2"));
    expect(api.save).toHaveBeenCalledWith("n2", "Quick thought");
  });

  it("treats marker-only text as blank", () => {
    expect(isBlankNote("#  \n- [ ] \n> ")).toBe(true);
    expect(isBlankNote("# a")).toBe(false);
  });
});

describe("⌘I", () => {
  const at = "2026-12-04T09:00:00Z";
  const thread = { id: "c1", title: "Chat", createdAt: at, updatedAt: at, messages: [] } as ChatThread;
  it("opens a blank note in the Wiki from anywhere, with the cursor in it", async () => {
    const { api } = notesApi();
    startOnAgent();
    render(<App data={fixtureData({ myNotes: api, listChatThreads: async () => [thread] })} />);
    await screen.findByRole("textbox", { name: en.talkToArca });
    fireEvent.keyDown(window, { key: "i", code: "KeyI", metaKey: true });
    const prose = await screen.findByRole("textbox", { name: en.memoryMyNote });
    await waitFor(() => expect(prose.contains(document.activeElement) || prose === document.activeElement).toBe(true));
    expect(screen.getByRole("tab", { name: en.memoryMine, selected: true })).toBeTruthy();
    expect(screen.getByRole("button", { name: en.notetaker, current: "page" })).toBeTruthy();
    expect(screen.getByRole("button", { name: en.libraryUiWiki }).getAttribute("aria-current")).toBe("true");
  });

  it("is a no-op while a Korean IME composes, and absent when the build keeps no notes", async () => {
    const { api } = notesApi();
    const { unmount } = render(<App data={fixtureData({ myNotes: api })} />);
    await screen.findByRole("navigation", { name: en.primaryNavigation });
    fireEvent.keyDown(window, { key: "i", code: "KeyI", metaKey: true, isComposing: true });
    fireEvent.keyDown(window, { key: "i", code: "KeyI", metaKey: true, keyCode: 229 });
    expect(screen.queryByRole("textbox", { name: en.memoryMyNote })).toBeNull();
    unmount();
    render(<App data={fixtureData({})} />);
    await screen.findByRole("navigation", { name: en.primaryNavigation });
    fireEvent.keyDown(window, { key: "i", code: "KeyI", metaKey: true });
    expect(screen.queryByRole("textbox", { name: en.memoryMyNote })).toBeNull();
  });

  it("the New button in Memory does the same and the note lands first in My notes", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const old: MyNote = { id: "old", title: "Older note", markdown: "Older note", preview: "", createdAt: 1, updatedAt: 1, sorting: null };
    const { api } = notesApi([old]);
    render(<MemoryWiki data={fixtureData({ myNotes: api })} />);
    fireEvent.click(await screen.findByRole("button", { name: en.noteNew }));
    const prose = await screen.findByRole("textbox", { name: en.memoryMyNote });
    const ed = (prose as HTMLElement & { editor?: Editor }).editor!;
    act(() => { ed.commands.insertContent("Fresh idea about tea"); });
    await act(async () => { await vi.advanceTimersByTimeAsync(SAVE_MS + 50); });
    const list = screen.getByRole("navigation", { name: en.memoryMine });
    await waitFor(() => expect(within(list).getAllByRole("button").map((b) => b.querySelector(".memory-row-title")?.textContent)).toEqual(["Fresh idea about tea", "Older note"]));
  });
});

describe("the sort chips", () => {
  it("say what Arca found and undo through the daemon, leaving the text alone", async () => {
    const sorting: NoteSorting = { state: "done", kind: "idea", people: [{ id: "p1", name: "Hana Kim" }], projects: [{ id: "x1", name: "Arca" }],
      todos: [{ id: "t1", action: "a" }, { id: "t2", action: "b" }], tags: ["tea"] };
    const note: MyNote = { id: "n1", title: "Tea shop", markdown: "Tea shop idea with Hana", preview: "", createdAt: 1, updatedAt: 1, sorting };
    const { api, notes } = notesApi([note]);
    const opened = vi.fn();
    render(<MemoryWiki data={fixtureData({ myNotes: api, memoryIndex: async () => ({ ownerId: "me", entries: [], promises: [], decisions: [] }),
      memoryEntity: async (id: string) => { opened(id); return { entity: { id, kind: "person", name: id }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }; } })}
      initialSegment="notes" />);
    fireEvent.click(await screen.findByRole("button", { name: /Tea shop/ }));
    const chips = await screen.findByRole("group", { name: en.noteSortLabel });
    expect(chips.textContent).toBe(`${en.noteKindIdea}Hana KimArca${en.noteTodos.replace("{count}", "2")}tea${en.noteSortUndo}`);
    fireEvent.click(within(chips).getByRole("button", { name: en.noteSortUndo }));
    await waitFor(() => expect(api.undoSorting).toHaveBeenCalledWith("n1"));
    await waitFor(() => expect(screen.queryByRole("group", { name: en.noteSortLabel })).toBeNull());
    expect(await screen.findByText(en.noteSortUndone)).toBeTruthy();
    expect(notes.get("n1")!.markdown).toBe("Tea shop idea with Hana");
  });

  it("show a quiet line while sorting and nothing before", () => {
    const { container, rerender } = render(<SortChips sorting={null} onUndo={() => {}} />);
    expect(container.textContent).toBe("");
    rerender(<SortChips sorting={{ state: "sorting" }} onUndo={() => {}} />);
    expect(screen.getByRole("status").textContent).toBe(en.noteSorting);
    rerender(<SortChips sorting={{ state: "done", kind: "todo", todos: [{ id: "t", action: "x" }] }} onUndo={() => {}} />);
    expect(screen.getByRole("group").textContent).toContain(en.noteTodoOne);
  });
});

describe("quick capture", () => {
  const row = (id: string, title: string): MyNoteRow => ({ id, title, preview: "", createdAt: 1, updatedAt: 1, sorting: null });
  it("files to-dos into the to-do note, topical lines into the matching note, the rest into a new one", () => {
    const rows = [row("todo", "To do"), row("trip", "Japan trip"), row("tea", "온실 견적")];
    expect(fileLine("Call dentist to reschedule by monday", rows, "en")).toEqual({ targetId: "todo", title: "To do", todo: true });
    expect(fileLine("fly back from japan jan 22", rows, "en")).toMatchObject({ targetId: "trip", todo: false });
    expect(fileLine("온실은 금요일까지 정리", rows, "ko")).toMatchObject({ targetId: "todo", todo: true });
    expect(fileLine("온실 사진 몇 장", rows, "ko")).toMatchObject({ targetId: "tea" });
    expect(fileLine("bench 185x6x3", rows, "en")).toEqual({ targetId: null, title: "bench 185x6x3", todo: false });
    expect(fileLine("pick up snacks", [], "ko")).toEqual({ targetId: null, title: "할 일", todo: true });
    expect(appendItem("# To do\n\n- [ ] one", itemOf("todo: two", true))).toBe("# To do\n\n- [ ] one\n- [ ] two");
    expect(appendItem("Some text", itemOf("a line", false))).toBe("Some text\n\n- a line");
  });

  it("shows the line at once, files it, and ⌘Z puts it back", async () => {
    const { api, notes } = notesApi([{ id: "todo", title: "To do", markdown: "# To do\n\n- [ ] one", preview: "", createdAt: 1, updatedAt: 1, sorting: null }]);
    render(<MemoryWiki data={fixtureData({ myNotes: api })} initialSegment="notes" />);
    const field = await screen.findByRole("textbox", { name: en.noteCapture });
    await waitFor(() => expect(screen.getByRole("button", { name: /To do/ })).toBeTruthy());
    expect(document.activeElement).toBe(field);
    fireEvent.change(field, { target: { value: "call the bank tomorrow" } });
    fireEvent.keyDown(field, { key: "Enter", isComposing: true });
    fireEvent.keyDown(field, { key: "Enter", keyCode: 229 });
    expect(api.save).not.toHaveBeenCalled();
    expect((field as HTMLInputElement).value).toBe("call the bank tomorrow");
    fireEvent.keyDown(field, { key: "Enter" });
    expect(await screen.findByText(en.noteCapturedInto.replace("{title}", "To do"))).toBeTruthy();
    expect(notes.get("todo")!.markdown).toBe("# To do\n\n- [ ] one\n- [ ] call the bank tomorrow");
    expect(api.settle).toHaveBeenCalledWith("todo");
    fireEvent.keyDown(field, { key: "z", metaKey: true });
    await waitFor(() => expect((field as HTMLInputElement).value).toBe("call the bank tomorrow"));
    expect(notes.get("todo")!.markdown).toBe("# To do\n\n- [ ] one");
  });
});

describe("Arca on a note", () => {
  it("opens from the corner, sends the note with the question, and inserts only on Insert", async () => {
    const sent: string[] = [];
    const data = fixtureData({
      createChatThread: async () => ({ id: "scratch", title: "", createdAt: "2026-12-04T00:00:00Z", updatedAt: "2026-12-04T00:00:00Z", messages: [] }),
      sendChatMessage: async (_id, text, onDelta) => { sent.push(text); onDelta("- Summary point"); return { id: "r1", role: "assistant", markdown: "- Summary point", createdAt: "2026-12-04T00:00:01Z" }; },
      readChatThread: async (id) => ({ id, title: "", createdAt: "2026-12-04T00:00:00Z", updatedAt: "2026-12-04T00:00:00Z",
        messages: [{ id: "u1", role: "user", markdown: sent[0] ?? "", createdAt: "2026-12-04T00:00:00Z" }, { id: "r1", role: "assistant", markdown: "- Summary point", createdAt: "2026-12-04T00:00:01Z" }] }),
    });
    const onInsert = vi.fn();
    const Host = () => { const [open, setOpen] = useState(false); return <NoteChat open={open} onToggle={setOpen} ask={{ data, noteId: "n1", title: "Tea" }}
      read={() => "Tea shop idea"} selection={() => ""} onInsert={onInsert} />; };
    render(<Host />);
    expect(screen.queryByRole("region", { name: en.noteChatTitle })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: en.noteChatOpen }));
    const panel = await screen.findByRole("region", { name: en.noteChatTitle });
    fireEvent.click(within(panel).getByRole("button", { name: en.noteChatSummarize }));
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]).toContain(en.noteChatSummarize);
    expect(sent[0]).toContain("Tea shop idea");
    await waitFor(() => expect(panel.querySelector(".note-chat-q")?.textContent).toBe(en.noteChatSummarize), { timeout: 3000 });
    expect(onInsert).not.toHaveBeenCalled();
    fireEvent.click(await within(panel).findByRole("button", { name: en.noteChatInsert }));
    expect(onInsert).toHaveBeenCalledWith("- Summary point", false);
    fireEvent.click(screen.getByRole("button", { name: en.noteChatClose }));
    expect(screen.queryByRole("region", { name: en.noteChatTitle })).toBeNull();
  });

  it("keeps the question and the note apart", () => {
    const text = withNote("Summarize", "Body ![x](data:image/png;base64,AAAA) end", "");
    expect(questionOf(text)).toBe("Summarize");
    expect(text).not.toContain("base64");
  });
});
