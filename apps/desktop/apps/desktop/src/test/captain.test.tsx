import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { WorldFloor } from "../components/WorldFloor";
import { overlapsOf, projectFor, readSplit } from "../data/captain";
import type { ChatThread, DesktopData, ThreadMap, WorldAgent } from "../data/contract";
import { Chat } from "../screens/Chat";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const fence = String.fromCharCode(96).repeat(3);
const at = "2026-12-04T09:00:00Z";
const A = "a".repeat(64), B = "b".repeat(64), MAIN = "c".repeat(64);
const splitBlock = (data: object) => [fence + "arca-split", JSON.stringify(data), fence].join("\n");
const map = (over: Partial<ThreadMap> = {}): ThreadMap => ({
  threads: [
    { id: A, title: "Fix login", projectId: "p1", projectTitle: "Arca", folder: "/repo", ownWorktree: false, branch: "main", status: "working", files: ["src/auth.ts"] },
    { id: B, title: "Add docs", projectId: "p1", projectTitle: "Arca", folder: "/repo", ownWorktree: false, branch: "main", status: "idle", files: ["src/auth.ts"] },
  ],
  overlaps: [{ threads: [A, B], kind: "folder", files: ["src/auth.ts"] }],
  models: { routine: { provider: "codex", model: "gpt-6.2-sol" }, hard: { provider: "claudeAgent", model: "claude-opus-5-5" }, ui: { provider: "claudeAgent", model: "claude-sonnet-5-5" } },
  captain: [],
  ...over,
});
const thread = (id: string, title: string, extra: Partial<ChatThread> = {}): ChatThread => ({
  id, title, projectId: "p1", createdAt: at, updatedAt: at, provider: "codex", model: "gpt-6.2-sol",
  messages: [{ id: id + "-m", role: "assistant", markdown: `Reply in ${title}`, createdAt: at }], ...extra,
});

afterEach(() => { localStorage.clear(); vi.useRealTimers(); });

describe("the split proposal", () => {
  it("reads a trailing arca-split block, keeps the text before it and drops waits on later parts", () => {
    const md = "I'd split it.\n\n" + splitBlock({ title: "Ship login", tasks: [
      { title: "Backend", task: "Fix the token check", project: "Arca", kind: "routine" },
      { title: "UI", task: "Redo the form", project: "Arca", kind: "ui", after: [0, 0, 5] },
    ] });
    const read = readSplit(md, true);
    expect(read?.markdown).toBe("I'd split it.");
    expect(read?.split?.tasks.map((t) => [t.title, t.kind, t.after])).toEqual([["Backend", "routine", []], ["UI", "ui", [0]]]);
    expect(readSplit(md, false)).toEqual({ markdown: "I'd split it." });
    expect(readSplit(splitBlock({ title: "One", tasks: [{ title: "x", task: "y" }] }), true)).toBeNull();
    expect(readSplit(splitBlock({ title: "Bad", tasks: [{ title: "x", task: "" }, { title: "y", task: "z" }] }), true)).toBeNull();
    expect(readSplit("no block here", true)).toBeNull();
  });

  it("finds the project a part names, else the main chat's own, and never one without Git", () => {
    const projects = [{ id: "p1", title: "Arca", workspaceRoot: "/a", canWorktree: true }, { id: "p2", title: "Site", workspaceRoot: "/s", canWorktree: true },
      { id: "p3", title: "Notes", workspaceRoot: "/n", canWorktree: false }];
    expect(projectFor("site", projects)?.id).toBe("p2");
    expect(projectFor("", projects, "p1")?.id).toBe("p1");
    expect(projectFor("Notes", projects)).toBeNull();
    expect(overlapsOf(map(), B)).toEqual([{ threads: [A, B], kind: "folder", files: ["src/auth.ts"], other: A }]);
  });
});

