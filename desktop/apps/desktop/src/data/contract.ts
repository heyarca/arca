import { invoke } from "@tauri-apps/api/core";

export type AccountIdentity = {
  userId: string;
  organizationId: string;
  email: string;
  plan: string | null;
  stats: { sessionCount: number; audioHours: number } | null;
};

export type SignInState =
  | { status: "idle" | "starting" | "waiting" | "saving" | "cancelled" | "expired" }
  | { status: "linked"; identity: AccountIdentity };

export type NowCard = { title: string; subtitle: string; dueAt: string | null };
export type Person = { id: string; name: string; company: string | null; role: string | null };
export type CloudState = "notEnrolled" | "enrolled";

export type Scoped<T> = { generation: number; value: T };
export type RelayAccount = { login: string };
export type Repository = { fullName: string };
export type RelayConnection = { account: RelayAccount; repository: Repository };
export type DeviceAuthorization = {
  userCode: string;
  verificationUrl: string;
  intervalSeconds: number;
  expiresInSeconds: number;
};
export type DeviceFlowPoll =
  | { kind: "pending"; intervalSeconds: number }
  | { kind: "authorized"; account: RelayAccount };

export type AttachRefusal = "wrongAccount" | "publicRepository" | "revoked";
export type AttachState =
  | { status: "needsAuthorization" }
  | { status: "authorizing"; authorization: DeviceAuthorization }
  | { status: "choose"; account: RelayAccount; repositories: Repository[] }
  | { status: "confirm"; account: RelayAccount; repositories: Repository[]; repository: Repository }
  | { status: "attached"; connection: RelayConnection }
  | { status: "refused"; reason: AttachRefusal }
  | { status: "error" };

export type MeetingSummary = {
  uid: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  stateRaw: string;
  sourceRaw: string;
  duration: number;
  meetingApp: string | null;
};

export type MeetingSegment = {
  text: string;
  start: number;
  end: number;
  channelRaw: string;
  speakerKey: string | null;
  speakerName: string | null;
  isFinal: boolean;
};

export type Meeting = {
  summary: MeetingSummary;
  segments: MeetingSegment[];
  roughMarkdown: string | null;
  enhancedMarkdown: string | null;
  summaryMarkdown: string | null;
  decisions: string[] | null;
  actionItems: MeetingActionItem[] | null;
};

export type MeetingActionItem = {
  id: string | null;
  text: string;
  assigneeName: string | null;
  due: number | null;
  dueText: string | null;
  todoTaskUID: string | null;
  calendarEventID: string | null;
};

export type MeetingList =
  | { kind: "ready"; meetings: MeetingSummary[] }
  | { kind: "empty" }
  | { kind: "offline"; meetings: MeetingSummary[] | null };
export type MeetingRead =
  | { kind: "ready"; meeting: Meeting }
  | { kind: "missing" | "offline" };

export type ChatMessage = { id: string; role: "user" | "assistant"; markdown: string; createdAt: string };
export type ChatThread = { id: string; title: string; messages: ChatMessage[] };

export interface DesktopData {
  restoreSignIn(): Promise<SignInState>;
  startSignIn(): Promise<SignInState>;
  pollSignIn(): Promise<SignInState>;
  checkSignIn(): Promise<SignInState>;
  cancelSignIn(): Promise<SignInState>;
  signOut(): Promise<SignInState>;
  getCloudState(): Promise<CloudState>;
  enrollCloud(): Promise<CloudState>;
  getNow(): Promise<NowCard | null>;
  listPeople(): Promise<Person[]>;
  restoreRelay(): Promise<Scoped<RelayConnection | null>>;
  startRelayAuthorization(): Promise<Scoped<DeviceAuthorization>>;
  openRelayAuthorization(): Promise<void>;
  pollRelayAuthorization(): Promise<Scoped<DeviceFlowPoll>>;
  cancelRelayAuthorization(): Promise<Scoped<null>>;
  listRepositories(): Promise<Scoped<Repository[]>>;
  confirmRepository(expectedLogin: string, fullName: string): Promise<Scoped<RelayConnection>>;
  listMeetings(): Promise<Scoped<MeetingList>>;
  readMeeting(uid: string): Promise<Scoped<MeetingRead>>;
  listChatThreads(): Promise<ChatThread[]>;
  copyMarkdownCode(code: string): Promise<void>;
  openMarkdownLink(url: string): Promise<void>;
}

// Replace the invoke mapping with generated Specta commands when native wiring lands.
export const desktopData: DesktopData = {
  restoreSignIn: () => invoke("restore_sign_in"),
  startSignIn: () => invoke("start_sign_in"),
  pollSignIn: () => invoke("poll_sign_in"),
  checkSignIn: () => invoke("check_sign_in"),
  cancelSignIn: () => invoke("cancel_sign_in"),
  signOut: () => invoke("sign_out"),
  getCloudState: () => invoke("get_cloud_state"),
  enrollCloud: () => invoke("enroll_cloud"),
  getNow: () => invoke("get_now_card"),
  listPeople: () => invoke("list_people"),
  restoreRelay: () => invoke("restore_relay"),
  startRelayAuthorization: () => invoke("start_relay_authorization"),
  openRelayAuthorization: () => invoke("open_relay_authorization"),
  pollRelayAuthorization: () => invoke("poll_relay_authorization"),
  cancelRelayAuthorization: () => invoke("cancel_relay_authorization"),
  listRepositories: () => invoke("list_repositories"),
  confirmRepository: (expectedLogin, fullName) => invoke("confirm_repository", { expectedLogin, fullName }),
  listMeetings: () => invoke("list_meetings"),
  readMeeting: (uid) => invoke("read_meeting", { uid }),
  listChatThreads: () => Promise.resolve([]),
  copyMarkdownCode: (code) => invoke("copy_markdown_code", { code }),
  // The native wiring adds the validated opener. Never navigate from the WebView.
  openMarkdownLink: () => Promise.resolve(),
};

export function attachRefusal(error: unknown): AttachRefusal | null {
  if (typeof error !== "object" || !error || !("kind" in error)) return null;
  switch (error.kind) {
    case "wrongAccount": return "wrongAccount";
    case "publicRepository": return "publicRepository";
    case "invalidToken": return "revoked";
    default: return null;
  }
}
