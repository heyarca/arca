import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { MemoryImportOffer, MemoryImportPanel } from "../components/MemoryImport";
import type { ImportSourceId, ImportStatus, MemoryImportData, SourceScan } from "../data/memoryImport";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const scan = (id: ImportSourceId, over: Partial<SourceScan> = {}): SourceScan => ({
  id, state: "ready", count: 12, bytes: 4096, labels: [], truncated: false, cloudOnly: 0, ...over,
});
const idle: ImportStatus = {
  state: "idle", sources: [], current: null, total: 0, indexed: 0, skipped: 0, unreadable: 0, extracted: 0, remaining: 0,
  error: null, notices: [], startedAt: 0,
};
function api(over: Partial<MemoryImportData> = {}, scans: Partial<Record<ImportSourceId, SourceScan>> = {}): MemoryImportData {
  return {
    scan: async (id) => scans[id] ?? scan(id, { state: "empty", count: 0, bytes: 0 }),
    status: async () => idle,
    start: vi.fn(async (sources) => ({ ...idle, state: "indexing", sources: sources ?? [], total: 12 }) as ImportStatus),
    cancel: vi.fn(async () => ({ ...idle, state: "canceled", indexed: 5, remaining: 3 }) as ImportStatus),
    slackConnectUrl: async () => "https://connect.example/slack",
    search: async () => [],
    ...over,
  };
}
const panel = (a: MemoryImportData, openLink = vi.fn(async () => {})) =>
  render(<LanguageProvider><MemoryImportPanel api={a} openLink={openLink} /></LanguageProvider>);
const row = (name: string) => screen.getByText(name).closest("li") as HTMLElement;

