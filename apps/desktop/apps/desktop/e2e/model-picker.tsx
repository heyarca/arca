// Proof fixture for the composer model picker: the founder-reported provider mix (many signed-out
// providers, every GPT model twice as Subscription and API, old generations). Served by vite;
// ?lang=ko|en and ?theme=light|dark. Screenshots go to docs/ui-proof/model-picker.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { ChatProvider, ChatThread } from "../src/data/contract";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
const at = "2026-12-01T09:00:00Z";
const thread: ChatThread = { id: "t", title: "Plan my day", createdAt: at, updatedAt: at, status: "idle",
  messages: [{ id: "q", role: "user", markdown: "Help me plan today", createdAt: at }, { id: "a", role: "assistant", markdown: "Happy to.", createdAt: at }] };
const levels = (ids: string[], def: string) => ids.map((id) => ({ id, name: id, isDefault: id === def }));
const sixLevels = levels(["low", "medium", "high", "xhigh", "max", "ultra"], "low");
const speeds = [{ id: "default", name: "Standard", isDefault: true }, { id: "priority", name: "Fast" }];
const gpt = (id: string, name: string, route: string) => ({ id: id + "-" + route.toLowerCase(), name: name + " · " + route, reasoningLevels: sixLevels, speedTiers: id.includes("sol") ? speeds : [] });
const claude = (id: string, name: string) => ({ id, name, reasoningLevels: levels(["low", "medium", "high", "max"], "high"), speedTiers: [] });
const off = (id: string, name: string, state: ChatProvider["state"]): ChatProvider => ({ id, name, driver: id, available: false, authStatus: "unauthenticated", state, accessModes: [], models: [{ id: id + "-m", name, reasoningLevels: [], speedTiers: [] }] });
const providers: ChatProvider[] = [
  { id: "codex", name: "Codex", driver: "codex", available: true, authStatus: "authenticated", state: "ready", accessModes: ["approval-required", "auto-accept-edits", "auto", "full-access"], defaultMode: "full-access", models: [
    gpt("gpt-6.2-sol", "GPT-6.2-Sol", "Subscription"), gpt("gpt-6.2-sol", "GPT-6.2-Sol", "API"), gpt("gpt-6.2-astra", "GPT-6.2-Astra", "Subscription"), gpt("gpt-6.2-astra", "GPT-6.2-Astra", "API"),
    gpt("gpt-6.1-terra", "GPT-6.1 Terra", "Subscription"), gpt("gpt-6.1-sol", "GPT-6.1-Sol", "Subscription"), gpt("gpt-6.1-sol", "GPT-6.1-Sol", "API"), gpt("gpt-6-astra", "GPT-6-Astra", "Subscription"), gpt("gpt-6-astra", "GPT-6-Astra", "API"),
    gpt("gpt-6-luna", "GPT-6-Luna", "API")] },
  { id: "claude", name: "Claude", driver: "claudeAgent", available: true, subscription: true, authStatus: "authenticated", state: "ready", accessModes: ["approval-required", "auto-accept-edits", "auto", "full-access"], defaultMode: "full-access", models: [
    claude("fable-5.2", "Fable 5.2"), claude("opus-5.5", "Opus 5.5"), claude("sonnet-5.5", "Sonnet 5.5"), claude("haiku-5.5", "Haiku 5.5"), claude("opus-4.1", "Opus 4.1")] },
  off("gemini", "Gemini", "signIn"), off("cursor", "Cursor", "install"), off("grok", "Grok", "install"), off("ollama", "Ollama", "install"), off("githubcopilot", "Copilot", "signIn"),
  off("opencode", "OpenCode", "install"), off("kiro", "Kiro", "install"), off("pi", "Pi", "install"), off("fx", "fx", "install"),
];
const data = { ...fixtureData({ listChatThreads: async () => [{ ...thread, messages: [] }], readChatThread: async () => thread }), listChatProviders: async () => providers };
localStorage.setItem("arcaAiSetupSeen", "dismissed");
localStorage.setItem("appLanguage", params.get("lang") ?? "en");
localStorage.removeItem("arcaThreadModel:new");
document.documentElement.dataset.appearance = params.get("theme") ?? "light";
createRoot(document.getElementById("root")!).render(<App data={data} />);
const open = setInterval(() => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent?.includes(thread.title)); if (b) { clearInterval(open); b.click(); } }, 100);
const pick = setInterval(() => { const b = document.querySelector<HTMLButtonElement>(".model-picker-button"); if (b && b.getAttribute("aria-expanded") === "false") { b.click(); } if (document.querySelector(".model-popover")) clearInterval(pick); }, 200);
