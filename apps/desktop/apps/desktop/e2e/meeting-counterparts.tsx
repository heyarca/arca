// Visual proof for a finished meeting that asks whose voice one speaker was, and for a to-do that says who
// it is owed to. Synthetic data only: no daemon, account or microphone. Params: scene=voice|to, theme, lang.
import { createRoot } from "react-dom/client";
import type { LocalDetail, LocalMeeting, LocalMeetings } from "../src/data/localMeetings";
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
const say = (en: string, kr: string) => ko ? kr : en;

const asking = params.get("scene") !== "to";
const guest = say("Harper Cho", "박하준");
const quote = say("I'll ask how many chairs we can borrow and tell you by Friday.", "의자를 몇 개 빌릴 수 있는지 물어보고 금요일까지 알려 드릴게요.");
const meeting: LocalMeeting = {
  id: "synthetic", createdAt: Date.UTC(2026, 11, 21, 1), phase: "complete", provider: null, model: null,
  durationMs: 1_260_000, transcriptionMs: 1000, notesMs: 1000, error: null,
  participants: asking ? [] : [{ name: guest, email: null, source: "transcript", personId: "guest" }, { name: say("Juniper Lee", "이서연"), email: null, source: "transcript", personId: "other" }],
  segments: [
    { startMs: 2000, endMs: 5000, text: say("The stage has to be ready before noon.", "무대는 열두 시 전에 준비돼야 해요."), channel: "mic" },
    { startMs: 13_000, endMs: 18_000, text: quote, channel: "mic" },
  ],
  notes: {
    title: say("Autumn fair planning", "가을 축제 준비 회의"),
    tldr: say("The stage is set before noon, and the number of chairs is known by Friday.", "무대는 정오 전에 준비하고 의자 수는 금요일까지 확인하기로 했어요."),
    decisions: [], topics: [], promises: [
      { who: "", what: say("Send the stage plan", "무대 배치도 보내기"), due: null, segment: 0, beneficiary: null, receipt: "a", ownerConfirmed: true, to: { id: "guest", name: guest, me: false } },
      { who: guest, what: say("Ask how many chairs we can borrow", "빌릴 수 있는 의자 수 알아보기"), due: "2026-12-25", segment: 1, beneficiary: null, receipt: "b", ownerConfirmed: false, to: { id: "me", name: "Me", me: true } },
      { who: "", what: say("Book the parking lot", "주차장 예약하기"), due: null, segment: 0, beneficiary: null, receipt: "c", ownerConfirmed: true, to: null },
    ].slice(0, asking ? 0 : 3),
  },
};
const open = (dueLocalDate: string | null) => ({ seq: 1, status: "open", dueAt: null, dueLocalDate, dueTimezone: null });
const detail: LocalDetail = {
  meeting, downloaded: 0, total: 0, promiseStates: { a: open(null), b: open("2026-12-25"), c: open(null) },
  speakers: { revision: "1", editable: true, resplit: "ready", turns: [1, 2].map(number => ({ id: "voice-" + number, name: null, edited: false, fallback: "numbered" as const, number })) },
  voiceQuestion: asking ? { speakerId: "voice-2", number: 2, segment: 1, quote, candidates: [guest, say("Juniper Lee", "이서연")] } : null,
};
const row = { ...meeting, title: meeting.notes!.title, tldr: meeting.notes!.tldr };
const localMeetings: LocalMeetings = {
  list: async () => ({ meetings: [row], promises: [] }), library: async () => [row],
  detail: async () => detail, import: async () => "", retry: async () => "", automatic: async () => true, setAutomatic: async on => on,
  answerVoice: async () => true, choosePromiseSide: async () => true, renameSpeaker: async () => detail.speakers!,
};
createRoot(document.getElementById("root")!).render(
  <AppearanceProvider><LanguageProvider>
    <Library data={fixtureData({ localMeetings })} relay={null} openProfile={() => {}} />
  </LanguageProvider></AppearanceProvider>,
);