it("both overlapping threads get the banner; moving, notifying and ignoring call the daemon", async () => {
  const threads = [thread(A, "Fix login"), thread(B, "Add docs")];
  const moveThreadToWorktree = vi.fn(async () => ({ worktreePath: "/wt/x", branch: "arca/x" }));
  const sendThreadNote = vi.fn(async () => ({ id: "n1", delivery: "held" as const }));
  render(<Chat data={fixtureData({ listChatThreads: async () => threads, readChatThread: async (id) => structuredClone(threads.find((t) => t.id === id)!),
    threadMap: async () => map(), moveThreadToWorktree, sendThreadNote })} />);
  for (const [mine, other] of [["Add docs", "Fix login"], ["Fix login", "Add docs"]] as const) {
    fireEvent.click(await screen.findByRole("button", { name: mine }));
    await screen.findByText(`Reply in ${mine}`);
    expect(await screen.findByText(`Another thread is editing these files too: ${other} · src/auth.ts`)).toBeTruthy();
  }
  const banner = screen.getByText(/Another thread is editing/).closest(".overlap-row") as HTMLElement;
  fireEvent.click(within(banner).getByRole("button", { name: labels.overlapNotify }));
  await waitFor(() => expect(sendThreadNote).toHaveBeenCalledWith(B, expect.stringContaining("src/auth.ts"), A));
  fireEvent.click(within(banner).getByRole("button", { name: labels.overlapMove }));
  await waitFor(() => expect(moveThreadToWorktree).toHaveBeenCalledWith(A));
  expect(await screen.findByText(labels.overlapMoved)).toBeTruthy();
  fireEvent.click(within(banner).getByRole("button", { name: labels.overlapIgnore }));
  expect(screen.queryByText(/Another thread is editing/)).toBeNull();
});

it("a thread in its own worktree with no shared file gets no banner", async () => {
  const quiet = map({ overlaps: [] });
  render(<Chat data={fixtureData({ listChatThreads: async () => [thread(A, "Fix login")], readChatThread: async () => thread(A, "Fix login"), threadMap: async () => quiet })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Fix login" }));
  await screen.findByText("Reply in Fix login");
  await act(async () => { await new Promise((r) => setTimeout(r, 20)); });
  expect(screen.queryByText(/Another thread/)).toBeNull();
});

it("the main chat shows the thread map on a click and starts a split only on the approval click", async () => {
  localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: MAIN }));
  const card = splitBlock({ title: "Ship login", tasks: [
    { title: "Backend", task: "Fix the token check", project: "Arca", kind: "routine" },
    { title: "Form", task: "Redo the login form", project: "Arca", kind: "ui", after: [0] },
  ] });
  let shown = map();
  const main = thread(MAIN, "Main chat", { messages: [{ id: "split-reply", role: "assistant", markdown: "Two parts.\n\n" + card, createdAt: at }] });
  const startCaptainSplit = vi.fn<NonNullable<DesktopData["startCaptainSplit"]>>(async (split) => {
    const run = { id: split.id, mainThreadId: MAIN, title: split.title, createdAt: at, replyId: null,
      tasks: split.tasks.map((t, i) => ({ title: t.title, emoji: null, projectId: t.projectId, provider: "codex", model: "gpt-6.2-sol", threadId: [A, B][i]!,
        status: i ? "waiting" as const : "running" as const, summary: null, commit: null, after: t.after, startedAt: at, endedAt: null, needsYou: i === 0, step: null })) };
    shown = map({ captain: [run] });
    return { run };
  });
  const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, _d, _s, _a, accepted) => {
    accepted?.(); return { id: "r2", role: "assistant", markdown: "ok " + text, createdAt: at };
  });
  const readCalls: string[] = [];
  render(<Chat data={fixtureData({
    listChatThreads: async () => [main, thread(A, "Fix login")], readChatThread: async (id) => { readCalls.push(id); return id === MAIN ? structuredClone(main) : thread(A, "Fix login"); },
    listProjects: async () => [{ id: "p1", title: "Arca", workspaceRoot: "/repo", canWorktree: true }],
    threadMap: async () => shown, startCaptainSplit, sendChatMessage,
  })} />);
  // The "Main chat" start button shows until the list loads; wait for the real row.
  await screen.findByRole("button", { name: "Fix login" });
  fireEvent.click(screen.getByRole("button", { name: "Main chat" }));
  expect(await screen.findByText("Two parts.")).toBeTruthy();
  expect(readCalls).toContain(MAIN);
  // Closed, the panel is one line with its counts.
  const panel = await screen.findByRole("region", { name: labels.mapTitle });
  const head = within(panel).getByRole("button", { expanded: false });
  expect(within(panel).getByText(`${labels.mapWorking} 1`)).toBeTruthy();
  expect(within(panel).getByText(`${labels.mapOverlaps} 1`)).toBeTruthy();
  expect(within(panel).queryByText("Fix login")).toBeNull();
  fireEvent.click(head);
  expect(within(panel).getByText("Fix login")).toBeTruthy();
  const split = await screen.findByRole("region", { name: labels.splitTitle });
  expect(screen.getByText("Two parts.")).toBeTruthy();
  expect(screen.queryByText(/arca-split/)).toBeNull();
  expect(within(split).getByText(/GPT-6\.2 Sol/)).toBeTruthy();
  expect(within(split).getByText(/Sonnet 5\.5/)).toBeTruthy();
  expect(startCaptainSplit).not.toHaveBeenCalled();
  const start = within(split).getByRole<HTMLButtonElement>("button", { name: labels.splitApprove.replace("{count}", "2") });
  await waitFor(() => expect(start.disabled).toBe(false));
  fireEvent.click(start);
  await waitFor(() => expect(startCaptainSplit).toHaveBeenCalledTimes(1));
  expect(startCaptainSplit.mock.calls[0]![0]).toMatchObject({ id: "split-split-reply", mainThreadId: MAIN, title: "Ship login", tasks: [
    { title: "Backend", projectId: "p1", kind: "routine", after: [] },
    { title: "Form", projectId: "p1", kind: "ui", after: [0] },
  ] });
  // The daemon picks the model; the card shows the parts it started right away.
  expect(startCaptainSplit.mock.calls[0]![0].tasks[0]).not.toHaveProperty("model");
  expect(await within(split).findByText(labels.needsYou)).toBeTruthy();
  expect(within(split).getByText(labels.split_waiting)).toBeTruthy();
  expect(within(split).queryByRole("button")).toBeNull();
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: labels.talkToArca });
  fireEvent.input(editor, { target: { value: "Split this in two" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(sendChatMessage).toHaveBeenCalled());
});

