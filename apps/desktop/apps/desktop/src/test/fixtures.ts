import { vi } from "vitest";
import type { AccountIdentity, DesktopData, Meeting, RelayConnection, SignInSnapshot, SignInState } from "../data/contract";
import { saveSpot } from "../data/places";

export const identity: AccountIdentity = {
  userId: "synthetic-user", organizationId: "synthetic-organization",
  email: "arca-test@example.invalid", name: null, plan: null, stats: null,
};
/** The My card's email line; the sidebar account chip repeats the email. */
export const inAccountCard = { selector: ".swift-profile-inset-detail" };
export const relayConnection: RelayConnection = {
  account: { login: "example-user" }, repository: { fullName: "example-user/meeting-fixture" },
};
export const meeting: Meeting = {
  summary: {
    uid: "fixture-meeting", title: "Synthetic planning session", createdAt: "2026-11-26T13:08:00Z",
    updatedAt: "2026-11-26T13:09:00Z", stateRaw: "saved", sourceRaw: "macMeeting", duration: 92, meetingApp: null,
  },
  segments: [{
    text: "범위를 확인했어요.", start: 11, end: 14, channelRaw: "systemAudio",
    speakerName: "Example colleague", speakerKey: "speaker_1", isFinal: true,
  }],
  roughMarkdown: null, enhancedMarkdown: null, summaryMarkdown: "**Example notes**", decisions: null, actionItems: null, omittedNoteSections: [],
};

/** The next <App> opens on the agent, as if the person had left it there; a first launch opens the Notetaker. */
export function startOnAgent() {
  saveSpot({ place: "agent", wiki: false, thread: null });
}

export function snapshot(state: SignInState = { status: "idle" }, fields: Partial<Omit<SignInSnapshot, "state">> = {}): SignInSnapshot {
  return { state, error: null, relayConfigured: true, relayGeneration: 0, revision: 0, ownerGeneration: 0, ...fields };
}

export function fixtureData(overrides: Partial<DesktopData> = {}): DesktopData {
  let current = snapshot();
  const merged: DesktopData = {
    signInState: async () => current,
    subscribeSignIn: async () => () => {},
    startSignIn: async () => ({ status: "waiting" }),
    checkSignIn: async () => {
      current = snapshot({ status: "linked", identity }, { revision: current.revision + 1 });
      return current.state;
    },
    cancelSignIn: async () => ({ status: "cancelled" }),
    signOut: async () => ({ status: "idle" }),
    restoreRelay: async () => ({ generation: 1, value: null }),
    startRelayAuthorization: async () => ({ generation: 2, value: {
      userCode: "ABCD-1234", verificationUrl: "https://fixture.invalid/authorize", intervalSeconds: 0, expiresInSeconds: 600,
    } }),
    disconnectRelay: async (generation) => ({ generation: generation + 1, value: null }),
    pollRelayAuthorization: async () => ({ generation: 2, value: { kind: "authorized", account: relayConnection.account } }),
    cancelRelayAuthorization: async () => ({ generation: 3, value: null }),
    listRepositories: async () => ({ generation: 2, value: [relayConnection.repository] }),
    confirmRepository: async () => ({ generation: 3, value: relayConnection }),
    listMeetings: async () => ({ generation: 3, value: { kind: "empty" } }),
    readMeeting: async () => ({ generation: 3, value: { kind: "missing" } }),
    listChatThreads: async () => [],
    createChatThread: async () => ({ id: "fixture-thread", title: "", createdAt: "2026-11-26T13:00:00Z", updatedAt: "2026-11-26T13:00:00Z", messages: [] }),
    sendChatMessage: async (_threadId, _text, onDelta) => {
      onDelta("Fixture reply.");
      return { id: "fixture-reply", role: "assistant", markdown: "Fixture reply.", createdAt: "2026-11-26T13:01:00Z" };
    },
    readChatThread: async (threadId) => ({ id: threadId, title: "", createdAt: "2026-11-26T13:00:00Z", updatedAt: "2026-11-26T13:01:00Z", messages: [] }),
    deleteChatThread: async () => {},
    copyMarkdownCode: async () => {},
    openMarkdownLink: async () => {},
    cloudProfile: async () => ({ displayName: "", headline: "", company: "", avatarUrl: "", companyUrl: null, sources: [] }),
    ...overrides,
  };
  // Without an explicit reader, read the thread back out of the (possibly
  // overridden) thread list, the way the native store round-trips it.
  return {
    ...merged,
    readChatThread: overrides.readChatThread ?? (async (threadId) => {
      const threads = await merged.listChatThreads();
      return threads.find(({ id }) => id === threadId)
        ?? { id: threadId, title: "", createdAt: "2026-11-26T13:00:00Z", updatedAt: "2026-11-26T13:00:00Z", messages: [] };
    }),
  };
}

/** BriefingState fixture matching the API-CONTRACT wire shape (synthetic values). */
export const briefingSettingsBase = {
  enabled: false, consentToModelProcessing: false, language: "en" as const, timezone: "Asia/Seoul",
  morningTime: "08:00", quietStart: "22:00", quietEnd: "07:00",
  deadlineNudges: true, notifications: true, interests: "hackathon, exhibitions",
  displayName: "Junho", weather: null,
  sources: [{ id: "src-1", label: "Example feed", url: "https://example.invalid/feed.xml", kind: "feed" as const }],
};

export function briefingState(overrides: Partial<import("../data/contract").BriefingState> = {}): import("../data/contract").BriefingState {
  return {
    revision: 7,
    settings: { ...briefingSettingsBase },
    nextScheduledAt: "2026-12-02T08:00:00+09:00",
    recentRuns: [
      { id: "run-1", kind: "morning", status: "delivered", createdAt: "2026-12-01T08:00:00+09:00", updatedAt: "2026-12-01T08:01:00+09:00", deliveredAt: "2026-12-01T08:01:00+09:00", reason: null, messageId: "brief-1" },
      { id: "run-2", kind: "deadline", status: "suppressed", createdAt: "2026-11-30T18:00:00+09:00", updatedAt: "2026-11-30T18:00:10+09:00", deliveredAt: null, reason: "no-content", messageId: null },
    ],
    settingsAudit: [{ at: "2026-12-01T09:00:00+09:00", revision: 7, fields: ["morningTime"] }],
    ...overrides,
  };
}

/** A briefings capability over mocks; records calls so tests assert the wire contract. */
export function briefingApi(state = briefingState()) {
  return {
    state: vi.fn(async (): Promise<import("../data/contract").BriefingState> => state),
    // The daemon answers a write with the new committed state: bumped revision, saved settings.
    saveSettings: vi.fn(async (expectedRevision: number, settings: import("../data/contract").BriefingSettings): Promise<import("../data/contract").BriefingState> =>
      ({ ...state, revision: expectedRevision + 1, settings })),
    locations: vi.fn(async (query: string): Promise<import("../data/contract").WeatherLocation[]> => query === "Yeouido"
      ? [{ name: "Yeouido", latitude: 37.52, longitude: 126.93 }] : []),
    run: vi.fn(async (commandId: string): Promise<import("../data/contract").BriefingRun> => {
      void commandId;
      return { id: "run-9", kind: "manual", status: "queued", createdAt: "2026-12-01T10:00:00+09:00", updatedAt: "2026-12-01T10:00:00+09:00", deliveredAt: null, reason: "busy-deferred", messageId: null };
    }),
    clearHistory: vi.fn(async (expectedRevision: number): Promise<import("../data/contract").BriefingState> =>
      ({ ...state, revision: expectedRevision + 1, settings: state.settings })),
  };
}
