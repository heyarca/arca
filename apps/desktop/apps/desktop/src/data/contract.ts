import { Channel } from "@tauri-apps/api/core";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { commands, events } from "../bindings";
import type { ChatMessage as NativeChatMessage, ChatStreamFrame, ChatThread as NativeChatThread, DeviceAuthorization, DevicePoll, MeetingList_Serialize, MeetingRead_Serialize, Profile_Serialize, RelayConnection, RelayRepository, Scoped, SignInStateChanged_Serialize, SignInState_Serialize } from "../bindings";

import type { GestureReceipt, GestureRequest } from "./brain";
import type { MemoryClaim, MemoryDay, MemoryIndex, MemoryPage } from "./memory";
import type { LegacyArchiveData } from "./legacyArchive";
import type { ScreenAskData } from "./screenAsk";

export type { DeviceAuthorization, RelayConnection, Scoped } from "../bindings";
export type { Meeting_Serialize as Meeting, MeetingSummary_Serialize as MeetingSummary, TranscriptSegment_Serialize as MeetingSegment } from "../bindings";
export type { RelayError_Serialize as RelayError } from "../bindings";
export type MeetingList = MeetingList_Serialize;
export type MeetingRead = MeetingRead_Serialize;
export type Repository = RelayRepository;

export type { AccountIdentity_Serialize as AccountIdentity } from "../bindings";
export type SignInState = SignInState_Serialize;
export type SignInSnapshot = SignInStateChanged_Serialize;
export type CloudProfile = Profile_Serialize;

export type AttachState =
  | { status: "needsAuthorization" }
  | { status: "authorizing"; authorization: DeviceAuthorization }
  | { status: "listing"; account: RelayConnection["account"] }
  | { status: "choose"; account: RelayConnection["account"]; repositories: Repository[] }
  | { status: "confirm"; account: RelayConnection["account"]; repositories: Repository[]; repository: Repository }
  | { status: "attached"; connection: RelayConnection };

export type ChatQuestion = {
  id: string; header: string; question: string;
  options: { label: string; description?: string; value?: string }[];
  multiSelect?: boolean; required?: boolean; allowCustomAnswer?: boolean; initialAnswer?: string;
};
export type PendingQuestion = { requestId: string; questions: ChatQuestion[] };
export type ChatAnswers = Record<string, string | string[]>;
export type ApprovalDecision = "accept" | "acceptForSession" | "acceptAlways" | "decline" | "cancel";
/** A tool request waiting for the user's yes (T3 approval_request). `threadId` is set for a sub-agent's request. */
export type ChatApproval = {
  requestId: string; kind: string; runId?: string | null; appName?: string | null; prompt?: string | null; reason?: string | null;
  fullAccessOverride?: "ask_rule" | "provider_check" | null;
  options: { decision: ApprovalDecision; label?: string | null; warning?: string | null }[];
  threadId?: string; threadTitle?: string;
};
export type FollowUpMode = { type: "queue_after_active" } | { type: "steer_active"; targetRunId: string };
export type QueueAction = { type: "cancel" } | { type: "edit"; text: string } | { type: "send_now" } | { type: "reorder"; before: string | null };
/** A file picked, pasted or dropped into the composer; its bytes go up when the message is sent. */
export type ChatUpload = { type: "image" | "file"; name: string; mimeType: string; file: Blob; /** Long pasted text kept as a file; the agent reads it selectively. */ pasted?: boolean };
/** A file stored with a sent message (T3 ChatAttachment); `previewUrl` is the local copy before the server has it. */
export type ChatAttachment = { id: string; type: string; name: string; mimeType: string; sizeBytes: number; previewUrl?: string };
/** A plan the agent proposed in plan mode and is waiting to run. */
export type ProposedPlan = { id: string; runId?: string | null; markdown: string };
export type ThreadAction = { action: "rename"; title: string } | { action: "pin" | "unpin" | "archive" | "unarchive" }
  | { action: "visit"; opened?: boolean } | { action: "mark_unread" | "unsnooze" | "regenerate_title" }
  | { action: "settle"; expectedRunId?: string } | { action: "unsettle"; restoreUnsettledAt?: string | null }
  | { action: "snooze"; until: string } | { action: "auto_settle"; enabled: boolean }
  | { action: "pin_reorder" | "active_reorder"; orderKey: string };
/** The engine's shell state of a thread, as the sidebar rows carry it (absent on phone chats and old caches). */
export type ThreadLineage = { parentThreadId: string | null; relationshipToParent: "fork" | "subagent" | null; rootThreadId: string; sideChat?: boolean; workflowStep?: boolean };
export type ThreadRun = { id?: string; status: string; requestedAt?: string | null; startedAt?: string | null; completedAt?: string | null };
/** One little Arca on World's floor: a thread (or a sub-agent's child thread) and what it is doing. */
export type WorldAgent = {
  id: string; title: string; model: string | null; provider: string | null;
  role: "builder" | "reviewer" | "content" | "researcher" | "ops";
  status: "working" | "approval" | "failed" | "done" | "idle";
  startedAt: string | null; updatedAt: string | null; parentId: string | null; lastLine: string;
};
/** A project as a department; `title` is null for chats that belong to no project. */
export type WorldDepartment = { id: string; title: string | null; agents: WorldAgent[] };
/** An active thread on the thread map: where it works and which files it touched lately. */
export type MapThread = { id: string; title: string; projectId: string; projectTitle: string | null; folder: string; ownWorktree: boolean;
  branch: string | null; status: "working" | "blocked" | "idle"; files: string[] };