describe("bring in my memory", () => {
  it("lists what it found with counts, ticks the real ones, and imports exactly those", async () => {
    const memory = api({}, {
      obsidian: scan("obsidian", { count: 40, bytes: 2 * 1024 ** 2, labels: ["Mine"] }),
      drive: scan("drive", { count: 7, labels: ["me@example.com"] }),
      notes: scan("notes", { state: "ask", count: null, bytes: null }),
      agents: scan("agents", { count: 9 }),
      slack: scan("slack", { state: "connect", count: null, bytes: null }),
    });
    panel(memory);
    await screen.findByText("40 files · 2 MB · Mine");
    expect(within(row("Google Drive")).getByRole("checkbox")).toHaveProperty("checked", true);
    expect(within(row("Apple Notes")).getByRole("checkbox")).toHaveProperty("checked", true);
    expect(within(row("Slack")).getByRole("checkbox")).toHaveProperty("disabled", true);
    fireEvent.click(within(row("Google Drive")).getByRole("checkbox"));
    fireEvent.click(screen.getByRole("button", { name: en.miImport }));
    await waitFor(() => expect(memory.start).toHaveBeenCalledWith(["obsidian", "notes", "agents"]));
    expect(await screen.findByRole("progressbar")).toBeTruthy();
  });

  it("offers Connect Slack that opens the connect page, and ticks Slack once it is connected", async () => {
    let slack = scan("slack", { state: "connect", count: null, bytes: null });
    const openLink = vi.fn(async () => {});
    const memory = api({ scan: async (id) => (id === "slack" ? slack : scan(id, { state: "empty" })) });
    panel(memory, openLink);
    fireEvent.click(await screen.findByRole("button", { name: en.miConnectSlack }));
    await waitFor(() => expect(openLink).toHaveBeenCalledWith("https://connect.example/slack"));
    await screen.findByText(en.miSlackWaiting);
    slack = scan("slack", { state: "ready", count: null, bytes: null });
    await act(async () => { window.dispatchEvent(new Event("focus")); });
    await waitFor(() => expect(within(row("Slack")).getByRole("checkbox")).toHaveProperty("checked", true));
    expect(screen.queryByText(en.miSlackWaiting)).toBeNull();
  });

  it("says when macOS refused Notes, lets the person ask again, and skips it meanwhile", async () => {
    const ask = vi.fn(async (id: ImportSourceId, asking?: boolean) =>
      id === "notes" ? scan("notes", asking ? { state: "ready", count: 3, bytes: null } : { state: "denied", count: null, bytes: null }) : scan(id, { state: "empty" }));
    panel(api({ scan: ask }));
    await screen.findByText(en.miDenied);
    expect(within(row("Apple Notes")).getByRole("checkbox")).toHaveProperty("disabled", true);
    fireEvent.click(screen.getByRole("button", { name: en.miTryAgain }));
    await screen.findByText("3 notes");
    expect(ask).toHaveBeenCalledWith("notes", true);
  });

  it("shows progress, can stop, and keeps going with the documents that are left", async () => {
    let status: ImportStatus = { ...idle, state: "extracting", extracted: 2, remaining: 6, indexed: 8, total: 8 };
    const memory = api({ status: async () => status, cancel: vi.fn(async () => { status = { ...status, state: "canceled", remaining: 6 }; return status; }) });
    panel(memory);
    expect(await screen.findByText("Reading for people, projects and decisions · 2 of 8")).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("25");
    fireEvent.click(screen.getByRole("button", { name: en.miStop }));
    const more = await screen.findByRole("button", { name: "Keep reading (6)" });
    fireEvent.click(more);
    await waitFor(() => expect(memory.start).toHaveBeenCalledWith(undefined));
  });

  it("says why reading paused when no AI is connected, and reports skipped sources", async () => {
    const status: ImportStatus = { ...idle, state: "paused", error: "ai", remaining: 4, notices: [{ source: "notes", reason: "denied" }] };
    panel(api({ status: async () => status }));
    await screen.findByText(en.miPausedAi);
    expect(screen.getByText("Apple Notes · skipped because macOS didn't allow it.")).toBeTruthy();
  });

  it("offers itself on an empty Memory and stays away once the person says not now", async () => {
    const data = fixtureData({ memoryImport: api(), memoryIndex: async () => ({ ownerId: "me", entries: [], promises: [], decisions: [] }) });
    const { unmount } = render(<LanguageProvider><MemoryImportOffer data={data} /></LanguageProvider>);
    fireEvent.click(await screen.findByRole("button", { name: en.miNotNow }));
    expect(screen.queryByRole("region", { name: en.miTitle })).toBeNull();
    unmount();
    render(<LanguageProvider><MemoryImportOffer data={data} /></LanguageProvider>);
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole("region", { name: en.miTitle })).toBeNull();
  });

  it("does not offer itself again once an import has run, even with no people yet", async () => {
    const ran: ImportStatus = { ...idle, state: "paused", error: "ai", indexed: 30, remaining: 30 };
    const data = fixtureData({ memoryImport: api({ status: async () => ran }), memoryIndex: async () => ({ ownerId: "me", entries: [], promises: [], decisions: [] }) });
    render(<LanguageProvider><MemoryImportOffer data={data} /></LanguageProvider>);
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole("region", { name: en.miTitle })).toBeNull();
  });

  it("does not offer itself when Memory already has people", async () => {
    const entries = [{ id: "p1", kind: "person" as const, name: "Hana", lastAt: 1, role: null, org: null }];
    const data = fixtureData({ memoryImport: api(), memoryIndex: async () => ({ ownerId: "me", entries, promises: [], decisions: [] }) });
    render(<LanguageProvider><MemoryImportOffer data={data} /></LanguageProvider>);
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByRole("region", { name: en.miTitle })).toBeNull();
  });
});

describe("imported documents in Memory search", () => {
  it("shows what the import brought in when the person searches", async () => {
    const { MemoryWiki } = await import("../screens/MemoryWiki");
    const search = vi.fn(async () => [{ eventId: "e1", source: "obsidian" as const, title: "Pilot plan", path: "/Vault/Pilot.md", modifiedAt: 1, snippet: "We decided to launch the Pilot on Monday" }]);
    const data = fixtureData({
      memoryImport: api({ search }),
      memoryIndex: async () => ({ ownerId: "me", entries: [], promises: [], decisions: [] }), memorySearch: async () => ({ claims: [] }),
      memoryWritings: async () => ({ writings: [] }), memoryDays: async () => ({ days: [] }),
      memoryEntity: async (id: string) => ({ entity: { id, kind: "person" as const, name: id }, facts: [], history: [], owedBy: [], owedTo: [], events: [], links: [] }),
    });
    await act(async () => { render(<LanguageProvider><MemoryWiki data={data} /></LanguageProvider>); });
    await act(async () => { fireEvent.change(screen.getByRole("searchbox"), { target: { value: "launch the Pilot" } }); await new Promise((r) => setTimeout(r, 250)); });
    const list = screen.getByRole("navigation", { name: en.memorySearch });
    await within(list).findByText("Pilot plan");
    expect(within(list).getByText(en.miDocuments)).toBeTruthy();
    expect(within(list).getByText("We decided to launch the Pilot on Monday")).toBeTruthy();
    expect(search).toHaveBeenCalledWith("launch the Pilot");
    expect(within(list).queryByText(en.memoryNoMatches)).toBeNull();
  });
});
