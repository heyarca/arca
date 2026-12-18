// Synthetic Settings fixture. No provider, permission or OS calls.
import { createRoot } from "react-dom/client";
import { Profile } from "../src/screens/Profile";
import { useSignIn } from "../src/data/useSignIn";
import { requestSettingsSection } from "../src/data/settingsNav";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import type { AutoPolicy, AutoScope, AutoYesApi } from "../src/data/autoYes";
import { fixtureData, identity, snapshot } from "../src/test/fixtures";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(location.search);
const ko = params.get("lang") === "ko";
localStorage.setItem("appLanguage", ko ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
const phone = ko ? "업무용 iPhone" : "Work iPhone";
const mailbox = "dev@example.invalid";
const destination = "Codex / GPT-6.2 Sol";
const labels = [ko ? "받은편지함" : "Inbox", ko ? "전체 메일" : "All Mail"];
const choices: AutoScope[] = [
  { kind: "scribe", id: "local", label: "ElevenLabs Scribe (api.elevenlabs.io)" },
  { kind: "audioSync", id: "test-phone", label: phone },
  { kind: "draftSync", id: "test-phone", label: phone },
];
labels.forEach((_, index) => {
  const id = `mail-${index}`;
  const filter = index === 0 ? "inbox" : "allMail";
  choices.push({ kind: "gmailImport", id, group: "mail", label: mailbox, filter },
    { kind: "gmailAnalysis", id: `model-${index}`, group: "analysis", label: destination, requires: id, filter, metered: false });
});
let state: AutoPolicy = { profile: "demo", paused: false, revision: 0, selected: [], history: [] };
const autoYes: AutoYesApi = {
  read: async () => state,
  choices: async () => choices,
  update: async input => {
    const selected = input.op === "enable" ? input.choices : input.op === "disable" ? [] : state.selected;
    state = { ...state, revision: state.revision + 1, paused: input.op === "pause", selected,
      history: selected.map(scope => ({ at: 1797120000000, scope, event: "enabled" })) };
    return state;
  },
  excluded: async () => false,
  exclude: async (_, setting) => setting,
};
const data = fixtureData({
  signInState: async () => snapshot({ status: "linked", identity: { ...identity, email: mailbox } }),
  localMeetings: {
    autoYes, list: async () => ({ meetings: [], promises: [] }), automatic: async () => false, setAutomatic: async on => on,
    detail: async () => { throw new Error(); }, import: async () => "", retry: async () => "",
    deviceTransfer: { list: async () => ({ devices: [{ id: "test-phone", label: phone, available: true }], canPair: true, pairingCode: null }),
      start: async () => { throw new Error(); }, revoke: async () => { throw new Error(); }, allowOnce: async () => ({ queued: false }) },
  },
  gmailMemory: {
    status: async () => ({ mailbox, hasImports: false, filters: [{ id: "in", filter: "inbox", analysis: { id: "model", destination, metered: false } }] }),
    preview: async () => ({ ticket: "demo", rows: [
      { id: "one", mail: { sender: "Hana Kim", subject: ko ? "온실 파일럿 회의" : "Greenhouse pilot", snippet: ko ? "목요일 회의에서 설치 일정을 확인해요." : "Let's review the installation dates on Thursday.", date: 1797120000000 } },
      { id: "two", mail: { sender: "Studio", subject: ko ? "주간 뉴스" : "Studio newsletter", snippet: ko ? "이번 주 소식을 확인하세요." : "See the highlights from this week.", date: 1797110000000 } },
    ] }),
    cancel: async () => {}, import: async () => [], analyze: async () => [], remove: async () => ({ removed: 0 }),
  },
});
function Settings() {
  const signIn = useSignIn(data);
  return <Profile data={data} signIn={signIn} relay={null} initialSection="settings" />;
}
requestSettingsSection(params.get("page") === "mail" ? "memory" : "autoYes");
createRoot(document.getElementById("root")!).render(
  <AppearanceProvider><LanguageProvider><div className="fixture-frame"><Settings /></div></LanguageProvider></AppearanceProvider>,
);
