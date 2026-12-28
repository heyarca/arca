import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../App";
import type { ChatThread, FileEntry } from "../data/contract";
import { AUTO_PALETTE, diffTotals, findProjectLogo, iconColor, monogram, pickLogo, shortAgo } from "../data/threadCards";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;

it("picks one palette color per project id, the same every time and spread across the palette", () => {
  expect(iconColor("arca-app")).toBe(iconColor("arca-app"));
  expect(AUTO_PALETTE).toContain(iconColor("arca-app"));
  const used = new Set(Array.from({ length: 40 }, (_, i) => iconColor(`project-${i}`)));
  expect(used.size).toBeGreaterThanOrEqual(6);
  expect(AUTO_PALETTE).not.toContain("#ff6000");
});

it("makes a monogram from initials, one word's first letters, or one Hangul syllable", () => {
  expect(monogram("THE ZONE BIO")).toBe("ZB");
  expect(monogram("minsung.dev")).toBe("MD");
  expect(monogram("Crypto")).toBe("CR");
  expect(monogram("saju")).toBe("SA");
  expect(monogram("run-stall-check")).toBe("RS");
  expect(monogram("Arca 이전 빌드")).toBe("AR");
  expect(monogram("사주 리서치")).toBe("사");
  expect(monogram("  ")).toBe("#");
});

it("finds a logo by name and format, top level first, then the usual icon folders", async () => {
  expect(pickLogo(["README.md", "public/favicon.ico", "logo.png", "icon.svg"])).toBe("icon.svg");
  expect(pickLogo(["favicon.png", "apple-touch-icon.png"])).toBe("apple-touch-icon.png");
  expect(pickLogo(["logo-dark.png", "logo.svg"])).toBe("logo.svg");
  expect(pickLogo(["catalog.png", "iconography.md", "src/main.ts"])).toBeNull();
  const tree: Record<string, FileEntry[]> = {
    "": [{ path: "package.json", kind: "file" }, { path: "app", kind: "directory" }, { path: "public", kind: "directory" }, { path: "node_modules", kind: "directory", ignored: true }],
    public: [{ path: "public/robots.txt", kind: "file" }, { path: "public/favicon.svg", kind: "file" }],
    app: [{ path: "app/page.tsx", kind: "file" }],
  };
  const asked: string[] = [];
  const list = async (dir: string) => { asked.push(dir); if (!tree[dir]) throw new Error("missing"); return { entries: tree[dir]! }; };
  expect(await findProjectLogo(list)).toBe("public/favicon.svg");
  // Folders that are not there are never listed.
  expect(asked).toEqual(["", "public"]);
  expect(await findProjectLogo(async () => ({ entries: [{ path: "src", kind: "directory" }] }))).toBeNull();
});

it("shows compact ages and diff totals", () => {
  const now = Date.parse("2026-12-05T12:00:00Z");
  expect(shortAgo(now - 20_000, now, "en")).toBe("now");
  expect(shortAgo(now - 7 * 60_000, now, "en")).toBe("7m");
  expect(shortAgo(now - 5 * 3_600_000, now, "en")).toBe("5h");
  expect(shortAgo(now - 3 * 86_400_000, now, "ko")).toBe("3일");
  expect(shortAgo(now - 15 * 86_400_000, now, "en")).toBe("2w");
  expect(diffTotals([{ path: "a", additions: 40, deletions: 2 }, { path: "b", additions: 21, deletions: 1 }])).toEqual({ additions: 61, deletions: 3 });
  expect(diffTotals([])).toBeNull();
  expect(diffTotals([{ path: "a", additions: 0, deletions: 0 }])).toBeNull();
});

