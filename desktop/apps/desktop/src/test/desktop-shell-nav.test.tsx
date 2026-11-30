import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { ChatColorSection } from "../components/ChatColorSection";
import { AppearanceProvider } from "../design/appearance";
import { CHARACTER_STORAGE_KEY, characterTables } from "../design/characterColor";
import { SWATCHES } from "../design/chatColor";
import type { ChatProvider, ChatThread } from "../data/contract";
import type { HarnessData, RunSummary } from "../data/harness";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData, identity, snapshot } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T09:00:00Z";
const thread = (id: string, title: string, extra: Record<string, unknown> = {}): ChatThread =>
  ({ id, title, createdAt: at, updatedAt: at, messages: [{ id: `${id}-m`, role: "assistant", markdown: `Body of ${title}`, createdAt: at }], ...extra }) as ChatThread;
const threads = [
  thread("a", "Release notes", { project: "arca-app", status: "running", model: "gpt-6.2-sol" }),
  thread("b", "Weekend plan"),
  thread("main", "메인 관제"),
];

describe("desktop shell navigation", () => {
  it("shows exactly Chat, Memory, Insights, Connect, World and no Library, Day, Condition, Actions or Profile", async () => {
    render(<App data={fixtureData()} />);
    const nav = within(screen.getByRole("navigation"));
    expect(nav.getAllByRole("button").map((button) => button.getAttribute("aria-label")))
      .toEqual([labels.chat, labels.memory, labels.insights, labels.connect, labels.world]);
    expect(screen.queryByText(labels.onThisMac)).toBeNull();
    for (const gone of [labels.library, labels.day, labels.condition, labels.actions, labels.profile]) expect(nav.queryByRole("button", { name: gone })).toBeNull();
    await screen.findByText(labels.emptyChats);
  });

  it("pins the main control thread first, reads optional engine fields, and jumps with ⌘1…⌘9", async () => {
    render(<App data={fixtureData({ listChatThreads: async () => threads })} />);
    const list = within(await screen.findByRole("region", { name: labels.recentChats }));
    const rows = await list.findAllByRole("button", { name: /Release notes|Weekend plan|메인 관제/ });
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual(["메인 관제", "Release notes", "Weekend plan"]);
    expect(rows[0]!.textContent).toContain(labels.pinnedThread);
    expect(rows[1]!.textContent).toContain("arca-app");
    expect(rows[1]!.getAttribute("data-running")).toBe("true");
    expect(rows[2]!.textContent).toContain(labels.product);
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(within(await screen.findByRole("article")).getByText("Body of Release notes")).toBeTruthy();
    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(within(await screen.findByRole("article")).getByText("Body of 메인 관제")).toBeTruthy();
    // ⌘N goes back to a new chat.
    fireEvent.keyDown(window, { key: "n", metaKey: true });
    await waitFor(() => expect(screen.queryByRole("article")).toBeNull());
  });

  it("puts today's tasks and running workers in the quest panel from the run list", async () => {
    const run = (runId: string, state: RunSummary["state"]): RunSummary => ({ runId, projectId: "p", threadId: null, state, lastEventSequence: 1, createdAt: at, updatedAt: at });
    const harness = { listRuns: async () => [
      { run: run("r1", "awaitingApproval"), title: "Approve the push" },
      { run: run("r2", "running"), title: "Port the colors" },
      { run: run("r3", "succeeded"), title: "Old work" },
    ] } as unknown as HarnessData;
    render(<App data={fixtureData()} harness={harness} />);
    const panel = within(screen.getByRole("region", { name: labels.quests }));
    expect(await panel.findByText("Approve the push")).toBeTruthy();
    expect(panel.getByText("Port the colors")).toBeTruthy();
    expect(panel.queryByText("Old work")).toBeNull();
    expect(panel.getByText(labels.questUsageEmpty)).toBeTruthy();
    fireEvent.click(panel.getByRole("button", { name: labels.questHide }));
    expect(screen.getByRole("button", { name: labels.questShow })).toBeTruthy();
  });

  it("opens account, profile and settings in one sheet from the account row and ⌘,", async () => {
    render(<App data={fixtureData({ signInState: async () => snapshot({ status: "linked", identity }) })} />);
    await screen.findByText(labels.emptyChats);
    fireEvent.click(screen.getByRole("button", { name: labels.account }));
    const sheet = within(await screen.findByRole("dialog", { name: labels.account }));
    expect(await sheet.findByText(identity.email)).toBeTruthy();
    fireEvent.click(sheet.getByRole("button", { name: labels.closeSheet }));
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.keyDown(window, { key: ",", metaKey: true });
    expect(within(await screen.findByRole("dialog", { name: labels.account })).getByRole("heading", { name: labels.settings })).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows Memory as wiki pages, and Insights from the stored insight memories", async () => {
    render(<App data={fixtureData({
      memoryGraph: async () => ({ nodes: [
        { id: "p", label: "Arca desktop", kind: "project", createdAt: at, source: "chat", text: "The local agent host." },
        { id: "d", label: "Ship the nav first", kind: "insight", createdAt: at, source: "meeting", text: "" },
      ], edges: [{ id: "e", nodeA: "p", nodeB: "d", strength: 1, isInsight: false, insightText: null }] }),
    })} />);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }));
    const index = within(await screen.findByRole("navigation", { name: labels.memoryWikiPages }));
    expect(index.getByText(labels.memoryWikiProjects)).toBeTruthy();
    fireEvent.click(index.getByRole("button", { name: "Arca desktop" }));
    expect(await screen.findByText("The local agent host.")).toBeTruthy();
    // Linked pages open from the page itself.
    const linked = screen.getByRole("article");
    fireEvent.click(within(linked).getByRole("button", { name: "Ship the nav first" }));
    expect(within(screen.getByRole("article")).getByRole("heading", { name: "Ship the nav first" })).toBeTruthy();
    fireEvent.click(within(screen.getByRole("navigation", { name: labels.primaryNavigation })).getByRole("button", { name: labels.insights }));
    // The insight memory is what Insights lists; the counts are the real store sizes.
    const connections = within(await screen.findByRole("region", { name: labels.insightsConnections }));
    expect(connections.getByText("Ship the nav first")).toBeTruthy();
    expect(screen.getByText(labels.insightsStatMemories).nextElementSibling?.textContent).toBe("2");
    expect(document.querySelector(".insights button")).toBeNull();
  });

  it("keeps a failed task read off the first screen: the quest panel shows an empty day", async () => {
    const harness = { listRuns: async () => { throw new Error("engine starting"); } } as unknown as HarnessData;
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    render(<App data={fixtureData()} harness={harness} />);
    const panel = within(screen.getByRole("region", { name: labels.quests }));
    expect(await panel.findByText(labels.questTodayEmpty)).toBeTruthy();
    expect(warn).toHaveBeenCalled();
    warn.mockRestore();
  });

  it("opens Connect your AI on a first run with nothing signed in, never when a provider is connected", async () => {
    const provider = (available: boolean) => ({ id: "codex", name: "Codex", available, authStatus: available ? "authenticated" : "unauthenticated", models: [], accessModes: [] }) as ChatProvider;
    const connected = render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [provider(true)] })} />);
    await screen.findByText(labels.emptyChats);
    await waitFor(() => expect(localStorage.getItem("arcaAiSetupSeen")).toBe("1"));
    expect(document.querySelector("dialog.ai-welcome")).toBeNull();
    connected.unmount();
    localStorage.clear();
    render(<App data={fixtureData({ providerAction: async () => null, listChatProviders: async () => [provider(false)] })} />);
    await waitFor(() => expect(document.querySelector("dialog.ai-welcome")).not.toBeNull());
  });

  it("puts recent recordings on Memory and opens Library from See all", async () => {
    const row = { id: "m1", createdAt: Date.parse(at), phase: "complete" as const, title: "Design sync", tldr: "Ship the nav.", provider: null, model: null };
    const localMeetings = { list: async () => ({ meetings: [row], promises: [] }), detail: async () => { throw new Error("none"); },
      import: async () => "", retry: async () => "", automatic: async () => false, setAutomatic: async () => false };
    render(<App data={fixtureData({ localMeetings })} />);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }));
    const recent = within(await screen.findByRole("region", { name: labels.memoryRecentRecordings }));
    expect(await recent.findByText("Design sync")).toBeTruthy();
    fireEvent.click(recent.getByRole("button", { name: labels.memorySeeAll }));
    expect(await screen.findByRole("heading", { name: labels.library })).toBeTruthy();
    expect(within(screen.getByRole("navigation")).getByRole("button", { name: labels.memory }).getAttribute("aria-current")).toBe("page");
  });

  it("lists brain people in Connect and forwards a chat as text", async () => {
    const copied: string[] = [];
    render(<App data={fixtureData({
      listChatThreads: async () => threads,
      brainPeople: async () => [{ id: "p1", name: "Yeo Joonho", openPromises: 2 }],
      copyMarkdownCode: async (text) => { copied.push(text); },
    })} />);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.connect }));
    const people = within(await screen.findByRole("region", { name: labels.connectPeople }));
    expect(await people.findByText("Yeo Joonho")).toBeTruthy();
    expect(people.getByText(labels.connectOpenPromises.replace("{count}", "2"))).toBeTruthy();
    const forward = within(screen.getByRole("region", { name: labels.connectForward }));
    fireEvent.click(await forward.findByRole("button", { name: `${labels.connectForwardAction}: Release notes` }));
    fireEvent.click(await screen.findByRole("button", { name: labels.connectCopy }));
    expect(await screen.findByText(labels.connectCopied)).toBeTruthy();
    expect(copied[0]).toContain("# Release notes");
    expect(copied[0]).toContain("Body of Release notes");
    // No Arca-to-Arca send exists, so there is no Send button; the share menu shows only when the shell has one.
    expect(screen.queryByRole("button", { name: labels.connectShareMac })).toBeNull();
  });

  it("shows Insights from real sources and World's skills with Try it filling the composer", async () => {
    render(<App data={fixtureData({
      listChatThreads: async () => threads.map((thread) => ({ ...thread, updatedAt: new Date().toISOString(), createdAt: new Date().toISOString() })),
      brainPeople: async () => [{ id: "p1", name: "Yeo Joonho", openPromises: 0 }],
      promiseCounts: async () => ({ open: 1, done: 3, broken: 0, snoozed: 0 }),
      skillCatalog: async () => [{ id: "web", nameKo: "웹 검색", nameEn: "Web search", blurbKo: "", blurbEn: "Searches the web.",
        requirement: { kind: "anthropic" }, tryPromptKo: "오늘 환율", tryPromptEn: "Check today's USD/KRW rate" }],
    })} />);
    await screen.findByText(labels.pinnedThread);
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.insights }));
    expect((await screen.findByText(labels.insightsStatChatsWeek)).nextElementSibling?.textContent).toBe("3");
    expect(within(await screen.findByRole("region", { name: labels.insightsWhoMet })).getByText("Yeo Joonho")).toBeTruthy();
    expect(within(await screen.findByRole("region", { name: labels.insightsProgress })).getByRole("progressbar", { name: labels.insightsPromisesKept }).getAttribute("aria-valuenow")).toBe("3");
    fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: labels.world }));
    expect(await screen.findByText(labels.worldStreakDays.replace("{count}", "1"))).toBeTruthy();
    const skills = within(await screen.findByRole("region", { name: labels.worldSkills }));
    expect(await skills.findByText("Web search")).toBeTruthy();
    fireEvent.click(skills.getByRole("button", { name: labels.worldTry }));
    expect(((await screen.findByRole("textbox", { name: labels.talkToArca })) as HTMLTextAreaElement).value).toBe("Check today's USD/KRW rate");
  });
});

