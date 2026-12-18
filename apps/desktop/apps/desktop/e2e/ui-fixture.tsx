import { useEffect, useMemo } from "react";
import { App } from "../src/App";
import type { LocalViewData } from "../src/App";
import type { ChatThread, Meeting } from "../src/data/contract";
import type { ApprovalSummary, EventsPage, HarnessData, RunEvent, RunSummary } from "../src/data/harness";
import type { RecordingData, RecordingStatus } from "../src/data/recording";
import { fixtureData, identity, meeting, relayConnection, snapshot } from "../src/test/fixtures";

function fixture() {
  const meetingOne: Meeting = { ...meeting, summary: { ...meeting.summary, title: "Product planning", duration: 1890, meetingApp: "Google Meet" },
    summaryMarkdown: "## Launch priorities\nWe reviewed the prototype and agreed on the next release.\n\n- Keep the recording controls visible.\n- Test the account switch before shipping.\n\n> All content in this screen is synthetic.",
    decisions: ["Test the complete flow before release."],
    actionItems: [{ id: "synthetic-action", text: "Prepare the release checklist", assigneeName: "Example colleague", due: null, dueText: null, todoTaskUID: null, calendarEventID: null }],
    segments: [...meeting.segments, { ...meeting.segments[0]!, text: "I will share the updated checklist tomorrow.", speakerName: "Me", speakerKey: "speaker_0", channelRaw: "microphone", start: 42, end: 45 }],
  };
  const meetingTwo: Meeting = { ...meetingOne, summary: { ...meetingOne.summary, uid: "fixture-two", title: "Design handoff", sourceRaw: "voiceMemo", meetingApp: null, duration: 741, createdAt: "2026-11-25T09:00:00Z" } };
  const data = fixtureData({
    signInState: async () => snapshot({ status: "linked", identity }, { relayGeneration: 3, ownerGeneration: 1 }),
    restoreRelay: async () => ({ generation: 3, value: relayConnection }),
    // Synthetic optional engine fields (project, status, model) ride along the way the T3 engine adds them.
    listChatThreads: async () => ([
      { id: "fixture-main", title: "메인 관제", createdAt: "2026-11-26T13:30:00Z", updatedAt: "2026-11-26T13:30:00Z", messages: [
        { id: "mm1", role: "assistant", markdown: "Two workers are running. One push is waiting for your approval.", createdAt: "2026-11-26T13:30:00Z" },
      ] },
      { id: "fixture-chat", title: "Prepare the release", projectId: "arca-app", status: "running", model: "GPT-6.2 Sol", createdAt: "2026-11-26T13:00:00Z", updatedAt: "2026-11-26T13:00:02Z", messages: [
        { id: "m1", role: "user", markdown: "Help me plan the next Arca release.", createdAt: "2026-11-26T13:00:00Z" },
        { id: "m2", role: "assistant", markdown: "## Release checklist\n1. Review the recording controls.\n2. Confirm account isolation.\n3. Share the signed build.\n\nThe design handoff is ready for review.", createdAt: "2026-11-26T13:00:02Z" },
      ] },
      { id: "fixture-chat-2", title: "Notes from the design meeting", projectId: "arca-note", createdAt: "2026-11-25T09:00:00Z", updatedAt: "2026-11-25T09:00:00Z", messages: [] },
      { id: "fixture-chat-3", title: "Tidy the onboarding copy", projectId: "heyarca-web", createdAt: "2026-11-24T09:00:00Z", updatedAt: "2026-11-24T09:00:00Z", messages: [] },
    ] as ChatThread[]),
    listMeetings: async () => ({ generation: 3, value: { kind: "ready", meetings: [meetingOne.summary, meetingTwo.summary] } }),
    readMeeting: async (id) => ({ generation: 3, value: { kind: "ready", meeting: id === meetingTwo.summary.uid ? meetingTwo : meetingOne } }),
  });
  // The visual-only running scenario never reaches an account, provider, or microphone.
  if (new URLSearchParams(window.location.search).has("roomy-running")) {
    let finish: (() => void) | undefined;
    data.sendChatMessage = (_id, _text, onDelta) => new Promise((resolve) => {
      onDelta("Working on the synthetic task.");
      finish = () => resolve({ id: "fixture-reply", role: "assistant", markdown: "Done.", createdAt: "2026-11-26T13:01:00Z" });
    });
    data.sendFollowUp = async () => {};
    data.stopChatRun = async () => { finish?.(); };
  }
  data.talk = {
    prepare: async () => {}, recognize: async () => ({ text: "", language: "en" }),
    speak: async () => {}, stopVoice: async () => {}, onSpeaking: () => () => {},
  };
  // `?worktree-picker`: one project with local branches, for the new-chat base-branch picker.
  if (new URLSearchParams(window.location.search).has("worktree-picker")) {
    const lang = new URLSearchParams(window.location.search).get("lang");
    if (lang) localStorage.setItem("appLanguage", lang);
    data.listProjects = async () => [{ id: "arca-app", title: "arca-app", workspaceRoot: "/synthetic/arca-app", canWorktree: true }];
    data.projectBranches = async () => ({ current: "main", branches: ["main", "release", "feat/recording-fixes", "feat/worktree-base", "fix/sidebar-width", "fix/draft-reset", "chore/deps", "docs/readme", "hotfix/login"] });
  }
  // `?pinned-proof`: one project thread pinned, to see the sidebar fallback avatar next to the pet.
  if (new URLSearchParams(window.location.search).has("pinned-proof")) {
    const read = data.listChatThreads;
    data.listChatThreads = async (...args) => (await read(...args)).map((thread) => thread.id === "fixture-chat-2" ? { ...thread, pinned: true } : thread);
  }
  // Synthetic provider list in the shape GET /v3/chat/providers reports (listChatProviders).
  data.listChatProviders = async () => [
    { id: "claude", name: "Claude", available: true, subscription: false, authStatus: "authenticated", accessModes: ["approval-required"], models: [
      { id: "fable-5.2", name: "Fable 5.2", reasoningLevels: [{ id: "low", name: "Low" }, { id: "medium", name: "Medium", isDefault: true }, { id: "high", name: "High" }, { id: "xhigh", name: "Extra High" }, { id: "max", name: "Max" }], speedTiers: [{ id: "default", name: "Standard", isDefault: true }, { id: "priority", name: "Fast" }] },
      { id: "opus-5.5", name: "Opus 5.5", reasoningLevels: [{ id: "low", name: "Low" }, { id: "medium", name: "Medium" }, { id: "high", name: "High", isDefault: true }, { id: "max", name: "Max" }], speedTiers: [{ id: "default", name: "Standard", isDefault: true }, { id: "priority", name: "Fast" }] },
      { id: "sonnet-5.5", name: "Sonnet 5.5", reasoningLevels: [{ id: "low", name: "Low" }, { id: "medium", name: "Medium", isDefault: true }, { id: "high", name: "High" }], speedTiers: [] }] },
    { id: "codex", name: "Codex", available: true, authStatus: "authenticated", accessModes: ["approval-required"], models: [
      { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", reasoningLevels: [{ id: "low", name: "Low" }, { id: "medium", name: "Medium", isDefault: true }, { id: "high", name: "High" }], speedTiers: [{ id: "default", name: "Standard", isDefault: true }, { id: "priority", name: "Fast" }] },
      { id: "gpt-6.2-astra", name: "GPT-6.2 Astra", reasoningLevels: [{ id: "medium", name: "Medium" }, { id: "high", name: "High", isDefault: true }, { id: "xhigh", name: "Extra High" }], speedTiers: [] }] },
    { id: "antigravity", name: "Antigravity", available: true, authStatus: "authenticated", accessModes: ["approval-required"], models: [
      { id: "gemini-3-pro", name: "Gemini 3 Pro", reasoningLevels: [{ id: "low", name: "Low" }, { id: "high", name: "High", isDefault: true }], speedTiers: [] }] },
  ];
  let status: RecordingStatus = { phase: "idle", elapsedMs: 0, sessionId: null, generation: 1, recoverable: false };
  const recordingSubscribers = new Set<(s: RecordingStatus) => void>();
  function record(next: RecordingStatus) { status = next; for (const cb of recordingSubscribers) cb(status); return status; }
  const recording: RecordingData = {
    status: async () => status, subscribe: async (cb) => { recordingSubscribers.add(cb); return () => { recordingSubscribers.delete(cb); }; },
    start: async () => record({ ...status, phase: "recording", sessionId: "synthetic-recording", elapsedMs: 38000 }),
    pause: async () => record({ ...status, phase: "paused" }), resume: async () => record({ ...status, phase: "recording" }),
    stop: async () => { record({ ...status, phase: "finished" }); return "synthetic-recording"; }, recover: async () => "synthetic-recording",
  };
  const at = "2026-11-26T13:15:00Z";
  const approval: ApprovalSummary = { approvalId: "fixture-approval", runId: "fixture-run", state: "pending", action: { type: "gitPush", remote: "origin", branch: "feature/recording-controls", commit: "0123456789abcdef" }, expiresAt: "2027-01-01T00:00:00Z" };
  let run: RunSummary = { runId: "fixture-run", projectId: "synthetic-project", threadId: "fixture-thread", state: "awaitingApproval", lastEventSequence: 6, createdAt: at, updatedAt: at };
  const runEvents: RunEvent[] = [
    { sequence: 1, runId: run.runId, at, kind: { type: "userMessage", text: "Update the recording controls" } },
    { sequence: 2, runId: run.runId, at, kind: { type: "stateChanged", from: "queued", to: "running" } },
    { sequence: 3, runId: run.runId, at, kind: { type: "workflowStep", step: "test", status: "succeeded" } },
    { sequence: 4, runId: run.runId, at, kind: { type: "agentMessage", text: "The recording controls are ready. Tests pass and the changes are ready to push." } },
    { sequence: 5, runId: run.runId, at, kind: { type: "approvalRequested", approval } },
    { sequence: 6, runId: run.runId, at, kind: { type: "stateChanged", from: "running", to: "awaitingApproval" } },
  ];
  const callbacks = new Set<(p: EventsPage) => void>();
  const harness: HarnessData = {
    listRuns: async () => [{ run, title: "Update the recording controls" }, { run: { ...run, runId: "finished-run", state: "succeeded" }, title: "Review the meeting notes" },
      { run: { ...run, runId: "working-run", state: "running" }, title: "Port the color system" }],
    getRun: async (id) => id === "finished-run" ? { ...run, runId: id, state: "succeeded" } : run,
    subscribe: async (id, _cursor, cb) => { callbacks.add(cb); cb({ type: "snapshot", ownerGeneration: 1, run: id === "finished-run" ? { ...run, runId: id, state: "succeeded" } : run, events: id === run.runId ? runEvents : [] }); return () => { callbacks.delete(cb); }; },
    createRun: async () => { run = { ...run, state: "queued" }; return run; }, postMessage: async () => run,
    stopRun: async () => { run = { ...run, state: "stopped", lastEventSequence: run.lastEventSequence + 1 }; return run; },
    respondApproval: async (_id, request) => ({ ...approval, state: request.decision === "reject" ? "rejected" : "succeeded" }),
  };
  const now = new Date().toISOString();
  const localViews: LocalViewData = {
    day: { tracker: { enabled: true, permissionNeeded: false, intervalMinutes: 5, digestHour: 21 },
      summaries: [{ id: "design", appName: "Figma", minutes: 45, seconds: 2700, lastActiveAt: now }, { id: "editor", appName: "Editor", minutes: 25, seconds: 1500, lastActiveAt: now }], snapshots: 3, wrapUps: [] },
    memory: { nodes: [
      { id: "self", label: "Me", kind: "user", createdAt: now, source: "Synthetic fixture" },
      { id: "project", label: "Arca design", kind: "project", createdAt: now, source: "Synthetic fixture", text: "Bring the native desktop layouts into Arca." },
      { id: "preference", label: "Readable notes", kind: "preference", createdAt: now, source: "Synthetic fixture", text: "Keep the notes readable in both themes." },
    ], edges: [{ id: "self-project", a: "self", b: "project", strength: 1 }, { id: "project-preference", a: "project", b: "preference", strength: .7 }] },
    condition: { enabled: true, lastRefreshAt: now, phoneLink: { phoneSeen: true, relayedAt: now },
      today: { scores: { readiness: 72, stress: 36, sleep: 80 }, sleep: { asleepMinutes: 450, deepMinutes: 90, remMinutes: 100, coreMinutes: 260, awakenings: 1 }, meals: [], loggedCalories: 0, deepMeasures: [] } },
  };
  return { data, recording, harness, localViews };
}

export function UiFixture() {
  const values = useMemo(fixture, []);
  // For the screenshot only: opens a new chat in the project, picks "new worktree" and opens the branch list.
  useEffect(() => {
    if (!new URLSearchParams(window.location.search).has("worktree-picker")) return;
    const press = (selector: string, text?: string) => [...document.querySelectorAll<HTMLElement>(selector)]
      .find((el) => !text || el.getAttribute("aria-label")?.includes(text) || el.textContent === text)?.click();
    const steps = [() => press("button[aria-label^='New chat in'], button[aria-label$='에서 새 채팅']"), () => press(".runs-in [role=radio]:not([aria-checked=true]):not([disabled])"),
      () => press("button.git-branch")];
    let step = 0;
    const timer = setInterval(() => { if (step < steps.length) steps[step++]!(); else clearInterval(timer); }, 600);
    return () => clearInterval(timer);
  }, []);
  return <div data-fixture="arca-e2e-ui-fixture" className="ui-fixture-root"><App {...values} /></div>;
}
