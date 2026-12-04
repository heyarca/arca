import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Composer } from "../components/Composer";
import type { ComposerMenuSource } from "../components/ComposerMenu";
import type { ComposerAttachment } from "../data/attachments";
import { detectTrigger, fileLink, serializeMentions } from "../data/composerMenu";
import type { ComposerScope } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";

const labels = catalogs.en;
const field = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
/** Types `value` with the caret at its end, as the browser reports it. */
function type(value: string, target = field()) {
  target.value = value;
  target.setSelectionRange(value.length, value.length);
  fireEvent.input(target);
}
const options = () => screen.queryAllByRole("option").map((o) => o.textContent);
const selected = () => screen.getByRole("option", { selected: true }).textContent;

function source(overrides: Partial<ComposerMenuSource["data"]> = {}, builtins: ComposerMenuSource["builtins"] = {}) {
  const composerFiles = vi.fn(async (_scope: ComposerScope, query: string) => ({
    entries: ["src/app.ts", "src/my file.ts", "docs"].filter((p) => p.includes(query)).map((path) => ({ path, kind: path === "docs" ? "directory" as const : "file" as const })),
    truncated: false,
  }));
  const composerCommands = vi.fn(async () => ({
    commands: [{ name: "review", description: "Review the diff", hint: "[target]" }],
    skills: [{ name: "deploy", label: "Deploy", description: "Ship it" }],
  }));
  const skillCatalog = vi.fn(async () => [{ id: "brain", nameKo: "브레인", nameEn: "Brain", blurbKo: "", blurbEn: "Links what it learns",
    requirement: { kind: "none" as const }, tryPromptKo: "브레인 프롬프트", tryPromptEn: "Show me what you know" }]);
  const data = { composerFiles, composerCommands, skillCatalog, ...overrides };
  return { menu: { data, scope: { threadId: "t1", provider: "codex" }, builtins }, composerFiles, composerCommands };
}