/** Two threads that collide: one folder without separate worktrees, or the same file. */
export type ThreadOverlap = { threads: [string, string]; kind: "folder" | "file"; files: string[] };
/** What kind of work it is; the daemon picks the model from it. */
export type WorkKind = "routine" | "hard" | "ui";
/** One piece of work in its own thread: a task the main chat handed off, or a part of an approved split. */
export type CaptainTask = { title: string; emoji: string | null; projectId: string; provider: string | null; model: string | null; threadId: string | null;
  /** "stopped": the person stopped it in its thread. */
  status: "waiting" | "running" | "done" | "failed" | "stopped"; summary: string | null; commit: string | null; after: number[];
  startedAt: string | null; endedAt: string | null;
  /** It waits for an answer or an approval in its thread. */
  needsYou: boolean;
  /** The newest thing it did, while it runs. */
  step: { type: ChatActivity["type"]; title?: string | null; detail?: string | null } | null };
/** `replyId`: the reply in the main chat that handed the task off; null for a split. */
export type CaptainRun = { id: string; mainThreadId: string; title: string; createdAt: string; replyId: string | null; tasks: CaptainTask[] };
export type ThreadMap = { threads: MapThread[]; overlaps: ThreadOverlap[]; captain?: CaptainRun[];
  /** The model each kind of work would run on now; a kind without one has nothing ready. */
  models?: Partial<Record<WorkKind, { provider: string; model: string }>> };
/** A note another thread (or Arca) sent this one; `delivery` says whether it reached the agent yet. */
export type ThreadNote = { id: string; from: string | null; fromTitle: string; kind: "note" | "result"; text: string; createdAt: string;
  delivery: "held" | "steered" | "with-message" };
export type SplitTaskInput = { title: string; task: string; projectId: string; kind: WorkKind; after: number[] };
/** Why Arca started a message itself. */
export type ArcaReason = { kind: "recording" | "morning" | "deadline" | "task"; title?: string; outcome?: "notes" | "transcript" | "done" | "failed" };
/** A thread whose message text matches a search (the engine's bounded thread search). */
export type ThreadSearchHit = { threadId: string; snippet: string; source?: "user" | "assistant" };
export type ChatMessage = NativeChatMessage & { revision?: string; runId?: string | null; delivery?: "sending" | "queued" | "steered"; attachments?: ChatAttachment[]; briefing?: BriefingMessageMeta;
  /** "arca": Arca sent this itself (the follow-up on unfinished asks), not the person. */
  sender?: "arca";
  /** Arca started this message; the reasons make the small line above it. */
  reasons?: ArcaReason[];
  /** In a task's thread: the instructions the main chat handed over. The person did not type them. */
  handedOff?: boolean;
  /** A note another thread sent, shown as a labelled note instead of the person's bubble. */
  note?: { fromTitle: string; kind: "note" | "result" } };
/** One thing the person asked in a chat message, tracked outside the model until it is kept, put off or dropped. */
export type ChatAsk = {
  id: string; threadId: string; messageId: string; action: string; doneWhen: string; quote: string;
  state: "open" | "kept" | "deferred" | "dropped";
  evidence: string | null; reason: string | null; missing: string | null;
  dueLocalDate: string | null; createdAt: number; overdue: boolean;
};
export type AskAction = { action: "done" | "drop" } | { action: "edit"; text: string };
export type ChatThread = Omit<NativeChatThread, "messages"> & {
  messages: ChatMessage[];
  nextScheduledAt?: string | null;
  activeRunId?: string | null;
  activeRunStartedAt?: string | null;
  pendingQuestions?: PendingQuestion[];
  pendingApprovals?: ChatApproval[];
  /** MCP servers the newest run needs a sign-in for (thread detail only). */
  mcpSignIns?: { server: string; noticeAt: string }[];
  /** Queued runs in delivery order (user messages only). */
  queuedRuns?: string[];
  /** The queue is paused (after Stop): nothing starts until it is resumed. */
  queueHeld?: boolean;
  /** How full the model's context window is (thread detail only). */
  contextUsage?: { usedTokens: number; maxTokens: number; autoCompact?: boolean } | null;
  /** The newest run ended on a provider usage limit; `resetAt` is when it frees up. */
  limitHit?: { runId: string; message?: string | null; resetAt?: string | null } | null;
  /** The run that ignored Stop; Force stop is offered for it. */
  stopUnresponsive?: string | null;
  reactions?: Record<string, import("./brain").ReactionEmoji>;
  missingChanges?: boolean;
  checkpointTurns?: { runId: string; ordinal: number }[];
  projectId?: string;
  provider?: string;
  model?: string;
  status?: string;
  lastActivity?: string;
  empty?: boolean;
  system?: boolean;
  /** The one ongoing chat with Arca, as the daemon has it. */
  isMain?: boolean;
  projectTitle?: string;
  options?: { id: string; value: string | boolean }[];
  accessMode?: string;
  /** The thread's work log: commands, file edits, searches, tools and sub-agents. */
  activity?: ChatActivity[];
  /** Files the agent changed in this thread. */
  changes?: { path: string; additions: number; deletions: number }[];
  /** Set when the thread runs in its own worktree. */
  worktreePath?: string | null;
  interactionMode?: "default" | "plan";
  pinned?: boolean;
  archived?: boolean;
  /** The newest proposed plan still waiting to run (thread detail only). */
  plan?: ProposedPlan | null;
  /** The reserved read-only Briefings conversation (`arca-briefings`); the daemon owns its content. */
  briefing?: boolean;
  latestRun?: ThreadRun | null;
  /** An approval or question the run waits on; `kind` is the engine's request kind. */
  pendingRuntimeRequest?: { kind: string; createdAt?: string | null; blocking?: boolean | null } | null;
  lastVisitedAt?: string | null;
  settledOverride?: "settled" | "active" | null;
  settledAt?: string | null;
  unsettledAt?: string | null;
  snoozedUntil?: string | null;
  snoozedAt?: string | null;
  /** False when this thread is never settled automatically. */
  autoSettle?: boolean;
  hasActionableProposedPlan?: boolean;
  lineage?: ThreadLineage;
  branch?: string | null;
  pullRequest?: { number: number; url: string } | null;
  pinOrderKey?: string | null;
  activeOrderKey?: string | null;
  blockedOnThreadWait?: boolean;
  /** Secret cards the agent is waiting on (thread detail only). */
  pendingSecrets?: import("./admin").PendingSecret[];
  /** What the person asked in this chat, in the order they asked it (thread detail only). */
  asks?: ChatAsk[];
  /** Notes other threads sent this one (thread detail only). */
  notes?: ThreadNote[];
  /** A new chat the daemon put in its own worktree because another thread works in the folder. */
  autoWorktree?: boolean;
};

