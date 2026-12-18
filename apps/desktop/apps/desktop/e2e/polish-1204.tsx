// Visual proof for the 12/04 polish pass: a long markdown table in an assistant message, a run in
// flight (one "Working" row, no ghost "Sending…" avatar), the winter edge on the composer, and the
// "Other threads" card. Params: running, character=<id>, lang=en|ko. Needs the vitest stub alias
// (e2e/polish-1204.vite.config.ts) because the fixtures import vitest.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { ChatThread } from "../src/data/contract";
import { saveSeasonal } from "../src/data/season";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
const at = "2026-12-04T09:00:00Z";
const table = `I added your 13 active projects from your main T3 Code (\`~/.t3\`) to this workspace. The project list here now shows all of them, along with the tracked folders each one had.

| Project | Folder | Threads in old T3 |
| --- | --- | --- |
| Arca | \`~/Arca Labs/arca\` | 412 |
| CORE | \`~/orca/projects/CORE\` | 206 |
| Pouri | \`~/orca/projects/pouri\` | 46 |
| Crypto | \`~/orca/projects/crypto\` | 20 |
| CherieXX | \`~/orca/workspaces/cherie-teams-20261124\` | 14 |
| THE ZONE BIO | \`~/.superset/projects/thezonebio.com\` | 7 |
| Project Miami | \`~/.t3/projects/project-miami\` | 3 |
| saju, synthetic-consumer-test | \`~/Projects/synthetic-consumer-test\` | 1 each |

Everything else stayed in the old install.`;
const messages: ChatThread["messages"] = [
  { id: "q1", role: "user", markdown: "Move my projects over from the old T3.", createdAt: at },
  { id: "a1", role: "assistant", runId: "r1", markdown: table, createdAt: at },
  { id: "a2", role: "assistant", runId: "r1", markdown: "All 13 folders exist. Registering them now with their tracked folders.", createdAt: at },
];
const thread: ChatThread = { id: "polish", title: "Move projects", createdAt: at, updatedAt: at, status: params.has("running") ? "running" : "idle", messages };
const other: ChatThread = { id: "other", title: "Help me plan today. Ask me what's on my plate first, then give me a short plan.", createdAt: at, updatedAt: at, status: "idle", messages: [] };
const data = fixtureData({
  talk: { prepare: async () => {}, recognize: async () => ({ text: "", language: "en" }), speak: async () => {}, stopVoice: async () => {}, onSpeaking: () => () => {} },
  listChatThreads: async () => [{ ...thread, messages: [] }, { ...other }], readChatThread: async () => thread,
  stopChatRun: async () => {}, sendFollowUp: async () => {},
});
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", params.get("lang") === "ko" ? "ko" : "en");
if (params.get("character")) localStorage.setItem("arcaCharacterColor", params.get("character")!);
if (params.get("theme")) localStorage.setItem("arcaAppearance", params.get("theme")!);
saveSeasonal({ on: true, choice: "winter" });
createRoot(document.getElementById("root")!).render(<App data={data} />);
const open = setInterval(() => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent?.includes(thread.title)); if (b) { clearInterval(open); b.click(); } }, 100);