describe("composer @ and / menus", () => {
  it("finds the trigger word at the caret and leaves paths alone", () => {
    expect(detectTrigger("look at @src/a", 14)).toEqual({ kind: "path", query: "src/a", start: 8, end: 14 });
    expect(detectTrigger("/rev", 4)).toEqual({ kind: "slash", query: "rev", start: 0, end: 4 });
    expect(detectTrigger("open /src/a.ts", 14)).toBeNull();
    expect(detectTrigger("email me@x", 10)).toBeNull();
    expect(detectTrigger("@ab cd", 2)).toEqual({ kind: "path", query: "a", start: 0, end: 2 });
  });

  it("picks a file with the keyboard, shows a chip, and sends it as the engine's file link", async () => {
    const send = vi.fn();
    const { menu, composerFiles } = source();
    render(<Composer onSend={send} menu={menu} />);
    type("fix @src");
    await waitFor(() => expect(options()).toEqual(["app.tssrc", "my file.tssrc"]));
    expect(composerFiles).toHaveBeenLastCalledWith({ threadId: "t1", provider: "codex" }, "src", expect.any(AbortSignal));
    expect(selected()).toBe("app.tssrc");
    fireEvent.keyDown(field(), { key: "ArrowDown" });
    expect(selected()).toBe("my file.tssrc");
    fireEvent.keyDown(field(), { key: "ArrowDown" });
    expect(selected()).toBe("app.tssrc");
    fireEvent.keyDown(field(), { key: "ArrowUp" });
    expect(fireEvent.keyDown(field(), { key: "Enter" })).toBe(false);
    expect(field().value).toBe('fix @"src/my file.ts" ');
    expect(send).not.toHaveBeenCalled();
    expect(screen.queryByTestId("composer-menu")).toBeNull();
    expect(screen.getByRole("list", { name: labels.mentionFiles }).textContent).toBe("my file.ts");
    // Tab picks too.
    type(field().value + "and @app");
    await waitFor(() => expect(options()).toEqual(["app.tssrc"]));
    fireEvent.keyDown(field(), { key: "Tab" });
    expect(field().value).toBe('fix @"src/my file.ts" and @src/app.ts ');
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenCalledExactlyOnceWith("fix [my file.ts](src/my%20file.ts) and [app.ts](src/app.ts) ");
    expect(field().value).toBe("");
    expect(screen.queryByRole("list", { name: labels.mentionFiles })).toBeNull();
  });

  it("drops a mention whose token was deleted, and the chip's × removes it from the text", async () => {
    const send = vi.fn();
    render(<Composer onSend={send} menu={source().menu} />);
    type("@app");
    await waitFor(() => expect(options()).toHaveLength(1));
    fireEvent.keyDown(field(), { key: "Enter" });
    type(field().value + "and @docs");
    await waitFor(() => expect(options()).toEqual(["docs"]));
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(field().value).toBe("@src/app.ts and @docs ");
    fireEvent.click(screen.getByRole("button", { name: "Remove src/app.ts" }));
    expect(field().value).toBe("and @docs ");
    type("plain @docs mention typed by hand, and docs");
    fireEvent.keyDown(field(), { key: "Escape" });
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenCalledExactlyOnceWith("plain [docs](docs) mention typed by hand, and docs");
    expect(serializeMentions("@a.ts @a.tsx x@a.ts", ["a.ts"])).toBe(`${fileLink("a.ts")} @a.tsx x@a.ts`);
  });

  it("lists Arca commands, provider commands, skills and Arca skills; Enter runs or inserts", async () => {
    const send = vi.fn();
    const terminal = vi.fn();
    const { menu } = source({}, { terminal, new: vi.fn() });
    render(<Composer onSend={send} menu={menu} />);
    type("/");
    await waitFor(() => expect(options()).toEqual([
      "/newNew chatStart a fresh conversation", "/terminalTerminalShow or hide the terminal",
      "/review[target]Review the diff", "$deployDeployShip it", "BrainLinks what it learns",
    ]));
    expect(screen.getAllByText(labels.composerMenuArcaCommands)).toHaveLength(1);
    type("/term");
    await waitFor(() => expect(options()).toEqual(["/terminalTerminalShow or hide the terminal"]));
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(terminal).toHaveBeenCalledOnce();
    expect(field().value).toBe("");
    type("/rev");
    await waitFor(() => expect(options()).toEqual(["/review[target]Review the diff"]));
    fireEvent.keyDown(field(), { key: "Tab" });
    expect(field().value).toBe("/review ");
    type("/dep");
    fireEvent.click(await screen.findByRole("option", { name: /deploy/ }));
    expect(field().value).toBe("$deploy ");
    type("/brain");
    await waitFor(() => expect(options()).toEqual(["BrainLinks what it learns"]));
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(field().value).toBe("Show me what you know");
    expect(send).not.toHaveBeenCalled();
  });

  it("runs an Arca command typed out in full instead of sending it as text", async () => {
    const send = vi.fn();
    const terminal = vi.fn();
    const { menu } = source({}, { terminal });
    render(<Composer onSend={send} menu={menu} />);
    // The menu closes after the space, so Enter submits the field.
    type("/terminal ");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(terminal).toHaveBeenCalledOnce();
    expect(field().value).toBe("");
    type("/terminal");
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(terminal).toHaveBeenCalledTimes(2);
    expect(send).not.toHaveBeenCalled();
    // Prose that mentions a command, and a command this chat cannot run, still go out as text.
    type("open /terminal later ");
    fireEvent.keyDown(field(), { key: "Enter" });
    type("/commit ");
    fireEvent.keyDown(field(), { key: "Enter" });
    type("/constructor ");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send.mock.calls.map(([text]) => text)).toEqual(["open /terminal later ", "/commit ", "/constructor "]);
    expect(terminal).toHaveBeenCalledTimes(2);
  });

  it("with files attached, runs a typed command that stays in the chat and sends one that would leave it", async () => {
    const send = vi.fn();
    const terminal = vi.fn();
    const newChat = vi.fn();
    const { menu } = source({}, { terminal, new: newChat });
    const file = { key: "a", type: "file" as const, name: "notes.txt", mimeType: "text/plain", file: new Blob(["x"]) } as unknown as ComposerAttachment;
    render(<Composer onSend={send} menu={menu} attachments={[file]} />);
    type("/terminal ");
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(terminal).toHaveBeenCalledOnce();
    expect(send).not.toHaveBeenCalled();
    type("/new ");
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(newChat).not.toHaveBeenCalled();
    expect(send.mock.calls.map(([text]) => text)).toEqual(["/new "]);
  });

  it("offers navigation only when the slash token is the entire draft", async () => {
    const openSkills = vi.fn();
    const newChat = vi.fn();
    const send = vi.fn(() => false);
    const { menu } = source({}, { new: newChat, "agent-skills": openSkills });
    render(<Composer onSend={send} menu={menu} />);

    type("/");
    await waitFor(() => expect(options()).toEqual(expect.arrayContaining([expect.stringMatching(/^\/new/), expect.stringMatching(/^\/agent-skills/)])));
    type("keep this /");
    expect(options()).toEqual(expect.arrayContaining([expect.stringMatching(/^\/review/)]));
    expect(options()).not.toEqual(expect.arrayContaining([expect.stringMatching(/^\/new|^\/agent-skills/)]));

    for (const command of ["/new", "/agent-skills"]) {
      const draft = "keep this " + command;
      type(draft);
      fireEvent.keyDown(field(), { key: "Enter" });
      expect(send).toHaveBeenLastCalledWith(draft);
      expect(field().value).toBe(draft);
    }
    // A caret at the end of the command does not make later draft text disposable.
    type("/agent-skills");
    expect(screen.getByRole("option", { name: /\/agent-skills/ })).toBeTruthy();
    const suffix = "/agent-skills and keep this";
    field().value = suffix;
    field().setSelectionRange(13, 13);
    fireEvent.input(field());
    expect(screen.queryByRole("option", { name: /\/agent-skills/ })).toBeNull();
    expect(openSkills).not.toHaveBeenCalled();
    expect(newChat).not.toHaveBeenCalled();
  });

  it("hides navigation with an attachment and sends the draft normally", async () => {
    const newChat = vi.fn();
    const openSkills = vi.fn();
    const send = vi.fn(() => false);
    const { menu } = source({}, { new: newChat, "agent-skills": openSkills });
    const attachment = { key: "photo", type: "image" as const, name: "photo.png", mimeType: "image/png", file: new File(["x"], "photo.png") };
    render(<Composer onSend={send} menu={menu} attachments={[attachment]} />);
    type("/");
    await screen.findByRole("option", { name: /\/review/ });
    expect(screen.queryByRole("option", { name: /\/new|\/agent-skills/ })).toBeNull();
    type("/new");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenCalledWith("/new");
    expect(field().value).toBe("/new");
    expect(newChat).not.toHaveBeenCalled();
    expect(openSkills).not.toHaveBeenCalled();
  });

  it("in Korean, shows Korean commands and Arca skills", async () => {
    localStorage.setItem("appLanguage", "ko");
    const { menu } = source({}, { new: vi.fn() });
    render(<LanguageProvider><Composer onSend={vi.fn()} menu={menu} /></LanguageProvider>);
    const korean = screen.getByRole<HTMLTextAreaElement>("textbox", { name: catalogs.ko.talkToArca });
    type("/", korean);
    await waitFor(() => expect(screen.getAllByRole("option").map((o) => o.textContent)).toContain("/new새 대화처음부터 다시 이야기해요"));
    expect(screen.getAllByRole("option").at(-1)!.textContent).toBe("브레인");
  });

  it("Esc closes the menu so Enter sends, until the trigger word changes", async () => {
    const send = vi.fn();
    render(<Composer onSend={send} menu={source().menu} />);
    type("/rev");
    await screen.findByRole("option");
    expect(fireEvent.keyDown(field(), { key: "Escape" })).toBe(false);
    expect(screen.queryByTestId("composer-menu")).toBeNull();
    type("/revi");
    await screen.findByRole("option");
    fireEvent.keyDown(field(), { key: "Escape" });
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenCalledExactlyOnceWith("/revi");
  });

  it("does not open or pick while a Korean IME composes, nor on its finishing Enter", async () => {
    const send = vi.fn();
    const { menu, composerFiles } = source();
    render(<Composer onSend={send} menu={menu} />);
    fireEvent.compositionStart(field());
    type("@ㅅ");
    await act(async () => { await new Promise((r) => setTimeout(r, 120)); });
    expect(screen.queryByTestId("composer-menu")).toBeNull();
    expect(composerFiles).not.toHaveBeenCalled();
    // The finishing Enter before compositionend is the IME's, not a pick or a send.
    expect(fireEvent.keyDown(field(), { key: "Enter", keyCode: 229 })).toBe(true);
    fireEvent.compositionEnd(field());
    type("@src");
    await screen.findAllByRole("option");
    // A composition ends while the menu is up (the IME commits into the field).
    fireEvent.compositionStart(field());
    expect(screen.queryByTestId("composer-menu")).toBeNull();
    fireEvent.compositionEnd(field());
    expect(screen.getAllByRole("option")).toHaveLength(2);
    // Right after compositionend (WebKit's finishing Enter), Enter neither picks nor sends.
    expect(fireEvent.keyDown(field(), { key: "Enter", isComposing: false, keyCode: 13 })).toBe(true);
    expect(field().value).toBe("@src");
    expect(send).not.toHaveBeenCalled();
    // The next fresh Enter picks.
    fireEvent.keyUp(field(), { key: "Enter" });
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(field().value).toBe("@src/app.ts ");
    expect(send).not.toHaveBeenCalled();
  });

  it("without a folder, @ explains why there are no files; without the menu, @ is plain text", async () => {
    const send = vi.fn();
    const { menu, composerFiles } = source();
    const { unmount } = render(<Composer onSend={send} menu={{ ...menu, scope: {} }} />);
    type("@a");
    expect((await screen.findByRole("status")).textContent).toBe(labels.composerMenuNoFolder);
    expect(composerFiles).not.toHaveBeenCalled();
    unmount();
    render(<Composer onSend={send} />);
    type("@a");
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenCalledExactlyOnceWith("@a");
  });
});