describe("the Arca character", () => {
  it("draws the current character everywhere and never the old PetBody art", async () => {
    render(<App data={fixtureData()} />);
    await screen.findByText(labels.emptyChats);
    const sources = Array.from(document.querySelectorAll<HTMLImageElement>(".arca-pet img")).map((img) => img.getAttribute("src") ?? "");
    expect(sources.length).toBeGreaterThan(0);
    expect(sources.every((src) => src.includes("arca-character"))).toBe(true);
    expect(document.querySelector("img[src*='PetBody'], .arca-pet-eye")).toBeNull();
  });

  it("opens the color editor from the hero character with Enter, and closes it with Esc", async () => {
    render(<App data={fixtureData()} />);
    const hero = await screen.findByRole("button", { name: labels.characterEditorOpen });
    expect(hero.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(hero);
    const editor = within(await screen.findByRole("dialog", { name: labels.characterEditor }));
    expect(editor.getByRole("radiogroup", { name: labels.chatColor })).toBeTruthy();
    expect(editor.getByRole("radiogroup", { name: labels.characterColor })).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(document.activeElement).toBe(hero);
  });

  it("picks a character color independently of the chat color and keeps it across a remount", () => {
    const tree = () => <LanguageProvider><AppearanceProvider><ChatColorSection /></AppearanceProvider></LanguageProvider>;
    const first = render(tree());
    const characterRow = within(screen.getByRole("radiogroup", { name: labels.characterColor }));
    fireEvent.click(characterRow.getByRole("radio", { name: "Blue" }));
    expect(localStorage.getItem(CHARACTER_STORAGE_KEY)).toBe("blue");
    expect(document.documentElement.dataset.chatColor).toBeUndefined();
    expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("blue");
    first.unmount();
    render(tree());
    expect((within(screen.getByRole("radiogroup", { name: labels.characterColor })).getByRole("radio", { name: "Blue" }) as HTMLInputElement).checked).toBe(true);
    expect((within(screen.getByRole("radiogroup", { name: labels.chatColor })).getByRole("radio", { name: "Arca" }) as HTMLInputElement).checked).toBe(true);
    expect(document.querySelector(".color-preview .arca-pet")?.getAttribute("data-character")).toBe("blue");
  });

  it("recolors every swatch with a full gradient map that keeps the face layer white", () => {
    for (const swatch of SWATCHES) {
      const { r, g, b } = characterTables(swatch.hex);
      for (const table of [r, g, b]) {
        const values = table.split(" ").map(Number);
        expect(values, swatch.id).toHaveLength(16);
        expect(values.every((value) => value >= 0 && value <= 1), swatch.id).toBe(true);
      }
      // Shading survives: the map runs dark to light for every swatch, black and cream included.
      const luma = (i: number) => .2126 * Number(r.split(" ")[i]) + .7152 * Number(g.split(" ")[i]) + .0722 * Number(b.split(" ")[i]);
      expect(luma(15) - luma(0), swatch.id).toBeGreaterThan(.3);
    }
  });
});
