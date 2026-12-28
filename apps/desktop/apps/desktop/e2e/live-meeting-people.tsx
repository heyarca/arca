// Visual proof for a running recording with its calendar event: the title, who was invited, naming
// an address, and the offer to connect a calendar. Synthetic data only: no daemon, account,
// calendar or microphone. Params: scene=people|access, theme=light|dark, lang=en|ko.
import { createRoot } from "react-dom/client";
import type { LiveEvent, LocalMeetings } from "../src/data/localMeetings";
import type { LiveRecordingStatus, RecordingController } from "../src/data/recording";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import { Library } from "../src/screens/Library";
import { fixtureData } from "../src/test/fixtures";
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

const event: LiveEvent = params.get("scene") === "access" ? { title: "", people: [], needsAccess: true } : {
  title: ko ? "가을 축제 준비 회의" : "Autumn fair planning",
  people: [
    { name: ko ? "이서연" : "Juniper Lee", email: "juniper@example.com" },
    { name: null, email: "rowan77@example.com" },
    { name: ko ? "박하준" : "Harper Cho", email: null },
  ],
  known: [ko ? "김도윤" : "Rowan Kim"],
};
const said = ko
  ? ["무대는 열두 시 전에 준비돼야 해요.", "의자를 몇 개 빌릴 수 있는지 물어볼게요."]
  : ["The stage has to be ready before noon.", "I'll ask how many chairs we can borrow."];
const recording: LiveRecordingStatus = {
  phase: "recording", elapsedMs: 65_000, generation: 1, sessionId: "synthetic", recoverable: false, systemAudio: true,
  live: { active: true, provisional: [], lines: [
    { channel: "mic", startMs: 2_000, endMs: 5_000, text: said[0]! },
    { channel: "system", startMs: 13_000, endMs: 15_000, text: said[1]! },
  ] },
};
const nothing = async () => {};
const control: RecordingController = { busy: false, issue: null, state: recording, isCurrent: true,
  start: async () => true, recover: nothing, pause: nothing, resume: nothing, stop: nothing, stopPrivate: nothing };
const unused = async (): Promise<never> => { throw new Error("not in this fixture"); };
const localMeetings: LocalMeetings = {
  list: async () => ({ meetings: [], promises: [] }), library: async () => [],
  detail: unused, import: unused, retry: unused, automatic: async () => false, setAutomatic: async (on) => on,
  liveEvent: { read: async () => event, name: nothing, grantAccess: nothing },
};
createRoot(document.getElementById("root")!).render(
  <AppearanceProvider><LanguageProvider>
    <Library data={fixtureData({ localMeetings })} relay={null} openProfile={() => {}} recording={recording} recordingControl={control} />
  </LanguageProvider></AppearanceProvider>,
);
