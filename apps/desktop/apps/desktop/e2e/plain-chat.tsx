// Proof fixture: a plain chat (no project folder) whose reply was only a question. The daemon sends
// leftover checkpoint turns and an unread-changes flag, as in the founder's screenshot; the chat
// must show no diff, undo or changed-files UI. Served by vite like long-chat.html; the screenshot in
// docs/ui-proof/plain-chat-no-diff was taken with vitest aliased to a stub (fixtures import it).
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { ChatThread } from "../src/data/contract";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const at = "2026-12-01T09:00:00Z";
const thread: ChatThread = { id: "plain", title: "Plan my day", createdAt: at, updatedAt: at, status: "idle",
  missingChanges: true, changes: [], checkpointTurns: [{ runId: "run-1", ordinal: 1 }],
  messages: [{ id: "q", role: "user", markdown: "Help me plan today", createdAt: at },
    { id: "a", role: "assistant", runId: "run-1", markdown: "Happy to. What are the two or three things that must get done today?", createdAt: at }] };
const data = fixtureData({
  listChatThreads: async () => [{ ...thread, messages: [] }], readChatThread: async () => thread,
  threadDiff: async () => ({ diff: "", repositories: [] }), openInEditor: async () => {}, revealInFinder: async () => {},
  previewRevert: async () => { throw new Error("no snapshot"); }, revertTurn: async () => ({ requestId: "r" }), revertStatus: async () => ({ status: "restored" }),
});
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", "en");
createRoot(document.getElementById("root")!).render(<App data={data} />);
const open = setInterval(() => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent?.includes(thread.title)); if (b) { clearInterval(open); b.click(); } }, 100);
