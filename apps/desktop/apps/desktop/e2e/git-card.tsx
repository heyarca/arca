// Proof fixture for the git card chips. ?lang=ko|en &theme=light|dark &ahead=2 &behind=3
import { createRoot } from "react-dom/client";
import { ChangedFiles } from "../src/components/ChangedFiles";
import { LanguageProvider } from "../src/strings/language";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../src/styles/swift-chat.css";
import "../src/styles/chat-motion.css";

const params = new URLSearchParams(window.location.search);
localStorage.setItem("appLanguage", params.get("lang") ?? "en");
document.documentElement.dataset.appearance = params.get("theme") ?? "light";
const thread = { id: "t", title: "Fix save", createdAt: "then", updatedAt: "now", messages: [{ id: "r", role: "assistant" as const, markdown: "Fix the save button", createdAt: "now" }], changes: [{ path: "app.ts", additions: 2, deletions: 1 }] };
const status = { branch: "fix-save", head: "abc1234", ahead: Number(params.get("ahead") ?? 2), behind: Number(params.get("behind") ?? 3), upstream: true, remote: true, isDefault: false, files: ["app.ts"], pr: null, prText: true };
createRoot(document.getElementById("root")!).render(
  <LanguageProvider><ChangedFiles thread={thread} folder="/work" data={fixtureData({ threadGit: async () => status, runGit: async () => ({ kind: "pushed" }) })} /></LanguageProvider>,
);
