// Real Settings and Library, in-memory fixtures only.
import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import { saveSpot } from "../src/data/places";
import { meetingHandoffFixture } from "../src/test/meeting-handoff-fixture";
import { identity, snapshot } from "../src/test/fixtures";
import type { CloudReason, CloudStatus } from "../src/data/cloudMemory";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";
import "../src/design/screens.css";
import "../src/design/content.css";
import "../src/styles/swift-shell.css";

const params = new URLSearchParams(location.search);
const ko = params.get("lang") === "ko";
const scene = params.get("scene");
localStorage.setItem("appLanguage", ko ? "ko" : "en");
localStorage.setItem("arcaAppearance", params.get("theme") === "dark" ? "dark" : "light");
const reason = (params.get("reason") || null) as CloudReason | null;
const on = scene === "on" || scene === "recording" || reason === "offline";
const status: CloudStatus = { on, erasing: scene === "erasing", reason,
  lastSync: on ? Date.now() - 180000 : null, records: on ? 128 : 0, waiting: on ? 4 : 0 };
const { data } = meetingHandoffFixture({
  signInState: async () => snapshot(scene === "guest" ? { status: "idle" } : { status: "linked",
    identity: { ...identity, userId: scene === "card" ? "new-account" : identity.userId, name: ko ? "김서진" : "Alex Kim" } }),
  cloudMemory: {
    status: async () => status,
    enable: async () => { status.on = true; return { on: true }; },
    disable: async () => { status.on = false; return { on: false, erasing: false, reason: null }; },
    export: async () => "cancelled",
    reads: async () => ({ reads: [
      { at: "2026-12-23T08:01:00Z", who: "mac", why: "sync", count: 2 },
      { at: "2026-12-23T07:42:00Z", who: "device", why: "phone", count: 9 },
      { at: "2026-12-22T04:11:00Z", who: "web", why: "export", count: 106 },
    ] }),
  },
  memoryIndex: async () => ({ entries: [
    { id: "guest", name: ko ? "박지우" : "Jamie Park", kind: "person", lastAt: null, org: { id: "team", name: ko ? "디자인팀" : "Design" }, role: null },
  ], ownerId: "me", promises: [], decisions: [] }),
  memoryEntity: async () => { throw new Error("No fixture page"); },
});
const meetings = data.localMeetings!;
meetings.deviceOnly = async (_, deviceOnly) => ({ deviceOnly });
meetings.autoYes = { excluded: async () => false, exclude: async (_, value) => value,
  read: async () => ({ profile: "demo", paused: false, revision: 0, selected: [], history: [] }),
  choices: async () => [], update: async () => { throw new Error("No fixture policy"); } };
saveSpot({ place: "notetaker", wiki: scene === "card", thread: null });
localStorage.setItem("arcaAiSetupSeen", "dismissed");
const idle = async () => ({ phase: "idle" as const, elapsedMs: 0, sessionId: null, recoverable: false, generation: 0 });
createRoot(document.getElementById("root")!).render(<App data={data} recording={{
  status: idle, start: idle, pause: idle, resume: idle, stop: async () => null, recover: async () => "", subscribe: async () => () => {},
}} />);
