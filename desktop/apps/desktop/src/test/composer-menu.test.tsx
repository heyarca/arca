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
/** The text the active option points at with aria-describedby. */
function description() {
  const id = screen.getByRole("option", { selected: true }).getAttribute("aria-describedby");
  return id === null ? null : document.getElementById(id)?.textContent;
}
const agentSkills = [
  { name: "agent-browser", label: "agent-browser", description: "Browser automation CLI for AI agents. Use when the user needs to interact with websites, including navigating pages, filling forms, clicking buttons, taking screenshots, extracting data, testing web apps, or automating any browser task." },
  { name: "agent-sessions", label: "agent-sessions", description: "Grep and read local coding-agent session transcripts. Use when the user asks what a previous or concurrent agent session was doing, to resume or pick up context from another harness, or to find which session touched a file, repo, error, or topic." },
  { name: "agent-message", label: "agent-message", description: "Message an agent's parent, siblings, or direct children through the daemon. Discover reachable agents first, then send direct text without spoofing sender identity." },
  { name: "agent-observe", label: "agent-observe", description: "Read-only roster and observation of an agent's parent, siblings, and direct children, with bounded recent-message previews." },
];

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
  it("distinguishes a pending provider catalog from an empty one", async () => {
    let resolveCatalog!: (value: { commands: []; skills: [] }) => void;
    const composerCommands = vi.fn(() => new Promise<{ commands: []; skills: [] }>((resolve) => { resolveCatalog = resolve; }));
    render(<Composer onSend={vi.fn()} menu={source({ composerCommands }).menu} />);
    type("/skill");
    expect(screen.getByRole("status").textContent).toBe(labels.composerMenuLoading);
    await act(async () => resolveCatalog({ commands: [], skills: [] }));
    expect(screen.getByRole("status").textContent).toBe(labels.composerMenuNoCommands);
  });

  it("reports a provider failure and retries only after reopening, then caches success", async () => {
    const composerCommands = vi.fn()
      .mockRejectedValueOnce(new Error("provider unavailable"))
      .mockResolvedValue({ commands: [], skills: [{ name: "deploy", label: "Deploy" }] });
    const { menu } = source({ composerCommands }, { terminal: vi.fn() });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    type("/");
    await waitFor(() => expect(screen.getByRole("status").textContent).toBe(labels.composerMenuError));
    expect(options()).toContain("/terminalTerminal");
    expect(options()).toContain("Brain");
    type("/skill");
    expect(screen.getByRole("status").textContent).toBe(labels.composerMenuError);
    expect(composerCommands).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(field(), { key: "Escape" });
    expect(screen.queryByTestId("composer-menu")).toBeNull();
    type("/skill:d");
    await waitFor(() => expect(options()).toContain("skill:deployDeploy"));
    expect(composerCommands).toHaveBeenCalledTimes(2);
    type("");
    type("/skill");
    expect(options()).toContain("skill:deployDeploy");
    expect(composerCommands).toHaveBeenCalledTimes(2);
  });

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
    expect(description()).toBeNull();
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
    await waitFor(() => expect(options()).toEqual(["/newNew chat", "/terminalTerminal", "/review[target]", "skill:deployDeploy", "Brain"]));
    expect(screen.getAllByText(labels.composerMenuArcaCommands)).toHaveLength(1);
    // The description under the list follows the active row through every kind.
    const descriptions = options().map(() => {
      const text = description();
      fireEvent.keyDown(field(), { key: "ArrowDown" });
      return text;
    });
    expect(descriptions).toEqual(["Start a fresh conversation", "Show or hide the terminal", "Review the diff", "Ship it", "Links what it learns"]);
    type("/term");
    await waitFor(() => expect(options()).toEqual(["/terminalTerminal"]));
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(terminal).toHaveBeenCalledOnce();
    expect(field().value).toBe("");
    type("/rev");
    await waitFor(() => expect(options()).toEqual(["/review[target]"]));
    fireEvent.keyDown(field(), { key: "Tab" });
    expect(field().value).toBe("/review ");
    type("/dep");
    fireEvent.click(await screen.findByRole("option", { name: /deploy/ }));
    expect(field().value).toBe("$deploy ");
    type("/brain");
    await waitFor(() => expect(options()).toEqual(["Brain"]));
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

  it("offers /new only when the slash token is the entire draft", async () => {
    const openSkills = vi.fn();
    const newChat = vi.fn();
    const send = vi.fn(() => false);
    const { menu } = source({}, { new: newChat, "agent-skills": openSkills });
    render(<Composer onSend={send} menu={menu} />);

    type("/");
    await waitFor(() => expect(options()).toEqual(expect.arrayContaining([expect.stringMatching(/^\/new/), expect.stringMatching(/^\/agent-skills/)])));
    type("keep this /");
    // Mid-sentence the menu keeps skills; provider commands wait for the start of the message.
    expect(options()).toEqual(expect.arrayContaining([expect.stringMatching(/^skill:deploy/)]));
    expect(options()).not.toEqual(expect.arrayContaining([expect.stringMatching(/^\/new/)]));
    // `/agent-skills` opens Settings over the chat, so the rest of the draft is safe.
    expect(options()).toEqual(expect.arrayContaining([expect.stringMatching(/^\/agent-skills/)]));

    const draft = "keep this /new";
    type(draft);
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(send).toHaveBeenLastCalledWith(draft);
    expect(field().value).toBe(draft);
    // A caret at the end of the command does not make later draft text disposable.
    type("/new");
    expect(screen.getByRole("option", { name: /\/new/ })).toBeTruthy();
    const suffix = "/new and keep this";
    field().value = suffix;
    field().setSelectionRange(4, 4);
    fireEvent.input(field());
    expect(screen.queryByRole("option", { name: /\/new/ })).toBeNull();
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
    expect(screen.queryByRole("option", { name: /\/new/ })).toBeNull();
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
    await waitFor(() => expect(screen.getAllByRole("option").map((o) => o.textContent)).toContain("/new새 대화"));
    expect(description()).toBe("처음부터 다시 이야기해요");
    expect(screen.getAllByRole("option").at(-1)!.textContent).toBe("브레인");
  });

  it("lists skills mid-sentence as skill:<name>, describes the active one under the list, and picks $name", async () => {
    const { menu } = source({ composerCommands: vi.fn(async () => ({ commands: [{ name: "agent", description: "Run the provider agent" }], skills: agentSkills })) }, { new: vi.fn() });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    type("하고 input 창에서 skill /agent");
    await waitFor(() => expect(options()).toEqual(["skill:agent-browser", "skill:agent-sessions", "skill:agent-message", "skill:agent-observe"]));
    expect(description()).toBe(agentSkills[0]!.description);
    fireEvent.keyDown(field(), { key: "ArrowDown" });
    expect(selected()).toBe("skill:agent-sessions");
    expect(description()).toBe(agentSkills[1]!.description);
    // Only the active option points at the description.
    expect(screen.getAllByRole("option").filter((o) => o.hasAttribute("aria-describedby"))).toHaveLength(1);
    fireEvent.mouseMove(screen.getAllByRole("option")[3]!);
    expect(description()).toBe(agentSkills[3]!.description);
    // A row that only arrives under a resting pointer keeps the keyboard's choice.
    fireEvent.mouseEnter(screen.getAllByRole("option")[0]!);
    expect(selected()).toBe("skill:agent-observe");
    fireEvent.mouseMove(screen.getAllByRole("option")[1]!);
    fireEvent.keyDown(field(), { key: "Enter" });
    expect(field().value).toBe("하고 input 창에서 skill $agent-sessions ");
  });

  it("/skill lists every skill and /skill:<query> searches only skills", async () => {
    const { menu } = source({ composerCommands: vi.fn(async () => ({ commands: [{ name: "agent", description: "Run the provider agent" }], skills: agentSkills })) }, { new: vi.fn() });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    const all = agentSkills.map((s) => "skill:" + s.name);
    type("/skill");
    await waitFor(() => expect(options()).toEqual(all));
    type("/skill:");
    await waitFor(() => expect(options()).toEqual(all));
    type("/skill:sess");
    await waitFor(() => expect(options()).toEqual(["skill:agent-sessions"]));
    // The provider's /agent matches too, except under skill:.
    type("/agent");
    await waitFor(() => expect(options()).toEqual(["/agent", ...all]));
    type("/skill:agent");
    await waitFor(() => expect(options()).toEqual(all));
  });

  it("/skill lists only skills, even beside /agent-skills and a provider /skills command", async () => {
    const { menu } = source({ composerCommands: vi.fn(async () => ({ commands: [{ name: "skills", description: "List provider skills" }], skills: agentSkills })) },
      { "agent-skills": vi.fn() });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    type("/skill");
    await waitFor(() => expect(options()).toEqual(agentSkills.map((s) => "skill:" + s.name)));
  });

  it("lists every skill under /skill: and says when the mixed list is cut", async () => {
    const many = Array.from({ length: 70 }, (_, i) => ({ name: `s${String(i).padStart(2, "0")}`, label: `s${String(i).padStart(2, "0")}`, description: null }));
    const { menu } = source({ composerCommands: vi.fn(async () => ({ commands: [], skills: many })) });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    type("/skill:");
    await waitFor(() => expect(options()).toHaveLength(70));
    expect(screen.queryByText(labels.composerMenuMore)).toBeNull();
    type("/s");
    await waitFor(() => expect(options()).toHaveLength(60));
    expect(screen.getByText(labels.composerMenuMore)).toBeTruthy();
  });

  it("keeps the description area when the active row has no description", async () => {
    const skills = [agentSkills[0]!, { name: "bare", label: "bare", description: null }];
    const { menu } = source({ composerCommands: vi.fn(async () => ({ commands: [], skills })) });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    type("/skill:");
    await waitFor(() => expect(options()).toEqual(["skill:agent-browser", "skill:bare"]));
    fireEvent.keyDown(field(), { key: "ArrowDown" });
    expect(selected()).toBe("skill:bare");
    expect(description()).toBeNull();
    expect(screen.getByTestId("composer-menu").querySelector(".composer-menu-description")).not.toBeNull();
  });

  it("treats a slash after only spaces or a new line as the start of the message", async () => {
    const { menu } = source();
    render(<Composer onSend={vi.fn()} menu={menu} />);
    const review = () => screen.queryByRole("option", { name: /review/ });
    type("  /rev");
    await waitFor(() => expect(review()).not.toBeNull());
    type("\n/rev");
    await waitFor(() => expect(review()).not.toBeNull());
  });

  it("offers provider commands only at the start of the message", async () => {
    const { menu } = source({}, { new: vi.fn(), terminal: vi.fn() });
    render(<Composer onSend={vi.fn()} menu={menu} />);
    const review = () => screen.queryByRole("option", { name: /review/ });
    type("/");
    await waitFor(() => expect(review()).not.toBeNull());
    type("ship it /");
    expect(review()).toBeNull();
    expect(options()).toEqual(["/terminalTerminal", "skill:deployDeploy", "Brain"]);
    type("ship it /rev");
    expect(screen.getByRole("status").textContent).toBe(labels.composerMenuNoCommands);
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

it("opens skills with $, and offers /clear, /model and /usage-limits as Arca commands", async () => {
  const { detectTrigger } = await import("../data/composerMenu");
  expect(detectTrigger("use $rev", 8)).toMatchObject({ kind: "skill", query: "rev" });
  expect(detectTrigger("it costs $5", 11)).toBeNull();
  expect(detectTrigger("$", 1)).toMatchObject({ kind: "skill", query: "" });
  const { BUILTIN_ORDER } = await import("../data/composerMenu");
  expect(BUILTIN_ORDER).toEqual(expect.arrayContaining(["clear", "model", "usage-limits"]));
});
