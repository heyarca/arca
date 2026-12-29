// Visual proof for connecting Gmail, Google Calendar and Slack. Synthetic only: no daemon, no
// account, no sign-in page; the verdicts come from window.__world, which the capture script sets.
// Params: scene=card|chat|settings|share, app=GMAIL|GOOGLECALENDAR|SLACK (card), variant=row|chat,
// theme=light|dark, lang=en|ko, world=<json of verdicts by app: "throw" or "hang" too>. Served by vite with e2e/memory-write.vite.config.ts.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import { ConnectionCard } from "../src/components/connections/ConnectionCard";
import type { AppId, ConnectionsData, Verdict } from "../src/data/connections";
import type { ChatMessage, ChatThread } from "../src/data/contract";
import type { LocalMeeting, MeetingSharing } from "../src/data/localMeetings";
import { saveSpot } from "../src/data/places";
import { AppearanceProvider } from "../src/design/appearance";
import { requestSettingsSection } from "../src/data/settingsNav";
import { MeetingShareCard } from "../src/screens/MeetingShare";
import { LanguageProvider } from "../src/strings/language";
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
const base = (app: AppId): Verdict => ({ toolkit: app, state: "notConnected", otherAccounts: 0, canConnect: true });
const connections: ConnectionsData = {
  check: async app => { const v = window.__world[app]; if (v === "throw") throw new Error("offline"); if (v === "hang") return new Promise<Verdict>(() => {}); return v ?? base(app); },
  connect: async () => ({ url: "https://connect.composio.dev/link/test" }),
  disconnect: async () => { window.__world = {}; return { disconnected: true, atProvider: false }; },
  allowMacCalendar: async () => { window.__world.MACCALENDAR = { ...base("MACCALENDAR"), state: "connected", via: "mac", mac: "fullAccess" }; },
};
const openLink = async (url: string) => { window.__opened.push(url); };
const root = createRoot(document.getElementById("root")!);

if (scene === "card") {
  const app = (params.get("app") ?? "GOOGLECALENDAR") as AppId;
  root.render(<AppearanceProvider><LanguageProvider>
    <ConnectionCard api={connections} app={app} variant={params.get("variant") === "chat" ? "chat" : "row"} openLink={openLink} />
  </LanguageProvider></AppearanceProvider>);
} else if (scene === "share") {
  const meeting: LocalMeeting = { id: "m", createdAt: 0, phase: "complete", provider: null, model: null, segments: [], durationMs: 0, transcriptionMs: 0, notesMs: 0, error: null,
    notes: { title: ko ? "가을 축제 준비 회의" : "Autumn fair planning", tldr: ko ? "무대는 열두 시 전에 준비해요." : "The stage is ready before noon.", topics: [], decisions: [], promises: [] } };
  const sharing: MeetingSharing = { state: async () => ({ shared: null, recipients: ["juniper@example.com"], slackChannel: null, autoSend: true, gmail: Boolean(window.__world.GMAIL), slack: false, canConnect: true } as never),
    approve: async () => { throw new Error("not here"); }, settings: async () => ({ autoSend: true, recipients: "attendees", slackChannel: null }), setSettings: async s => s,
    slack: async () => ({ connected: false, me: null, channels: [] }) };
  root.render(<AppearanceProvider><LanguageProvider><div style={{ maxWidth: 520, padding: 16 }}>
    <MeetingShareCard api={sharing} meeting={meeting} openLink={openLink} connections={connections} />
  </div></LanguageProvider></AppearanceProvider>);
} else {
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