it("a steered note shows as a labelled note, and a held one waits above the composer", async () => {
  const t = thread(A, "Fix login", {
    messages: [{ id: "steer", role: "user", markdown: "auth.ts changed", createdAt: at, note: { fromTitle: "Add docs", kind: "note" } }],
    notes: [{ id: "n2", from: B, fromTitle: "Add docs", kind: "result", text: "Docs are done", createdAt: at, delivery: "held" }],
  });
  render(<Chat data={fixtureData({ listChatThreads: async () => [t], readChatThread: async () => structuredClone(t) })} />);
  fireEvent.click(await screen.findByRole("button", { name: "Fix login" }));
  expect(await screen.findByText(labels.noteFrom.replace("{title}", "Add docs"))).toBeTruthy();
  expect(screen.getByText("auth.ts changed").closest(".chat-bubble")).toBeNull();
  expect(screen.getByText(labels.resultFrom.replace("{title}", "Add docs") + labels["actionsUi.separator"] + labels.noteHeld)).toBeTruthy();
});

it("World draws a dashed line between two agents that overlap", () => {
  const agent = (id: string, title: string): WorldAgent => ({ id, title, model: "gpt-6.2-sol", provider: "codex", role: "builder", status: "working",
    startedAt: at, updatedAt: at, parentId: null, lastLine: "" });
  const { container } = render(<WorldFloor departments={[{ id: "p1", title: "Arca", agents: [agent(A, "Fix login"), agent(B, "Add docs")] }]}
    overlaps={map().overlaps} />);
  expect(container.querySelector(`.overlap-lines line[data-overlap="${A}:${B}"]`)).toBeTruthy();
  expect(screen.getByRole("button", { name: /Fix login.*Overlaps with Add docs/ })).toBeTruthy();
  const plain = render(<WorldFloor departments={[{ id: "p1", title: "Arca", agents: [agent(A, "Fix login")] }]} overlaps={map().overlaps} />);
  expect(plain.container.querySelector(".overlap-lines")).toBeNull();
});

it("Settings turns the busy-folder worktree default off through the daemon", async () => {
  const { GeneralSettings } = await import("../components/settings/GeneralSettings");
  const save = vi.fn(async (on: boolean) => ({ worktreeWhenBusy: on }));
  render(<GeneralSettings data={fixtureData({ captainSettings: { read: async () => ({ worktreeWhenBusy: true }), save } })} />);
  const toggle = await screen.findByRole<HTMLInputElement>("switch", { name: labels.saWorktreeWhenBusy });
  await waitFor(() => expect(toggle.checked).toBe(true));
  fireEvent.click(toggle);
  await waitFor(() => expect(save).toHaveBeenCalledWith(false));
  await waitFor(() => expect(toggle.checked).toBe(false));
});