/// Arca speaking first (`/v3/briefings*`): the saved settings, the newest events, and the messages
/// of the old Briefings chat. Reasons are technical codes the UI maps to strings in ./briefings.ts.
export type WeatherLocation = { name: string; latitude: number; longitude: number };
export type ApprovedSource = { id: string; label: string; url: string; kind: "feed" | "page" };
export type BriefingSettings = {
  /** On until the person turns it off. */
  enabled: boolean;
  /** null: the language of the chat. */
  language: "en" | "ko" | null;
  /** Empty: this Mac's. */
  timezone: string;
  morningTime: string;
  quietStart: string;
  quietEnd: string;
  deadlineNudges: boolean;
  notifications: boolean;
  interests: string;
  displayName: string;
  weather: WeatherLocation | null;
  sources: ApprovedSource[];
};
/** Something Arca may start a message about, and what became of it. */
export type ArcaEvent = {
  id: string;
  kind: ArcaReason["kind"];
  status: "waiting" | "said" | "quiet" | "dropped";
  /** Why it was not told, or why the last try failed. It can hold an engine's words: never show it as it is. */
  reason: string | null;
  createdAt: string;
  settledAt: string | null;
  messageId: string | null;
};
export type BriefingState = {
  revision: number;
  settings: BriefingSettings;
  /** The time zone the settings mean now. */
  zone: string;
  nextScheduledAt: string | null;
  /** Why the main chat's model cannot write first, or null when it can. */
  silent: "signedOut" | "cannotRun" | null;
  recent: ArcaEvent[];
  settingsAudit: { at: string; revision: number; fields: string[] }[];
  /** How many messages the old Briefings chat still holds. */
  oldMessages: number;
};
export type BriefingSource = {
  id: string;
  kind: "promise" | "memory" | "weather" | "web";
  title: string;
  excerpt: string;
  /** null for local records: the quote and date are the evidence, never a fabricated link. */
  url: string | null;
  fetchedAt: string;
  recordId: string | null;
};
export type BriefingMessageMeta = { id: string; kind: "morning" | "deadline" | "manual"; sources: BriefingSource[] };
export type TerminalSession = { write(data: string): void; resize(cols: number, rows: number): void; close(): void };
export type LocalServer = { url: string; port: number; processName: string | null; fromTerminal: boolean; fromAgent: boolean };
/** A project action (T3 `scripts`): `id` is null for a `t3.json` action not saved yet. */
export type ProjectAction = { id: string | null; name: string; command: string; icon: "play" | "test" | "lint" | "configure" | "build" | "debug";
  runOnWorktreeCreate: boolean; previewUrl: string | null; autoOpenPreview: boolean };
export type ProjectActions = { actions: ProjectAction[]; file: "missing" | "invalid" | "valid"; importable: ProjectAction[] };
/** A folder the chat works in (a T3 project). */
export type ProjectIcon = { kind: "emoji"; emoji: string } | { kind: "monogram"; text: string; color: string };
export type ChatProject = { id: string; title: string; workspaceRoot: string; canWorktree?: boolean; pinned?: boolean; projectIcon?: ProjectIcon | null; archived?: boolean;
  /** Project settings: the model and the place (folder or worktree) a new chat in this project starts with. */
  defaultModelSelection?: { instanceId: string; model: string } | null; defaultThreadEnvMode?: "local" | "worktree" | null };
export type ProjectChange = { title?: string; remove?: boolean; restore?: boolean; pinned?: boolean; projectIcon?: ProjectIcon; clearIcon?: boolean };
export type GitStatus = { prText: boolean; branch: string | null; head: string | null; remote: boolean; isDefault: boolean; upstream: boolean; ahead: number; behind: number; files: string[]; pr: string | null };
export type GitAction =
  /** An empty `message` lets the engine write it; `then` also pushes, or pushes and opens a PR. */
  | { kind: "commit"; branch: string; message: string; files: string[]; featureBranch: boolean; then?: "push" | "pr" }
  | { kind: "push"; branch: string }
  | { kind: "pull"; branch: string }
  | { kind: "switchBranch"; branch: string; name: string }
  | { kind: "createBranch"; branch: string; name: string }
  | { kind: "createPr"; branch: string; title: string; body: string }
  /** Creates a GitHub repository for a folder with no remote and pushes it; private unless `public`. */
  | { kind: "publish"; branch: string; repository: string; public: boolean };
export type GitIssue = "busy" | "updateRequired" | "otherStaged" | "ghMissing" | "credentials" | "nothing" | "filesChanged" | "branchChanged" | "noRemote" | "auth" | "rejected" | "message" | "title" | "branchName" | "branchExists" | "hasRemote" | "repositoryName" | "failed";
/** `remotes` are remote branches without a local one; switching to one checks it out as a tracking branch. */
/** The open pull request of a thread's branch (read-only view). */
export type PullRequestView = { number: number; repository: string; title: string; body: string; url: string | null; state: "open" | "closed" | "merged";
  isDraft: boolean; author: string | null; mergeability: "mergeable" | "conflicting" | "unknown"; additions: number; deletions: number; changedFiles: number;
  headBranch: string; baseBranch: string; reviewers: string[]; commentCount: number | null;
  checks: { name: string; status: "pending" | "action-required" | "success" | "failure" | "skipped" | "neutral" | "cancelled"; url: string | null; required: boolean }[];
  comments: { author: string | null; body: string; createdAt: string; path: string | null; reviewState: string | null; url: string | null }[] };
