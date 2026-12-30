// Calendar UI against synthetic daemon replies only.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import type { AppId, ConnectionsData, Verdict } from "../src/data/connections";
import type { ChatMessage, ChatThread } from "../src/data/contract";
import { saveSpot } from "../src/data/places";
import { requestSettingsSection } from "../src/data/settingsNav";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../src/styles/swift-library.css";

type World = Partial<Record<AppId, Verdict | "throw" | "hang">>;
declare global { interface Window { __world: World; __opened: string[]; __sent: string[]; __openConnections: () => void } }
const params = new URLSearchParams(location.search);
const ko = params.get("lang") === "ko";
const scene = params.get("scene") ?? "card";
localStorage.setItem("appLanguage", ko ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
document.body.classList.toggle("card", scene === "card");
window.__world = JSON.parse(params.get("world") ?? "{}") as World; window.__opened = []; window.__sent = [];
const connections: ConnectionsData = async (action, { toolkit, attempt, cancel }) => {
  if (action === "disconnect") return window.__world[toolkit] = { state: "off", choice: { generation: "2", id: null } };
  if (action === "connect" && toolkit === "GOOGLECALENDAR") return { state: "pending", url: "https://connect.composio.dev/link/test" };
  if (action === "connect" && toolkit === "MACCALENDAR") return window.__world[toolkit] = { state: "on", choice: { generation: "1", id: toolkit } };
  const v = window.__world[toolkit];
  if (v === "throw") throw new Error("offline");
  if (v === "hang") return new Promise<Verdict>(() => {});
  return v ?? { state: attempt && !cancel ? "pending" : "unchecked" };
};
const openLink = async (url: string) => { window.__opened.push(url); };
const root = createRoot(document.getElementById("root")!);

{
  const at = new Date(Date.now() - 12 * 60_000).toISOString();
  const say = (id: string, role: ChatMessage["role"], markdown: string, more: Partial<ChatMessage> = {}): ChatMessage => ({ id, role, markdown, createdAt: at, runId: id, ...more });
  const ask = ko ? "내일 캘린더에 뭐 있어?" : "What's on my calendar tomorrow?";
  const needs = (ko ? "일정을 보려면 캘린더가 필요해요." : "I need your calendar for that.") + "\n\n```arca-connect\n{\"app\": \"GOOGLECALENDAR\"}\n```";
  const messages: ChatMessage[] = [say("u1", "user", ask), say("a1", "assistant", needs, { connectKey: "acace001-1234-5678-1234-123456789abc" })];
  if (params.get("stale") === "1") messages.push(say("later", "user", ko ? "이제 다른 질문이 있어요." : "I have another question."));
  const main: ChatThread = { id: "main", title: "Arca", isMain: true, createdAt: at, updatedAt: at, status: "idle", messages };
  saveSpot({ place: "agent", wiki: false, thread: null });
  const data = fixtureData({
    listChatThreads: async () => [structuredClone(main)],
    readChatThread: async () => structuredClone({ ...main, messages: [...messages] }),
    sendChatMessage: async (_id, text, onDelta) => {
      window.__sent.push(text);
      const reply = ko ? "내일은 10시에 파일럿 회의, 14시에 팀 점심이 있어요." : "Tomorrow you have the pilot review at 10:00 and team lunch at 14:00.";
      messages.push(say("u2", "user", text, { runId: "r2" }), say("a2", "assistant", reply, { runId: "r2" }));
      onDelta(reply);
      return messages.at(-1)!;
    },
    connections,
    openMarkdownLink: openLink,
  });
  window.__openConnections = () => {
    requestSettingsSection("connections");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: ",", metaKey: true, bubbles: true }));
  };
  root.render(<App data={data} />);
}
