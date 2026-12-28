// Visual proof for the thread sidebar: a dozen synthetic threads across projects, some waiting, working,
// done or failed. The projects menu shows a real logo (Arca's app icon) and monograms for the rest.
// Params: lang=en|ko, theme=light|dark, only=<project id>. Serve with e2e/polish-1204.vite.config.ts
// (it aliases vitest for the shared fixtures).
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import arcaIcon from "../src/assets/arca-mac-icon.png";
import type { ChatProject, ChatThread } from "../src/data/contract";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const projects: ChatProject[] = [
  { id: "core", title: "CORE", workspaceRoot: "/fixture/core", pinned: true },
  { id: "arca", title: "Arca", workspaceRoot: "/fixture/arca", canWorktree: true },
  { id: "arca-next", title: "arca-next", workspaceRoot: "/fixture/arca-next" },
  { id: "zone", title: "THE ZONE BIO", workspaceRoot: "/fixture/thezonebio" },
  { id: "pouri", title: "Pouri", workspaceRoot: "/fixture/pouri" },
  { id: "cherie", title: "CherieXX", workspaceRoot: "/fixture/cherie" },
  { id: "consumer", title: "synthetic-consumer-test", workspaceRoot: "/fixture/consumer" },
  { id: "saju", title: "사주 리서치", workspaceRoot: "/fixture/saju" },
  { id: "crypto", title: "Crypto", workspaceRoot: "/fixture/crypto" },
  { id: "site", title: "minsung.dev", workspaceRoot: "/fixture/minsung-dev" },
];
const changes = (additions: number, deletions: number) => [{ path: "src/a.ts", additions, deletions }];
const done = (minutes: number) => ({ latestRun: { id: `r${minutes}`, status: "completed", completedAt: ago(minutes) }, lastVisitedAt: ago(minutes + 30) });
const t = (id: string, title: string, minutes: number, extra: Partial<ChatThread>): ChatThread =>
  ({ id, title, createdAt: ago(minutes + 600), updatedAt: ago(minutes), messages: [], ...extra });
const threads: ChatThread[] = [
  t("main", "메인 관제", 6 * 60, { provider: "claudeAgent", model: "claude-opus-5-5" }),
  t("content", "CONTENT CREATION - 전용 스레드", 7, { projectId: "core", provider: "claudeAgent", model: "claude-opus-5-5",
    pendingRuntimeRequest: { kind: "command_approval", createdAt: ago(7) }, status: "waiting" }),
  t("dev", "Arca Labs Dev Work", 1, { projectId: "arca", status: "running", provider: "codex", model: "gpt-6.2-sol", pinned: true,
    branch: "ui/thread-cards", worktreePath: "/fixture/wt/thread-cards", changes: changes(61, 3) }),
  t("yc", "YC / a16z 리서치", 3, { projectId: "arca-next", status: "running", provider: "claudeAgent", model: "claude-opus-5-5", changes: changes(7, 0) }),
  t("zone", "TheZoneBio — 전용 스레드", 0, { projectId: "zone", status: "starting", provider: "codex", model: "gpt-6.2-astra" }),
  t("admin", "Arca Administration", 49, { projectId: "arca", provider: "claudeAgent", model: "claude-sonnet-5-5", changes: changes(3, 1), ...done(12) }),
  t("pouri", "Pouri 전용", 30, { projectId: "pouri", provider: "claudeAgent", model: "claude-opus-5-5", ...done(30) }),
  t("saju", "사주리서치 결과 정리", 95, { projectId: "saju", provider: "codex", model: "gpt-6.2-sol",
    latestRun: { id: "rs", status: "failed", completedAt: ago(95) }, lastVisitedAt: ago(200) }),
  t("cherie", "AX Threads", 16, { projectId: "cherie", provider: "claudeAgent", model: "claude-opus-5-5", ...done(16), lastVisitedAt: ago(5) }),
  t("reel", "릴스 썸네일 정리", 4 * 60, { projectId: "site", provider: "claudeAgent", model: "claude-opus-5-5", interactionMode: "plan",
    hasActionableProposedPlan: true, latestRun: { id: "rp", status: "completed", completedAt: ago(240) }, lastVisitedAt: ago(200) }),
  t("consumer", "가상 소비자 테스트", 10 * 60, { projectId: "consumer", provider: "claudeAgent", model: "claude-opus-5-5", changes: changes(212, 48) }),
  t("crypto", "Crypto — 전용 스레드", 26 * 60, { projectId: "crypto", provider: "codex", model: "gpt-6.2-sol", pinned: true }),
  t("loose", "CHÉRIEXX AX · 슬랙 정리·요청 목록", 30 * 60, { provider: "claudeAgent", model: "claude-opus-5-5" }),
  t("later", "다음 주 IR 덱 손보기", 2 * 60, { projectId: "arca", provider: "claudeAgent", snoozedUntil: ago(-3 * 24 * 60), snoozedAt: ago(120) }),
];
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", params.get("lang") === "en" ? "en" : "ko");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
localStorage.setItem("arcaSidebarPrefs", JSON.stringify({ mainThread: "main", onlyProject: params.get("only") }));
const data = fixtureData({
  listProjects: async () => projects,
  listChatThreads: async () => threads,
  readChatThread: async (id) => ({ ...threads.find((row) => row.id === id)!, messages: [] }),
  manageChatThread: async () => {},
  listArchivedChatThreads: async () => [],
  editProject: async () => {},
  // Arca's folder holds its app icon; the other folders have none, so they get monograms.
  listFiles: async (scope) => ({ entries: scope === "project:arca" ? [{ path: "icon.png", kind: "file" as const }] : [], truncated: false }),
  markdownImageUrl: () => arcaIcon,
});
createRoot(document.getElementById("root")!).render(<App data={data} />);
const ready = setInterval(() => { if (document.querySelector(".thread-row")) { clearInterval(ready); setTimeout(() => document.body.setAttribute("data-ready", "1"), 600); } }, 100);