export type GitBranches = { current: string | null; branches: string[]; remotes?: string[];
  /** Project branches only: the project's other worktrees; `inUse` means a thread works in it. */
  worktrees?: { branch: string; path: string; inUse: boolean }[] };
/** `message` is the engine's own text for pull/switch failures (dirty tree, conflicts); shown as-is. */
export type GitResult = { error: GitIssue; message?: string } | { kind: "committed"; sha: string; pushed?: boolean; branch?: string | null; pr?: string | null } | { kind: "pushed" } | { kind: "pulled"; upToDate: boolean } | { kind: "switched"; branch: string } | { kind: "pr"; status: "opened_existing" | "created"; url: string | null } | { kind: "published"; url: string | null; repository: string | null };
export type RevertPreview = { checkpointId: string; latestRunId: string; files: string[]; possiblyCleaned?: string[] };
export type RevertStatus = "pending" | "restored" | "partial" | "failed" | "superseded";
export type ChatDiff = { diff: string; repositories: { name: string; relativePath: string; diff: string }[] };
/** A diff source of the thread's checkout beside its turns (T3's diff picker). */
export type ReviewSource = { kind: "working-tree" | "branch-range" } | { kind: "commit"; sha: string };
/** `title` names the source (the commit subject, or "Changes vs main"); `truncated` means the engine shortened it. */
export type ReviewDiff = ChatDiff & { truncated: boolean; title: string | null; baseRef: string | null };
export type BranchCommit = { sha: string; subject: string; committedAt: string };
export type DiffOptions = { ignoreWhitespace?: boolean };
/** One work-log row (T3's work log), streamed while a turn runs and stored on the thread. */
export type ChatActivity = {
  id: string;
  runId?: string | null;
  type: "command_execution" | "file_change" | "file_search" | "web_search" | "dynamic_tool" | "subagent" | "todo_list";
  /** A to-do list's steps, in order. */
  steps?: { text: string; status: "pending" | "running" | "completed" }[] | null;
  title?: string | null;
  status?: string | null;
  detail?: string | number | null;
  output?: string | null;
  /** A command printed output; `workOutput` reads it when the row opens. */
  hasOutput?: boolean | null;
  exitCode?: number | null;
  additions?: number | null;
  deletions?: number | null;
  childThreadId?: string | null;
  result?: string | null;
  startedAt?: string | null;
  completedAt?: string | null;
  /** A visual reply this tool published (T3 html_render); `renderHtml` reads its page. */
  htmlRender?: { id: string; title: string; height: number } | null;
};
/** One command's output, read on demand. `outputTruncated` means the engine sent only the first 256 KiB. */
export type WorkOutput = { output: string | null; outputTruncated: boolean; exitCode?: number | null; status?: string | null };
export type ChatSelection = {
  provider?: string;
  model?: string;
  title?: string;
  subscriptionOnly?: boolean;
  /** User explicitly selected this provider and model with usage billing visible. */
  allowMetered?: boolean;
  talkTurn?: boolean;
  reasoningLevel?: string;
  speed?: string;
  accessMode?: string;
  /** New chats only: the project folder to work in, and whether in the folder or a new worktree. */
  projectId?: string;
  workspace?: "folder" | "worktree";
  /** A new worktree starts from this local branch; unset means the project's current branch. */
  baseRef?: string;
  /** Reuses this existing worktree of the project (one `projectBranches` listed) instead of making one. */
  worktreePath?: string;
  /** "plan" asks for a plan first; the thread keeps the mode until it changes. */
  interactionMode?: "default" | "plan";
  /** Runs this proposed plan ("Run this plan"); the engine marks it done. */
  sourcePlanId?: string;
  /** Starts a fresh provider session without the earlier conversation (`/clear`). */
  freshContext?: boolean;
  /** New chats only: this becomes the main chat, or opens the one there is. */
  main?: boolean;
};
export type ChatOption = { id: string; name: string; isDefault?: boolean };
export type ChatModel = { isDefault?: boolean; id: string; name: string; reasoningLevels: ChatOption[]; speedTiers: ChatOption[]; meetingGateway?: boolean };
export type ChatUsageWindow = {
  id: string;
  label: string;
  usedPercent: number;
  resetsAt?: string;
};
export type ChatProvider = {
  id: string;
  name: string;
  available: boolean;
  authStatus: "authenticated" | "unauthenticated" | "unknown";
  customClaudeServer?: boolean;
  /** Native catalog verification for tool-free meeting notes through the local gateway. */
  meetingGateway?: boolean;
  /** Native subscription eligibility for meeting notes, separate from chat routing. */
  meetingSubscription?: boolean;
  usageWindows?: ChatUsageWindow[];
  models: ChatModel[];
  driver?: string;
  state?: "ready" | "disabled" | "install" | "signIn" | "checking" | "attention";
  message?: string;
  defaultMode?: string;
  setup?: { canAuthenticate: boolean; canInstall: boolean; documentationUrl?: string };
  /** The engine found a newer CLI it can update. */
  update?: { current?: string; latest?: string };
  /** The engine confirmed a subscription sign-in (not an API key); absent when the host cannot tell. */
  subscription?: boolean;
  reportedRuntimeModes?: string[];
  accessModes: string[];
};

/** One built-in skill (arca-skills catalog), bilingual. */
export type SkillEntry = {
  id: string; nameKo: string; nameEn: string; blurbKo: string; blurbEn: string;
  requirement: { kind: "none" | "anthropic" | "openAi" | "connector" | "screenRecording" };
  tryPromptKo: string | null; tryPromptEn: string | null;
};

/** Project skills detected in .agents/skills and their Claude Code link status. */
export type AgentSkillLinks = {
  partial?: boolean;
  truncated?: boolean;
  skills: { name: string; source: string; target: string; status: "ready" | "linked" | "conflict" }[];
};

