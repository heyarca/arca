import type { AccountIdentity, DesktopData, Meeting, RelayConnection, SignInSnapshot, SignInState } from "../data/contract";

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
    memoryGraph: async () => ({ nodes: [], edges: [] }),
    cloudProfile: async () => ({ displayName: "", headline: "", company: "", avatarUrl: "", companyUrl: null, sources: [] }),
    connectCards: async () => [],
    peoplePage: async () => ({ people: [], nextOffset: null }),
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
