import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { commands, events } from "../bindings";
import type { DesktopError, SignInStateChanged_Serialize, SignInState_Serialize } from "../bindings";

export type { AccountIdentity_Serialize as AccountIdentity } from "../bindings";
export type SignInState = SignInState_Serialize;
export type SignInSnapshot = SignInStateChanged_Serialize;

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
  signInState(): Promise<SignInSnapshot>;
  subscribeSignIn(invalidate: () => void): Promise<() => void>;
  startSignIn(): Promise<SignInState>;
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

async function unwrap<T>(promise: Promise<{ status: "ok"; data: T } | { status: "error"; error: DesktopError }>): Promise<T> {
  const result = await promise;
  if (result.status === "error") throw result.error;
  return result.data;
}

export const desktopData: DesktopData = {
  signInState: () => commands.signInState(),
  subscribeSignIn: async (invalidate) => events.signInStateChanged(getCurrentWebviewWindow()).listen(invalidate),
  startSignIn: () => unwrap(commands.startSignIn()),
  checkSignIn: () => unwrap(commands.checkAgain()),
  cancelSignIn: () => commands.cancelSignIn(),
  signOut: () => unwrap(commands.signOut()),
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
  copyMarkdownCode: async (code) => { await unwrap(commands.copyText(code)); },
  openMarkdownLink: async (url) => { await unwrap(commands.openExternalLink(url)); },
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