/** Where the composer's `@` and `/` menus look: the open thread's folder, else the chosen project's. */
export type ComposerScope = { threadId?: string | null; projectId?: string | null; provider?: string | null };
export type ComposerFile = { path: string; kind: "file" | "directory" };
/** One file for the viewer. `text` is set for text files (first 2 MiB; `truncated` says it was cut). */
export type WorkspaceFile = { path: string; relativePath: string; kind: "text" | "image" | "pdf" | "binary"; text?: string; truncated: boolean; size: number; mtimeMs: number };
export type FileEntry = ComposerFile & { ignored?: boolean };
export type ContentMatch = { path: string; lineNumber: number; lineContent: string; matchRanges: { start: number; end: number }[] };
export type ContentSearch = { query: string; caseSensitive?: boolean; wholeWord?: boolean; regex?: boolean };
/** A provider's `/` commands and the skills a person may invoke, as the engine scanned them for the folder. */
export type ComposerCommands = {
  commands: { name: string; description?: string | null; hint?: string | null }[];
  skills: { name: string; label: string; description?: string | null }[];
};

export type ProviderAction = "enable" | "disable" | "refresh" | "sign-in" | "auth-status" | "install" | "install-status" | "cancel" | "respond" | "complete" | "logout" | "remove-method" | "update" | "uninstall" | "remove-instance";
export type SetupState = {
  phase: string; flowId?: string; authorizationUrl?: string; message?: string;
  methods?: { id: string; name: string }[];
  interaction?: { type: string; id: string; url?: string; userCode?: string; output?: string;
    requiresConsent?: boolean; acceptsCallback?: boolean; fields?: { name: string; label: string; secret: boolean }[] };
} | null;

export type LoginPhase = "starting" | "downloading" | "waiting" | "verifying" | "succeeded" | "cancelled" | "timedOut" | "failed";
export type ProviderLoginState = {
  id: number; driver: string; phase: LoginPhase;
  url?: string; code?: string; acceptsCode?: boolean; expiresAt?: number;
  reason?: "notInstalled" | "unsupported" | "exited" | "notSignedIn" | "downloadFailed" | "verificationFailed" | "installFailed";
  detail?: string; downloadPercent?: number;
};
/** Providers whose sign-in runs inside Arca when the host offers `providerLogin`. */
export const IN_APP_LOGIN_DRIVERS: readonly string[] = ["codex", "claudeAgent"];

