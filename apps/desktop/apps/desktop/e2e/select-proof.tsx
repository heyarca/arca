// Before/after proof for the BoardUI Select: Settings (Appearance, Recording & notes), the calendar event
// form and the to-do quick add, with real components and synthetic data, no daemon. The shot script
// opens or focuses a select. Params: scene=appearance|recording|calendar|todo, theme=light|dark, lang=en|ko.
import { createRoot } from "react-dom/client";
import { CalendarEventDraft } from "../src/components/CalendarEventDraft";
import { TodoList } from "../src/components/actions/TodoList";
import { Profile } from "../src/screens/Profile";
import { useSignIn } from "../src/data/useSignIn";
import { requestSettingsSection } from "../src/data/settingsNav";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import type { ChatProvider } from "../src/data/contract";
import type { CalendarEventApi } from "../src/data/calendarEvents";
import type { LocalMeetings, MeetingModel } from "../src/data/localMeetings";
import { fixtureData } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";
import "../src/styles/actions-place.css";

const params = new URLSearchParams(location.search);
const scene = params.get("scene") ?? "appearance";
const ko = params.get("lang") === "ko";
localStorage.setItem("appLanguage", ko ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
const unused = async (): Promise<never> => { throw new Error("unused"); };

const sol = { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", reasoningLevels: [], speedTiers: [] };
const providers: ChatProvider[] = [
  { id: "codex", name: "Codex", available: true, subscription: true, meetingGateway: false, meetingSubscription: true,
    authStatus: "authenticated", accessModes: [], models: [sol, { ...sol, id: "gpt-6.2-luna", name: "GPT-6.2 Luna" }] },
];
let noteModel: MeetingModel | null = { provider: "codex", model: sol.id };
const localMeetings: LocalMeetings = {
  model: async () => noteModel,
  setModel: async (choice) => (noteModel = choice),
  automatic: async () => true,
  setAutomatic: async (on) => on,
  list: async () => ({ meetings: [], promises: [] }),
  detail: unused, import: unused, retry: async () => "", resummarize: async () => false,
  share: {
    state: unused, approve: unused,
    settings: async () => ({ autoSend: false, recipients: "attendees", slackChannel: "C-team" }),
    setSettings: async (next) => next,
    slack: async () => ({ connected: true, me: "U-self", channels: [{ id: "C-team", name: "team" }, { id: "C-design", name: "design" }] }),
  },
};
const data = fixtureData({ localMeetings, listChatProviders: async () => providers, providerAction: async () => null });

function Settings() {
  const signIn = useSignIn(data);
  return <Profile data={data} signIn={signIn} relay={null} initialSection="settings" />;
}

const calendars: CalendarEventApi = {
  calendars: async () => ({ authorization: "fullAccess", calendars: [{ id: "cal-home", title: ko ? "개인" : "Personal" }, { id: "cal-work", title: ko ? "회사" : "Work" }] }),
  grantAccess: async () => ({ authorization: "fullAccess" }),
  create: unused, claim: async () => ({ status: "none" }), release: unused,
};
const draft = { calendarId: null, title: ko ? "온실 파일럿 킥오프" : "Greenhouse pilot kickoff", date: "2026-12-15",
  startTime: "10:00", endTime: "11:00", allDay: false, timeZone: "Asia/Seoul" };

function Scene() {
  if (scene === "calendar") return <div style={{ position: "relative", flex: 1 }}>
    <CalendarEventDraft api={calendars} initial={draft} onClose={() => {}} />
  </div>;
  if (scene === "todo") return <div style={{ flex: 1, padding: "32px 40px" }}>
    <TodoList todos={[]} now={new Date("2026-12-11T09:00:00+09:00")} loaded unavailable={false} canAdd completed={[]}
      onComplete={async () => {}} onSnooze={async () => {}} onDiscard={async () => {}} onReopen={async () => {}} onAdd={async () => {}} onOpen={() => {}} />
  </div>;
  return <Settings />;
}

requestSettingsSection(scene === "recording" ? "recording" : "appearance");
createRoot(document.getElementById("root")!).render(
  <AppearanceProvider><LanguageProvider><div className="fixture-frame"><Scene /></div></LanguageProvider></AppearanceProvider>,
);

// Ready once the scene's selects have their data.
const settled: Record<string, () => boolean> = {
  appearance: () => document.querySelectorAll(".swift-profile-section").length > 2,
  recording: () => Boolean(document.querySelector(".meeting-share-settings")) && !document.querySelector(".meeting-model-setting :is(select, button[aria-haspopup]):disabled"),
  calendar: () => Boolean(document.querySelector("[data-testid='calendar-review']")),
  todo: () => Boolean(document.querySelector(".todo-add")),
};
const ready = setInterval(() => {
  if (!settled[scene]?.()) return;
  clearInterval(ready);
  document.fonts.ready.then(() => setTimeout(() => { document.body.dataset.ready = "1"; }, 300));
}, 50);