it("gives each thread two lines, what it is and where it stands, and leaves the rest to its tooltip", async () => {
  const at = new Date(Date.now() - 49 * 60_000).toISOString();
  const asked = new Date(Date.now() - 7 * 60_000).toISOString();
  const row = (id: string, title: string, extra: Partial<ChatThread>): ChatThread => ({ id, title, createdAt: at, updatedAt: at, messages: [], ...extra });
  render(<App data={fixtureData({
    listProjects: async () => [
      { id: "zone", title: "THE ZONE BIO", workspaceRoot: "/fixture/zone" },
      { id: "arca", title: "Arca", workspaceRoot: "/fixture/arca", projectIcon: { kind: "emoji", emoji: "🧡" } },
      { id: "site", title: "minsung.dev", workspaceRoot: "/fixture/site" },
    ],
    listFiles: async (scope) => ({ entries: scope === "project:site" ? [{ path: "favicon.png", kind: "file" as const }] : [], truncated: false }),
    markdownImageUrl: (src) => `https://fixture.invalid/${src}`,
    listChatThreads: async () => [
      row("a", "Arca Labs Dev Work", { projectId: "arca", status: "running", provider: "codex", model: "gpt-6.2-sol", branch: "ui/thread-cards",
        changes: [{ path: "x.ts", additions: 61, deletions: 3 }] }),
      row("b", "Content plan", { projectId: "zone", pendingRuntimeRequest: { kind: "command_approval", createdAt: asked }, provider: "claudeAgent" }),
      row("c", "Landing copy", { projectId: "site", provider: "claudeAgent", pullRequest: { number: 12, url: "https://example.com/12" } as ChatThread["pullRequest"] }),
      row("d", "Fresh result", { projectId: "site", latestRun: { id: "r", status: "completed", completedAt: at }, lastVisitedAt: "2026-12-01T09:00:00Z" }),
    ],
  })} />);
  const list = within(await screen.findByRole("region", { name: labels.recentChats }));
  await list.findByRole("button", { name: "Arca Labs Dev Work" });
  const lines = (name: string) => [...list.getByRole("button", { name }).querySelectorAll(".thread-meta > span:not(.visually-hidden)")].map((x) => x.textContent);
  const mark = (name: string) => list.getByRole("button", { name }).querySelector(".thread-mark")?.getAttribute("data-status") ?? null;
  expect(lines("Arca Labs Dev Work")).toEqual(["Arca", labels.threadStatusWorking]);
  // It has waited since it asked, not since the last activity.
  expect(lines("Content plan")).toEqual(["THE ZONE BIO", labels.threadStatusApproval, "7m"]);
  expect(lines("Landing copy")).toEqual(["minsung.dev", "PR #12", "49m"]);
  // A new result reads like any other thread; its dot and what a screen reader hears say that it is new.
  expect(lines("Fresh result")).toEqual(["minsung.dev", "49m"]);
  expect(within(list.getByRole("button", { name: "Fresh result" })).getByText(labels.threadStatusCompleted)).toBeTruthy();
  expect([mark("Content plan"), mark("Arca Labs Dev Work"), mark("Fresh result"), mark("Landing copy")]).toEqual(["approval", "working", "completed", null]);
  expect(list.getByRole("button", { name: "Arca Labs Dev Work" }).title).toBe("Arca Labs Dev Work ⌘2\nui/thread-cards · GPT-6.2 Sol · +61 −3");
  expect(list.getByRole("button", { name: "Landing copy" }).querySelector("img, .project-icon, .provider-logo")).toBeNull();
  // Waiting first, then working, then the rest.
  expect(within(list.getByRole("region", { name: labels.threads })).getAllByRole("button").map((b) => b.getAttribute("aria-label")).slice(0, 2))
    .toEqual(["Content plan", "Arca Labs Dev Work"]);

  // A project's icon is where one is picked: the one chosen, its own logo file, or a monogram.
  fireEvent.click(list.getByRole("button", { name: labels.projects }));
  const menu = within(screen.getByRole("menu", { name: labels.projects }));
  expect(menu.getByRole("menuitem", { name: "Arca" }).querySelector(".project-icon")?.textContent).toBe("🧡");
  expect(menu.getByRole("menuitem", { name: "THE ZONE BIO" }).querySelector(".project-icon[data-auto]")?.textContent).toBe("ZB");
  await waitFor(() => expect(menu.getByRole("menuitem", { name: "minsung.dev" }).querySelector("img.project-icon")?.getAttribute("src")).toBe("https://fixture.invalid/favicon.png"));
});