export interface DesktopData {
  appInfo?: { version: string; buildSha?: string; buildDate?: string };
  talk?: import("../components/talk/session").TalkServices;
  localMeetings?: import("./localMeetings").LocalMeetings;
  /** POST /v3/gestures on the local Brain; absent where the host has none. */
  dispatchGesture?(request: GestureRequest): Promise<GestureReceipt>;
  /** "Bring in my memory": find the notes and files already on this Mac and import them into the local Brain. */
  memoryImport?: import("./memoryImport").MemoryImportData;
  gmailMemory?: import("./gmailMemory").GmailMemoryData;
  memorySequence?(): Promise<number>;
  memoryIndex?(): Promise<MemoryIndex>;
  memoryEntity?(id: string): Promise<MemoryPage>;
  memorySearch?(query: string): Promise<{ claims: MemoryClaim[] }>;
  memoryWritings?(): Promise<{ writings: MemoryClaim[]; highlights?: MemoryClaim[] }>;
  /** Forgets one saved writing by revoking its highlight evidence event; a stale revision fails. */
  forgetWriting?(claimId: string, expectedRevision: number): Promise<{ forgotten: true; revision: number }>;
  memoryDays?(before: string | null, offsetMinutes: number, lang?: string): Promise<{ days: MemoryDay[] }>;
  signInState(): Promise<SignInSnapshot>;
  subscribeSignIn(onState: (snapshot: SignInSnapshot) => void): Promise<() => void>;
  startSignIn(): Promise<SignInState>;
  checkSignIn(): Promise<SignInState>;
  cancelSignIn(): Promise<SignInState>;
  signOut(): Promise<SignInState>;
  restoreRelay(generation: number): Promise<Scoped<RelayConnection | null>>;
  startRelayAuthorization(generation: number): Promise<Scoped<DeviceAuthorization>>;
  pollRelayAuthorization(generation: number): Promise<Scoped<DevicePoll>>;
  cancelRelayAuthorization(generation: number): Promise<Scoped<null>>;
  listRepositories(): Promise<Scoped<Repository[]>>;
  confirmRepository(generation: number, expectedLogin: string, fullName: string): Promise<Scoped<RelayConnection>>;
  disconnectRelay(generation: number): Promise<Scoped<null>>;
  listMeetings(): Promise<Scoped<MeetingList>>;
  readMeeting(uid: string): Promise<Scoped<MeetingRead>>;
  answerQuestion?(thread: string, request: string, answers: ChatAnswers): Promise<void>;
  /** Sets a pending question aside so the agent goes on without an answer. */
  dismissQuestion?(thread: string, request: string): Promise<void>;
  /** Signs an MCP server in: `start` returns the page to approve on (null: already signed in); `complete` takes the address the browser landed on. */
  mcpSignIn?(thread: string, step: "start" | "complete", server: string, callbackUrl?: string): Promise<{ authorizationUrl: string | null; signedInAt: string | null }>;
  /** Answers a tool approval; `childThread` is the sub-agent thread that raised it. */
  respondApproval?(thread: string, request: string, decision: ApprovalDecision, childThread?: string): Promise<void>;
  /** Saves or declines a secret the agent asked for; the value goes to the engine and never into the thread. */
  answerSecret?(thread: string, item: string, answer: import("./admin").SecretAnswer): Promise<void>;
  /** Settings-side engine data (settings, usage, storage, shortcuts, secrets, project settings…). */
  admin?: import("./admin").AdminData;
  /** Electron-only: log folder, start at login, updates. */
  system?: import("./admin").SystemData;
  snapshots?: import("./snapshots").SnapshotData;
  /** "Ask about a screen": the global shortcut into a chat draft (the Electron shell). */
  screenAsk?: ScreenAskData;
  /** Read-only Swift Mac handoff, in the private Electron runtime only. */
  legacyArchive?: LegacyArchiveData;
  chatAlerts?: {
    enabled(): Promise<boolean>;
    setEnabled(value: boolean): Promise<void>;
    /** How many threads need the person now; the Dock badge shows it. */
    setAttention?(count: number): Promise<void>;
    onOpen(listener: (thread: string) => void): () => void;
    /** A finished or failed background recording; opens the Library item. Absent on older shells. */
    onOpenMeeting?(listener: (meetingId: string | null) => void): () => void;
    onQuestionsChanged(listener: (thread: string) => void): () => void;
  };
  /** Arca speaking first; absent where the host has no such routes. */
  briefings?: {
    state(): Promise<BriefingState>;
    /** Whole-settings write; the daemon rejects a stale `expectedRevision` with 409. */
    saveSettings(expectedRevision: number, settings: BriefingSettings): Promise<BriefingState>;
    /** Explicit location lookup (`GET /v3/briefings/locations?q=`); never called on the user's behalf alone. */
    locations(query: string): Promise<WeatherLocation[]>;
    /** The morning message now, whatever the hour. One event per `commandId`. */
    run(commandId: string): Promise<ArcaEvent>;
    /** Empties the old Briefings chat. */
    clearHistory(expectedRevision: number): Promise<BriefingState>;
  };
  /** Reviewed calendar events: writable calendars and one confirmed write per draft. */
  calendarEvents?: import("./calendarEvents").CalendarEventApi;
  /** World's agents: recent threads and their sub-agents, grouped by project (`GET /v3/chat/world`). */
  worldAgents?(): Promise<WorldDepartment[]>;
  /** Running, blocked and recently active threads and which of them collide (`GET /v3/chat/map`). */
  threadMap?(): Promise<ThreadMap>;
  /** Posts a short labelled note into another thread; it never starts work on its own. */
  sendThreadNote?(threadId: string, text: string, from?: string): Promise<{ id: string; delivery: ThreadNote["delivery"] }>;
  /** Gives a thread that shares its project folder its own new worktree (between runs only). */
  moveThreadToWorktree?(threadId: string): Promise<{ worktreePath: string; branch: string }>;
  /** Hands over the main chat this window remembers from before the daemon kept it, or null. The answer is the daemon's own choice. */
  claimMainChat?(threadId: string | null): Promise<{ threadId: string | null }>;
  /** Starts an approved captain split: one thread per part, each in a new worktree. */
  startCaptainSplit?(split: { id: string; mainThreadId: string; title: string; tasks: SplitTaskInput[] }): Promise<{ run: CaptainRun }>;
  /** Whether a new chat in a folder another thread works in gets its own worktree (default on). */
  captainSettings?: { read(): Promise<{ worktreeWhenBusy: boolean }>; save(on: boolean): Promise<{ worktreeWhenBusy: boolean }> };
  listChatThreads(): Promise<ChatThread[]>;
  importT3Providers?(): Promise<{ imported: string[]; attention?: { name: string; reason: string }[] }>;
  providerAction?(id: string, action: ProviderAction, input?: object): Promise<SetupState>;
  loginInTerminal?(driver: string): Promise<void>;
  /** Sign-in inside Arca for the drivers in IN_APP_LOGIN_DRIVERS; a host without it falls back to loginInTerminal. */
  providerLogin?: {
    /** `home`: a second account's folder (inside the home folder). */
    start(driver: string, home?: string): Promise<ProviderLoginState>;
    /** The CLI's own sign-out (Codex and Claude); true when it worked. */
    signOut?(driver: string, home?: string): Promise<boolean>;
    state(): Promise<ProviderLoginState | null>;
    cancel(): Promise<void>;
    /** A code pasted back from the browser (Claude). False: not accepted. */
    submitCode(code: string): Promise<boolean>;
  };
  /** Brings the Arca window to the front (after a sign-in finished in Terminal or the browser). */
  focusApp?(): Promise<void>;
  listChatProviders?(options?: { background?: boolean }): Promise<ChatProvider[]>;
  /** `messageId` is created at the first submit; a retry with the same id never queues it twice. */
  sendFollowUp?(threadId: string, text: string, mode: FollowUpMode, selection?: ChatSelection, attachments?: ChatUpload[], messageId?: string): Promise<void>;
  /** Where a sent image of this thread loads from. Present only where the host sends attachments, so it also turns them on. */
  attachmentUrl?(threadId: string, attachmentId: string): string;
  /** Where a visual reply's sandboxed page loads from. */
  /** The HTML of a visual reply, shown in a sandboxed srcdoc frame (never by address). */
  renderHtml?(threadId: string, renderId: string): Promise<string>;
  updateQueued?(threadId: string, runId: string, action: QueueAction): Promise<void>;
  stopChatRun?(threadId: string): Promise<void>;
  /** Ends a turn that ignored Stop and kills the agent's processes (shared processes keep running). */
  forceStopChatRun?(threadId: string, runId?: string | null): Promise<{ outcome: "killed" | "released" | "releasing" | "shared"; sharedWithThreadIds: string[] }>;
  /** Stops a sub-agent this thread started (its task and its own run). */
  stopSubagent?(threadId: string, childThreadId: string): Promise<void>;
  /** Starts a paused queue again. */
  resumeChatQueue?(threadId: string): Promise<void>;
  /** Copies the conversation up to a finished reply into a new thread; returns its id. */
  forkChatThread?(threadId: string, runId: string): Promise<{ id: string }>;
  createChatThread(selection?: ChatSelection): Promise<ChatThread>;
  /** Adapters with keyed replies can send full snapshots to onReply instead of text deltas. */
  sendChatMessage(threadId: string, text: string, onDelta: (delta: string) => void, selection?: ChatSelection,
    onActivity?: (row: ChatActivity) => void, onDispatched?: () => void, messageId?: string, attachments?: ChatUpload[],
    onReply?: (message: ChatMessage) => void): Promise<ChatMessage>;
  listProjects?(signal?: AbortSignal): Promise<ChatProject[]>;
  /** Asks for a folder with the system picker and adds it as a project; null when cancelled. */
  addProject?(): Promise<ChatProject | null>;
  /** Renames a project or takes it off the list (the engine keeps its threads and files). */
  editProject?(projectId: string, change: ProjectChange): Promise<void>;
  /** The projects taken off the list; `editProject(id, { restore: true })` puts one back. */
  listArchivedProjects?(): Promise<ChatProject[]>;
  /** Clones an https/ssh repository into a folder the person picks and adds it; null when cancelled. */
  cloneProject?(url: string): Promise<ChatProject | null>;
  /** A new empty Git project under the engine's projects folder. */
  createProject?(name: string): Promise<ChatProject>;
  /** Turns a plain chat's folder into a project and moves the chat into it; the new project's id. */
  projectFromThread?(threadId: string): Promise<{ id: string }>;
  /** Asks for a folder and points the project at it; false when cancelled. */
  moveProject?(projectId: string): Promise<boolean>;
  revealProject?(projectId: string): Promise<void>;
  threadGit?(id: string, signal?: AbortSignal): Promise<GitStatus | null>;
  runGit?(id: string, action: GitAction): Promise<GitResult>;
  /** The open pull request of the thread's branch, with checks and comments; null when there is none. */
  threadPullRequest?(id: string): Promise<PullRequestView | null>;
  /** Pushes the card's status whenever the engine sees the checkout change (T3 subscribeVcsStatus); returns a stop function. */
  watchThreadGit?(id: string, onStatus: (status: GitStatus | null) => void): () => void;
  threadBranches?(id: string, signal?: AbortSignal): Promise<GitBranches>;
  /** The local branches of a project's folder, for choosing where a new worktree starts. */
  projectBranches?(projectId: string, signal?: AbortSignal): Promise<GitBranches>;
  /** Removes the project's worktrees no thread uses and that hold nothing uncommitted; `kept` had changes. */
  cleanupWorktrees?(projectId: string): Promise<{ removed: string[]; kept: string[] }>;
  threadDiff?(threadId: string, options?: DiffOptions): Promise<ChatDiff>;
  turnDiff?(threadId: string, runId: string, options?: DiffOptions): Promise<ChatDiff>;
  /** Uncommitted changes, changes against the base branch, or one commit of the thread's folder. */
  reviewDiff?(threadId: string, source: ReviewSource, options?: DiffOptions): Promise<ReviewDiff>;
  /** The branch's own commits for the Commits source, newest first (at most 100). */
  branchCommits?(threadId: string): Promise<{ commits: BranchCommit[]; truncated: boolean }>;
  workOutput?(threadId: string, itemId: string): Promise<WorkOutput>;
  previewRevert?(threadId: string, runId: string): Promise<RevertPreview>;
  revertTurn?(threadId: string, runId: string, preview: RevertPreview): Promise<{ requestId: string }>;
  revertStatus?(threadId: string, runId: string, requestId: string): Promise<{ status: RevertStatus }>;
  /** Rewinds the conversation to before a turn and leaves the files as they are; poll `revertStatus` with the request. */
  keepTurn?(threadId: string, runId: string): Promise<{ requestId: string }>;
  /** GET /v3/chat/composer/files: files and folders inside the scope's folder matching an `@` query. */
  composerFiles?(scope: ComposerScope, query: string, signal?: AbortSignal): Promise<{ entries: ComposerFile[]; truncated: boolean }>;
  /** GET /v3/chat/composer/commands: the provider's slash commands and skills for `/`. */
  composerCommands?(scope: ComposerScope, signal?: AbortSignal): Promise<ComposerCommands>;
  openInEditor?(threadId: string): Promise<void>;
  revealInFinder?(threadId: string): Promise<void>;
  /** The engine PTY for a thread, project:<id> or scratch. Its snapshot reports the actual cwd. */
  openTerminal?(threadId: string, size: { cols: number; rows: number; slot?: number; resume?: boolean }, onOutput: (data: string) => void, onEnd: (reason: "exit" | "error") => void, onFolder?: (cwd: string) => void): TerminalSession;
  closeTerminal?(threadId: string, slot: number): Promise<void>;
  /** Local dev servers the engine found listening on this Mac (loopback only). */
  localServers?(): Promise<{ servers: LocalServer[] }>;
  /** Clears a terminal tab's scrollback (T3 terminal.clear). */
  clearTerminal?(threadId: string, slot: number): Promise<void>;
  /** The project actions for a terminal's folder (thread, project:<id>); none for Scratch. */
  projectActions?(terminalId: string): Promise<ProjectActions>;
  /** Saves the `t3.json` actions for the project; new worktrees then run its setup action. */
  importProjectActions?(terminalId: string): Promise<ProjectActions>;
  /** Types a saved action's command into a terminal tab. */
  runProjectAction?(terminalId: string, slot: number, actionId: string): Promise<void>;
  /** Reads a Markdown file the agent linked or wrote; `watch` reports later changes. */
  readMarkdownFile?(path: string, threadId: string): Promise<{ path: string; markdown: string; mtimeMs: number }>;
  /** A loadable URL for an image a Markdown file shows (served from the agent folders). */
  markdownImageUrl?(src: string, filePath: string, threadId: string): string | null;
  /** Opens one file in an editor found on this Mac (the first unless `editor` names one), at a line when given. */
  openFileInEditor?(path: string, threadId: string, at?: { editor?: string; line?: number; column?: number }): Promise<void>;
  /** The editors the engine found on this Mac (T3 editor ids, e.g. "cursor", "vscode", "file-manager"). */
  listEditors?(): Promise<string[]>;
  /** Any file of a chat's folder for the viewer. `scope` is a thread id or project:<id>. */
  readWorkspaceFile?(path: string, scope: string): Promise<WorkspaceFile>;
  /** One folder level of the file tree ("" is the top). */
  listFiles?(scope: string, dir: string): Promise<{ entries: FileEntry[]; truncated: boolean }>;
  /** Files and folders by name (⌘P). */
  findFiles?(scope: string, query: string): Promise<{ entries: FileEntry[]; truncated: boolean }>;
  /** Matching lines across the folder (⇧⌘F). */
  searchFileContents?(scope: string, search: ContentSearch): Promise<{ matches: ContentMatch[]; truncated: boolean; regexError?: string | null }>;
  /** POST /v3/gestures: a highlight or reaction saved to the local brain. */
  dispatchGesture?(request: import("./brain").GestureRequest): Promise<import("./brain").GestureReceipt>;
  readChatThread(threadId: string): Promise<ChatThread>;
  /** Names the worktree that stayed (it had unsaved changes); archiving never removes one. */
  deleteChatThread(threadId: string): Promise<{ keptWorktree?: string } | null | void>;
  /** Rename, pin or archive a thread through the engine's thread commands. */
  manageChatThread?(threadId: string, action: ThreadAction): Promise<void>;
  listArchivedChatThreads?(): Promise<ChatThread[]>;
  /** Message text search across threads (at least 2 characters). */
  searchChatThreads?(query: string): Promise<ThreadSearchHit[]>;
  copyMarkdownCode(code: string): Promise<void>;
  openMarkdownLink(url: string): Promise<void>;
  /** Notes on this Mac (an Obsidian vault, Arca's memories file) for Memory; the Electron shell only. */
  notes?: import("./notes").NotesData;
  /** Notes the person writes in Memory, kept in the local Brain (desktop_chat/notes.rs). */
  myNotes?: import("./myNotes").MyNotesData;
  cloudProfile(): Promise<CloudProfile>;
  /** Confirms the profile (name, one-line intro, company) and returns the saved row. */
  saveCloudProfile?(profile: CloudProfile): Promise<CloudProfile>;
  /** POST /v3/chat/threads/{id}/asks/{askId}: mark done, drop or edit one ask; the thread's asks after it. */
  actOnAsk?(threadId: string, askId: string, action: AskAction): Promise<{ asks: ChatAsk[] }>;
  /** GET /v3/chat/asks: Arca's open asks across every chat, a due date first. */
  listOpenAsks?(): Promise<ChatAsk[]>;
  /** POST /v3/brain/promises/{id}/state: closes a promise as done. A closed promise cannot be opened again. */
  completePromise?(id: string): Promise<void>;
  /** GET /v3/skills: the built-in skill catalog. */
  skillCatalog?(): Promise<SkillEntry[]>;
  agentSkillLinks?: {
    preview(projectId: string): Promise<AgentSkillLinks>;
    link(projectId: string, name: string): Promise<AgentSkillLinks>;
  };
  /** Local transcript reader bundled with Arca. It never uploads a session. */
  agentSessions?: {
    status(): Promise<{ version: string; sources: string[]; available: string[] }>;
    configure(sources: string[]): Promise<void>;
    search(query: string): Promise<Array<{ source: string; title: string; excerpt: string; date: string }>>;
  };
  /** The macOS share menu (Messages, Mail, AirDrop…) for a piece of text. */
  shareText?(text: string): Promise<void>;
  /** Prints a self-contained HTML document to an A4 PDF on this Mac (no network, no scripts). */
  printPdf?(html: string): Promise<PrintedPdf>;
}
export interface PrintedPdf { base64: string; pages: number; bytes: number }

