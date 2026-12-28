// Visual proof for Notetaker → Recordings: the shared resizable split, a meeting note with
// a table (theme ink, no fade) and its diagram, and the PDF attachment chip and preview. Synthetic
// data only. Params: theme=light|dark, wiki, lang=en|ko, bullets (3–5 bullet TL;DR), share=ready|connect, audio (synthetic PCM playback), live (a recording in progress). The page prints the PDF
// through window.arcaPrintPdf when the capture script exposes it (Chromium's printToPDF, as Electron).
import { createRoot } from "react-dom/client";
import type { DiagramSpec, LocalDetail, LocalMeeting, LocalMeetings, MeetingSharing } from "../src/data/localMeetings";
import type { PrintedPdf } from "../src/data/contract";
import type { LiveRecordingStatus } from "../src/data/recording";
import { AppearanceProvider } from "../src/design/appearance";
import { LanguageProvider } from "../src/strings/language";
import { Library } from "../src/screens/Library";
import { fixtureData } from "../src/test/fixtures";
import { recordingAudioFixture } from "./recordings-audio-fixture";
import { recordingToolsFixture } from "./recording-tools-fixture";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(window.location.search);
localStorage.setItem("appLanguage", params.get("lang") === "ko" ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
const at = Date.UTC(2026, 11, 2, 14, 30);
const meeting: LocalMeeting = {
  id: "uk-ax", createdAt: at, phase: "complete", provider: "claudeAgent", model: "claude-opus-5-5",
  durationMs: 41 * 60_000, transcriptionMs: 0, notesMs: 0, error: null,
  segments: [{ startMs: 0, endMs: 4000, text: "Synthetic transcript line.", channel: null }],
  notes: {
    title: "UK AX partnership — meeting log",
    tldr: params.has("bullets") ? [
      "Adam will introduce five London small businesses that could use AI operations help.",
      "Each first meeting checks where work or money is being lost and what the owner would change.",
      "A short diagnosis for each prospect comes before any proposal.",
      "Minsung sends the five diagnoses by Friday; Adam reviews them and contacts the first owner.",
      "No client has committed to a pilot or a fee yet.",
      "Estimated savings stay marked as hypotheses until a pilot is agreed.",
    ].map((line) => "- " + line).join("\n") : "Adam introduced five London small businesses that could use AI operations help. The first meeting should establish where work or money is being lost, what the owner would change, and what evidence would justify a pilot. No client has committed to a pilot or a fee.",
    decisions: ["Start with a short diagnosis for each prospect before any proposal.", "Adam makes the introductions; Minsung prepares the material."],
    promises: [
      { who: "Minsung", what: "Send Adam a short diagnosis for each of the five prospects", due: "2026-12-04", segment: 0, beneficiary: "Adam" },
      { who: "Adam", what: "Review the diagnoses and contact the first owner", due: "2026-12-05", segment: 0, beneficiary: "Minsung" },
    ],
    topics: [{ title: "Team meeting log", body: "## Actions before Friday\n\n| Owner | Deliverable |\n|---|---|\n| Minsung | Send Adam a short diagnosis for each of the five prospects. Mark estimated savings as hypotheses. |\n| Adam | Review the diagnoses against what he knows about the businesses, then contact the first owner. |\n| Minsung and Adam | Run the first discovery meeting together. |" }],
  },
};
const diagram: DiagramSpec = {
  kind: "owes", title: "Who owes what",
  nodes: [
    { id: "min", label: "Minsung", group: "Arca" },
    { id: "adam", label: "Adam", group: "Partner" },
    { id: "diag", label: "Five prospect diagnoses", ref: "promise:0" },
    { id: "intro", label: "Contact the first owner", ref: "promise:1" },
    { id: "rule", label: "Diagnosis before any proposal", ref: "decision:0" },
    { id: "meet", label: "First discovery meeting", ref: "topic:0" },
  ],
  edges: [
    { from: "min", to: "diag", label: "by Fri" }, { from: "diag", to: "adam", label: "review" },
    { from: "adam", to: "intro" }, { from: "rule", to: "diag" }, { from: "intro", to: "meet" },
  ],
};
const audio = params.has("audio") ? recordingAudioFixture(at) : null;
const rows: (LocalMeeting & { fixtureTitle?: string })[] = audio?.rows ?? [meeting, ...["Meeting recording", "Recording Dec 2, 14:18", "하루 정리 · 12월 1일", "12월 1일 AX 운영·가격 논의"].map((title, i) => ({ ...meeting, id: "r" + i, createdAt: at - (i + 1) * 3_600_000, notes: { ...meeting.notes!, title } }))];
const share: MeetingSharing = {
  state: async () => params.get("share") === "connect" ? { shared: null, recipients: [], slackChannel: null, autoSend: true, gmail: false, slack: false }
    : { shared: null, recipients: ["me@example.com"], slackChannel: "U0SELF", autoSend: true, gmail: true, slack: true },
  connect: async () => ({ url: "https://connect.example/gmail" }),
  approve: async () => { throw new Error("fixture: nothing is sent"); },
  settings: async () => ({ autoSend: true, recipients: "me", slackChannel: null }),
  setSettings: async (s) => s, slack: async () => ({ connected: true, me: "U0SELF", channels: [] }),
};
const meetingRows = rows.map((m) => ({ id: m.id, title: m.fixtureTitle ?? m.notes?.title ?? null, tldr: m.notes?.tldr ?? null, createdAt: m.createdAt,
  durationMs: m.durationMs, phase: m.phase, provider: m.provider, model: m.model }));
const api: LocalMeetings = {
  list: async () => ({ meetings: meetingRows, promises: [] }),
  library: async () => meetingRows,
  ...(audio ? { getAudio: audio.getAudio } : {}),
  detail: async (id): Promise<LocalDetail> => ({ meeting: rows.find((m) => m.id === id) ?? meeting, downloaded: 0, total: 0, diagram: id === meeting.id ? diagram : null }),
  import: async () => "", retry: async () => "", automatic: async () => true, setAutomatic: async (v) => v,
  redrawDiagram: async () => {}, share,
};
const print = (window as unknown as { arcaPrintPdf?: (html: string) => Promise<PrintedPdf> }).arcaPrintPdf;
const tools = params.has("tools") ? recordingToolsFixture(meeting) : null;
const data = fixtureData({ localMeetings: tools?.api ?? api, ...tools?.data, ...(print ? { printPdf: print } : {}) });
const live: LiveRecordingStatus | undefined = params.has("live") ? { phase: "recording", elapsedMs: 312_000, sessionId: "live", recoverable: false, generation: 1, systemAudio: true,
  live: { active: true, lines: [{ channel: "system", startMs: 288_000, endMs: 294_000, text: "Can we agree on the first owner today?" }, { channel: "mic", startMs: 296_000, endMs: 303_000, text: "Yes. I will send you the diagnosis by Friday." }],
    provisional: [{ channel: "system", startMs: 304_000, endMs: 311_000, text: "Then I will introduce you on" }] } } : undefined;
createRoot(document.getElementById("root")!).render(
  <AppearanceProvider><LanguageProvider><Library data={data} relay={null} openProfile={() => {}} startWiki={params.has("wiki")} recording={live} /></LanguageProvider></AppearanceProvider>,
);