async function unwrap<T, E>(promise: Promise<{ status: "ok"; data: T } | { status: "error"; error: E }>): Promise<T> {
  const result = await promise;
  if (result.status === "error") throw result.error;
  return result.data;
}

export const desktopData: DesktopData = {
  signInState: () => commands.signInState(),
  subscribeSignIn: async (onState) => events.signInStateChanged(getCurrentWebviewWindow()).listen(({ payload }) => onState(payload)),
  startSignIn: () => unwrap(commands.startSignIn()),
  checkSignIn: () => unwrap(commands.checkAgain()),
  cancelSignIn: () => commands.cancelSignIn(),
  signOut: () => unwrap(commands.signOut()),
  restoreRelay: (generation) => unwrap(commands.relayRestoreConnection(generation)),
  startRelayAuthorization: (generation) => unwrap(commands.relayStartDeviceFlow(generation)),
  pollRelayAuthorization: (generation) => unwrap(commands.relayPollDeviceFlow(generation)),
  cancelRelayAuthorization: (generation) => unwrap(commands.relayCancelDeviceFlow(generation)),
  listRepositories: () => unwrap(commands.relayRepositories()),
  confirmRepository: (generation, expectedLogin, fullName) => unwrap(commands.relayConfirmRepository(generation, expectedLogin, fullName)),
  disconnectRelay: (generation) => unwrap(commands.relayDisconnect(generation)),
  listMeetings: () => unwrap(commands.relayListMeetings()),
  readMeeting: (uid) => unwrap(commands.relayReadMeeting(uid)),
  listChatThreads: () => unwrap(commands.chatListThreads()),
  createChatThread: () => unwrap(commands.chatCreateThread()),
  sendChatMessage: (threadId, text, onDelta) => {
    const channel = new Channel<ChatStreamFrame>();
    channel.onmessage = (frame) => { if (frame.type === "delta") onDelta(frame.text); };
    return unwrap(commands.chatSendMessage(threadId, text, channel));
  },
  readChatThread: (threadId) => unwrap(commands.chatReadThread(threadId)),
  deleteChatThread: async (threadId) => { await unwrap(commands.chatDeleteThread(threadId)); },
  copyMarkdownCode: async (code) => { await unwrap(commands.copyText(code)); },
  openMarkdownLink: async (url) => { await unwrap(commands.openExternalLink(url)); },
  cloudProfile: () => unwrap(commands.profileGet()),
  saveCloudProfile: (profile) => unwrap(commands.profileSave(profile)),
};

export function errorKind(error: unknown) {
  return typeof error === "object" && error && "kind" in error ? error.kind : null;
}
