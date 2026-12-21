// The Electron data layer over the arca-harnessd sidecar. The same React UI
// and the same DesktopData/HarnessData/RecordingData interfaces as the Tauri
// app, one HTTP transport: Harness v3 calls go to the shell's loopback proxy
// (which injects the daemon's caller secret - this layer sends no credential),
// the run event stream is Server-Sent Events read through fetch, and sign-in
// talks to the Arca cloud device flow.
//
// Surfaces the daemon does not serve yet degrade the way the shared UI models
// them instead of throwing blind errors:
// - the GitHub relay lives in the Rust relay store, so the published sign-in
//   snapshot carries `relayConfigured: false` and the relay commands refuse
//   with the RelayError kind `notConfigured` (the attach screen renders its
//   "relay not configured" state);
// - meetings read back the MeetingList/MeetingRead `offline` state;
// - recording has no daemon endpoints at all, so every command is an explicit
//   "not implemented" refusal.

import { DaemonClient, HttpFailure, createSseParser, errorOf } from "./daemon";
import { normalizeCatalog, type ProviderCatalog } from "./providerCatalog";
import { electronAdmin } from "./electronAdmin";
import { electronActions } from "./actionsApi";
import { electronMemoryImport } from "./electronMemoryImport";
import { isExternalLink } from "../externalLinks";
import type {
  DesktopData,
  MeetingList,
  MeetingRead,
  ChatThread,
  ChatMessage,
  ChatActivity,
  ChatProject,
  ChatAttachment,
  ChatUpload,
  ComposerScope,
  BriefingRun,
  BriefingState,
  WeatherLocation,
} from "../../../desktop/src/data/contract";
import type { RelayError } from "../../../desktop/src/bindings";
import type {
  ApprovalSummary,
  ApprovalRespondRequest,
  EventsPage,
  HarnessData,
  PostMessageRequest,
  RunEvent,
  RunListItem,
  RunSummary,
  StopRunRequest,
} from "../../../desktop/src/data/harness";
import type { RecordingData } from "../../../desktop/src/data/recording";
import type { MyNoteRow, MyNotesData } from "../../../desktop/src/data/myNotes";
import type { ElectronSignIn } from "./electronSignIn";
import type { CloudProfile } from "../../../desktop/src/data/contract";
import type { ProfileCloudOperation, ProfileCloudResult } from "../profileCloud";

const RECONNECT_DELAYS_MS = [250, 500, 1_000, 2_000, 4_000, 8_000];

/** The composer menus' scope as a query string; unset fields stay out. */
function composerQuery(scope: ComposerScope, query?: string): string {
  const q = new URLSearchParams();
  if (scope.threadId) q.set("threadId", scope.threadId);
  else if (scope.projectId) q.set("projectId", scope.projectId);
  if (scope.provider) q.set("provider", scope.provider);
  if (query !== undefined) q.set("query", query);
  return q.toString();
}

function runPath(runId: string): string {
  return `/v3/runs/${encodeURIComponent(runId)}`;
}

async function notConfigured(): Promise<never> {
  throw { kind: "notConfigured" } satisfies RelayError;
}

// ---------------------------------------------------------------------------
// HarnessData over HTTP + SSE
// ---------------------------------------------------------------------------

type RunListWire = { runs: RunListItem[] };
type SnapshotWire = Extract<EventsPage, { type: "snapshot" }>;

export interface ElectronHarnessOptions {
  client: DaemonClient;
  /// The sign-in owner generation, read fresh for every delivered page so a
  /// page enqueued before a sign-out still carries the generation the view
  /// fences against (the same contract as the native stream frames).
  ownerGeneration: () => number;
  /// Backoff between reconnects of a dropped stream; the last entry is
  /// followed by one final error page. Production uses the default.
  reconnectDelaysMs?: number[];
  /// Startup found no harnessd config, so only the bundled chat daemon runs
  /// and it has no run routes.
  chatOnly?: boolean;
}

export function electronHarnessData(options: ElectronHarnessOptions): HarnessData {
  const { client, ownerGeneration } = options;
  const reconnectDelaysMs = options.reconnectDelaysMs ?? RECONNECT_DELAYS_MS;

  const listRuns = async (): Promise<RunListItem[]> => {
    if (options.chatOnly) return [];
    return (await client.json<RunListWire>("GET", "/v3/runs")).runs;
  };

  // The daemon answers 201 for a new run and 200 for the same idempotency key
  // replayed; both bodies are the summary.
  const createRun = (projectId: string, text: string, idempotencyKey: string): Promise<RunSummary> =>
    client.json<RunSummary>("POST", "/v3/runs", { projectId, text, idempotencyKey });

  const getRun = (runId: string): Promise<RunSummary> => client.json<RunSummary>("GET", runPath(runId));

  const postMessage = (runId: string, request: PostMessageRequest): Promise<RunSummary> =>
    client.json<RunSummary>("POST", `${runPath(runId)}/messages`, {
      text: request.text,
      idempotencyKey: request.idempotencyKey,
    });

  const stopRun = (runId: string, request: StopRunRequest): Promise<RunSummary> =>
    client.json<RunSummary>("POST", `${runPath(runId)}/stop`, {
      idempotencyKey: request.idempotencyKey,
    });

  const respondApproval = (approvalId: string, request: ApprovalRespondRequest): Promise<ApprovalSummary> =>
    client.json<ApprovalSummary>("POST", `/v3/approvals/${encodeURIComponent(approvalId)}/respond`, {
      decision: request.decision,
      idempotencyKey: request.idempotencyKey,
    });

  /// Reads the run stream: an SSE request per connection, reconnected with the
  /// `Last-Event-ID` header from the last delivered sequence while the run is
  /// not terminal. HTTP refusals are final error pages; transport drops retry
  /// with backoff and end with one `unavailable` page. The stream ends without
  /// a page on the daemon's terminal `end` frame, like the native `End` item.
  const subscribe = (
    runId: string,
    lastEventId: number | null,
    onItem: (page: EventsPage) => void,
  ): Promise<() => void> => {
    let cursor = lastEventId;
    let closed = false;
    let attempt = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const controller = new AbortController();

    const stop = () => {
      if (closed) return;
      closed = true;
      if (timer !== null) clearTimeout(timer);
      timer = null;
      controller.abort();
    };

    const emit = (page: EventsPage) => {
      if (!closed) onItem(page);
    };

    const finish = (code: string) => {
      if (closed) return;
      emit({ type: "error", ownerGeneration: ownerGeneration(), code });
      stop();
    };

    const scheduleReconnect = () => {
      if (closed) return;
      if (attempt >= reconnectDelaysMs.length) {
        finish("unavailable");
        return;
      }
      const delay = reconnectDelaysMs[attempt] ?? 0;
      attempt += 1;
      timer = setTimeout(() => {
        timer = null;
        void connect();
      }, delay);
    };

    const connect = async (): Promise<void> => {
      if (closed) return;
      let response: Response;
      try {
        response = await client.openEvents(`${runPath(runId)}/events`, cursor, controller.signal);
      } catch (error) {
        if (closed) return;
        if (error instanceof HttpFailure) {
          finish(errorOf(error.status, error.body).code);
          return;
        }
        scheduleReconnect();
        return;
      }
      attempt = 0;
      const parser = createSseParser((event) => {
        if (closed) return;
        if (event.name === "run-event") {
          const parsed = parseJson<RunEvent>(event.data);
          if (parsed === null) return;
          if (typeof parsed.sequence === "number") cursor = parsed.sequence;
          emit({ type: "events", ownerGeneration: ownerGeneration(), events: [parsed] });
        } else if (event.name === "snapshot") {
          const parsed = parseJson<SnapshotWire>(event.data);
          if (parsed === null || parsed.type !== "snapshot") return;
          cursor = Math.max(parsed.run.lastEventSequence, parsed.events.at(-1)?.sequence ?? 0);
          emit({
            type: "snapshot",
            ownerGeneration: ownerGeneration(),
            run: parsed.run,
            events: parsed.events,
          });
        } else if (event.name === "end") {
          stop();
        }
      });
      const reader = response.body?.getReader();
      if (reader === undefined) {
        finish("unavailable");
        return;
      }
      try {
        for (;;) {
          const { done, value } = await reader.read();
          if (done || closed) break;
          if (value !== undefined) parser.push(value);
        }
        await reader.cancel().catch(() => undefined);
        parser.flush();
      } catch (error) {
        if (closed || (error instanceof Error && error.name === "AbortError")) return;
        scheduleReconnect();
        return;
      }
      // The daemon closes cleanly only after the terminal `end` frame.
      if (!closed) scheduleReconnect();
    };

    void connect();
    return Promise.resolve(stop);
  };

  return { supportsRuns: !options.chatOnly, listRuns, createRun, getRun, subscribe, postMessage, stopRun, respondApproval };
}

function parseJson<T>(text: string): T | null {
  try {
    return JSON.parse(text) as T;
  } catch {
    return null;
  }
}

// ---------------------------------------------------------------------------
// DesktopData: sign-in over the cloud flow, relay and meetings degraded
// ---------------------------------------------------------------------------

/// The briefing capability over the daemon client. The adapter attaches it
/// only for the bundled private-chat endpoint (the daemon that owns the
/// briefing store), never as a probe of the configured general daemon: no
/// 404 polling fallback.
export function electronBriefings(client: DaemonClient): NonNullable<DesktopData["briefings"]> {
  return {
    state: () => client.json<BriefingState>("GET", "/v3/briefings"),
    saveSettings: (expectedRevision, settings) => client.json<BriefingState>("PUT", "/v3/briefings/settings", { expectedRevision, settings }),
    locations: (query) => client.json<WeatherLocation[]>("GET", "/v3/briefings/locations?q=" + encodeURIComponent(query)),
    run: (commandId) => client.json<BriefingRun>("POST", "/v3/briefings/run", { commandId }),
    clearHistory: (expectedRevision) => client.json<BriefingState>("POST", "/v3/briefings/history/clear", { expectedRevision }),
  };
}

export function electronCalendarEvents(client: DaemonClient): NonNullable<DesktopData["calendarEvents"]> {
  return {
    calendars: async () => client.json("GET", "/v3/chat/calendars"),
    grantAccess: async () => client.json("POST", "/v3/chat/calendar-access"),
    create: async (request) =>
      client.json("POST", "/v3/chat/calendar-events", request),
    claim: async (subject) => client.json("GET", "/v3/chat/calendar-events/claim?" + new URLSearchParams({ subject })),
    release: async (request) => client.json("POST", "/v3/chat/calendar-events/release", request),
  };
}

export function electronAgentSkillLinks(client: DaemonClient): NonNullable<DesktopData["agentSkillLinks"]> {
  return {
    preview: (projectId) => client.json("GET", "/v3/chat/skill-links?" + new URLSearchParams({ projectId })),
    link: (projectId, name) => client.json("POST", "/v3/chat/skill-links?" + new URLSearchParams({ projectId }), { name }),
  };
}

export interface ElectronDesktopOptions {
  client?: DaemonClient;
  /** The proxy base URL the client talks to, for URLs the page loads itself (images). */
  baseUrl?: string;
  signIn: ElectronSignIn;
  /** The cloud origin of the sign-in flow; the profile routes share it. */
  cloudOrigin?: string;
  /** The main-process profile client (the stored device credential stays there). */
  profileCloud?(operation: ProfileCloudOperation, origin: string, profile?: unknown): Promise<ProfileCloudResult>;
  shell: { system?: DesktopData["system"]; loginInTerminal?(driver: string): Promise<void>; providerLogin?: DesktopData["providerLogin"]; focusApp?(): Promise<void>; openExternal(url: string): Promise<void>; pickFolder?(): Promise<string | null>; revealPath?(threadId: string): Promise<void>; revealProject?(projectId: string): Promise<void>; shareText?(text: string): Promise<void>; printPdf?: DesktopData["printPdf"] };
  clipboard: { writeText(text: string): Promise<void> };
}

// UTF-8 byte limits apply to each write. Never split a Unicode scalar across requests.
function* terminalChunks(text: string) {
  let start = 0, end = 0, bytes = 0;
  for (const char of text) {
    const code = char.codePointAt(0)!;
    const size = code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
    if (bytes + size > 64 * 1024) {
      yield text.slice(start, end);
      start = end;
      bytes = 0;
    }
    bytes += size;
    end += char.length;
  }
  if (end > start) yield text.slice(start);
}

/** The typed failures the shared UI models for the cloud commands (bindings.ts). */
const invalidProfileReply = { kind: "cloud", error: { kind: "invalidResponse", endpoint: "profile" } };

/** The row the cloud returned; absent fields read as empty, like the Rust client, and null means "nothing saved yet". */
export function parseCloudProfileReply(result: ProfileCloudResult): CloudProfile {
  if (result.kind === "notLinked") throw { kind: "notLinked" };
  if (result.kind === "tooLarge") throw invalidProfileReply;
  if (result.status < 200 || result.status >= 300) {
    throw { kind: "cloud", error: { kind: "server", endpoint: "profile", status: result.status } };
  }
  let value: unknown;
  try { value = JSON.parse(result.body); } catch { throw invalidProfileReply; }
  const row = value && typeof value === "object" && "profile" in value ? value.profile : value;
  if (row === null || row === undefined) {
    return { displayName: "", headline: "", company: "", avatarUrl: "", companyUrl: null, sources: [] };
  }
  if (typeof row !== "object") throw invalidProfileReply;
  const source = row as Record<string, unknown>;
  const text = (field: unknown) => typeof field === "string" ? field : "";
  return {
    displayName: text(source.displayName),
    headline: text(source.headline),
    company: text(source.company),
    avatarUrl: text(source.avatarUrl),
    companyUrl: typeof source.companyUrl === "string" ? source.companyUrl : null,
    sources: Array.isArray(source.sources) ? source.sources as CloudProfile["sources"] : [],
  };
}

// Notes written in Memory, over the private chat daemon (desktop_chat/notes.rs).
function electronMyNotes(client: DaemonClient): MyNotesData {
  const path = (id: string) => "/v3/notes/" + encodeURIComponent(id);
  return {
    list: async () => (await client.json<{ notes: MyNoteRow[] }>("GET", "/v3/notes")).notes,
    search: async (query) => (await client.json<{ notes: MyNoteRow[] }>("GET", "/v3/notes/search?q=" + encodeURIComponent(query))).notes,
    read: (id) => client.json("GET", path(id)),
    save: (id, markdown) => client.json("POST", path(id), { markdown }),
    settle: (id) => client.json("POST", path(id) + "/settle", {}),
    remove: async (id) => { await client.json("POST", path(id) + "/delete", {}); },
    undoSorting: (id) => client.json("POST", path(id) + "/sorting/undo", {}),
  };
}

export function electronDesktopData(options: ElectronDesktopOptions): DesktopData {
  const { signIn, shell, clipboard } = options;

  const scopedOffline = <T extends MeetingList | MeetingRead>(value: T) => ({
    generation: signIn.relayGeneration(),
    value,
  });

  const base = "/v3/chat/threads";
  const threadPath = (id: string) => base + "/" + encodeURIComponent(id);
  const runPath = (id: string, run: string) => threadPath(id) + "/runs/" + encodeURIComponent(run);
  function daemon(): DaemonClient {
    if (!options.client) throw { kind: "notConfigured" };
    return options.client;
  }
  // Each file goes up as its own body; the message then names the pending attachments.
  const upload = (items: ChatUpload[] = []) => Promise.all(items.map(({ type, name, mimeType, file, pasted }) =>
    daemon().upload<ChatAttachment>("/v3/chat/attachments?" + new URLSearchParams({ type, name, mimeType, ...(pasted ? { pasted: "1" } : {}) }), file, undefined, "application/octet-stream")));
  // Welcome, Settings and the picker share one catalog read. While the window is
  // hidden, keep their outstanding refresh pending until the user returns.
  const providers = new Map<boolean, Promise<ReturnType<typeof normalizeCatalog>>>();
  const listChatProviders: NonNullable<DesktopData["listChatProviders"]> = ({ background = false } = {}) => {
    const pending = providers.get(background);
    if (pending) return pending;
    const read = (async () => {
      if (typeof document !== "undefined" && document.hidden) {
        await new Promise<void>(resolve => {
          const resume = () => {
            if (document.hidden) return;
            document.removeEventListener("visibilitychange", resume);
            resolve();
          };
          document.addEventListener("visibilitychange", resume);
        });
      }
      return normalizeCatalog(await daemon().json<ProviderCatalog>("GET", "/v3/chat/providers" + (background ? "?background=true" : "")));
    })().finally(() => { providers.delete(background); });
    providers.set(background, read);
    return read;
  };
  return {
    signInState: async () => signIn.snapshot(),
    subscribeSignIn: async (onState) => signIn.subscribe(onState),
    startSignIn: () => signIn.start(),
    checkSignIn: () => signIn.checkAgain(),
    cancelSignIn: () => Promise.resolve(signIn.cancel()),
    signOut: () => signIn.signOut(),
    restoreRelay: () => notConfigured(),
    startRelayAuthorization: () => notConfigured(),
    pollRelayAuthorization: () => notConfigured(),
    cancelRelayAuthorization: () => notConfigured(),
    listRepositories: () => notConfigured(),
    confirmRepository: () => notConfigured(),
    disconnectRelay: () => notConfigured(),
    listMeetings: () => Promise.resolve(scopedOffline({ kind: "offline", meetings: null } satisfies MeetingList)),
    readMeeting: () => Promise.resolve(scopedOffline({ kind: "offline" } satisfies MeetingRead)),
    listChatThreads: () => options.client?.json<ChatThread[]>("GET", base) ?? Promise.resolve([]),
    answerQuestion: (thread, request, answers) => daemon().json("POST", threadPath(thread) + "/questions/" + encodeURIComponent(request), { answers }),
    dismissQuestion: async (thread, request) => { await daemon().json("POST", threadPath(thread) + "/questions/" + encodeURIComponent(request) + "/dismiss", {}); },
    mcpSignIn: (thread, step, server, callbackUrl) => daemon().json("POST", threadPath(thread) + "/mcp-sign-in/" + step, { server, ...(callbackUrl ? { callbackUrl } : {}) }),
    respondApproval: async (thread, request, decision, child) => { await daemon().json("POST", threadPath(thread) + "/approvals/" + encodeURIComponent(request), { decision, ...(child ? { threadId: child } : {}) }); },
    answerSecret: (thread, item, answer) => daemon().json("POST", threadPath(thread) + "/secrets/" + encodeURIComponent(item), answer),
    ...(options.client ? { admin: electronAdmin(options.client), memoryImport: electronMemoryImport(options.client) } : {}),
    ...(shell.system ? { system: shell.system } : {}),
    chatActivityDays: () => daemon().json("GET", "/v3/chat/activity-days"),
    ...(options.client ? { actions: electronActions(daemon) } : {}),
    ...(options.client ? { myNotes: electronMyNotes(options.client) } : {}),
    worldAgents: async () => (await daemon().json<{ departments: import("../../../desktop/src/data/contract").WorldDepartment[] }>("GET", "/v3/chat/world")).departments,
    threadMap: () => daemon().json("GET", "/v3/chat/map"),
    sendThreadNote: (id, text, from) => daemon().json("POST", threadPath(id) + "/notes", { text, ...(from ? { from } : {}) }),
    moveThreadToWorktree: (id) => daemon().json("POST", threadPath(id) + "/move-to-worktree", {}),
    startCaptainSplit: (split) => daemon().json("POST", "/v3/chat/captain/runs", split),
    captainSettings: {
      read: () => daemon().json("GET", "/v3/chat/captain/settings"),
      save: (on) => daemon().json("POST", "/v3/chat/captain/settings", { worktreeWhenBusy: on }),
    },
    readChatThread: (id) => daemon().json("GET", threadPath(id)),
    readSavedChatThread: (id) => daemon().json("GET", threadPath(id) + "/saved"),
    createChatThread: (selection) => daemon().json("POST", base, selection ?? {}),
    listChatProviders,
    providerAction: (id, action, input = {}) => daemon().json("POST", "/v3/chat/providers/" + encodeURIComponent(id) + "/" + action, input),
    loginInTerminal: shell.loginInTerminal,
    ...(shell.providerLogin ? { providerLogin: shell.providerLogin } : {}),
    focusApp: shell.focusApp,
    sendFollowUp: async (id, text, dispatchMode, selection, attachments, messageId) => {
      await daemon().json("POST", threadPath(id) + "/messages", { messageId: messageId ?? crypto.randomUUID(), text, dispatchMode, selection, attachments: await upload(attachments) });
    },
    ...(options.baseUrl ? { attachmentUrl: (threadId: string, attachmentId: string) =>
      `${options.baseUrl}${threadPath(threadId)}/attachments/${encodeURIComponent(attachmentId)}` } : {}),
    // A visual reply is fetched as text and shown with srcdoc: its address would carry the proxy's secret path.
    renderHtml: (threadId: string, renderId: string) => daemon().text(threadPath(threadId) + "/renders/" + encodeURIComponent(renderId)),
    updateQueued: (id, run, action) => daemon().json("POST", threadPath(id) + "/queue/" + encodeURIComponent(run), action),
    stopChatRun: (id) => daemon().json("POST", threadPath(id) + "/stop", {}),
    forceStopChatRun: (id, runId) => daemon().json("POST", threadPath(id) + "/force-stop", runId ? { runId } : {}),
    stopSubagent: (id, child) => daemon().json<void>("POST", threadPath(id) + "/subagents/" + encodeURIComponent(child) + "/stop", {}),
    resumeChatQueue: (id) => daemon().json<void>("POST", threadPath(id) + "/queue-resume", {}),
    forkChatThread: (id, runId) => daemon().json("POST", threadPath(id) + "/fork", { runId }),
    deleteChatThread: (id) => daemon().json("POST", threadPath(id) + "/delete", {}),
    manageChatThread: (id, action) => daemon().json("POST", threadPath(id) + "/manage", action),
    listArchivedChatThreads: () => daemon().json("GET", "/v3/chat/archived"),
    searchChatThreads: (query) => daemon().json("GET", "/v3/chat/search?q=" + encodeURIComponent(query)),
    listProjects: (signal) => daemon().json("GET", "/v3/chat/projects", undefined, signal),
    ...(shell.pickFolder ? { addProject: async () => {
      const path = await shell.pickFolder!();
      return path ? daemon().json<ChatProject>("POST", "/v3/chat/projects", { path }) : null;
    } } : {}),
    editProject: (id, change) => daemon().json<void>("POST", "/v3/chat/projects/" + encodeURIComponent(id), change),
    listArchivedProjects: () => daemon().json("GET", "/v3/chat/projects?archived=1"),
    createProject: (name) => daemon().json("POST", "/v3/chat/projects/new", { name }),
    projectFromThread: (id) => daemon().json("POST", threadPath(id) + "/to-project", {}),
    ...(shell.pickFolder ? { cloneProject: async (url: string) => {
      const parent = await shell.pickFolder!();
      return parent ? daemon().json<ChatProject>("POST", "/v3/chat/projects/clone", { url, parent }) : null;
    } } : {}),
    ...(shell.pickFolder ? { moveProject: async (id: string) => {
      const path = await shell.pickFolder!();
      if (!path) return false;
      await daemon().json<void>("POST", "/v3/chat/projects/" + encodeURIComponent(id), { path });
      return true;
    } } : {}),
    ...(shell.revealProject ? { revealProject: (id: string) => shell.revealProject!(id) } : {}),
    threadGit: (id, signal) => daemon().json("GET", threadPath(id) + "/git", undefined, signal),
    runGit: (id, action) => daemon().json("POST", threadPath(id) + "/git", action),
    threadPullRequest: (id) => daemon().json("GET", threadPath(id) + "/pr"),
    watchThreadGit: (id, onStatus) => {
      const controller = new AbortController();
      void (async () => {
        try {
          const response = await daemon().openEvents(threadPath(id) + "/git/live", null, controller.signal);
          const reader = response.body?.getReader();
          if (!reader) return;
          const parser = createSseParser((event) => {
            if (event.name !== "status" || controller.signal.aborted) return;
            // "null" means the folder is no longer a Git checkout; anything unreadable is skipped.
            if (event.data.trim() === "null") { onStatus(null); return; }
            const status = parseJson<import("../../../desktop/src/data/contract").GitStatus>(event.data);
            if (status && typeof status === "object") onStatus(status);
          });
          for (;;) { const part = await reader.read(); if (part.done) break; parser.push(part.value); }
        } catch { /* The card keeps its last read; the next turn reads again. */ }
      })();
      return () => controller.abort();
    },
    cleanupWorktrees: (id) => daemon().json("POST", "/v3/chat/projects/" + encodeURIComponent(id) + "/worktrees/cleanup", {}),
    projectBranches: (id, signal) => daemon().json("GET", "/v3/chat/projects/" + encodeURIComponent(id) + "/branches", undefined, signal),
    threadBranches: (id, signal) => daemon().json("GET", threadPath(id) + "/git/branches", undefined, signal),
    threadDiff: (id, options) => daemon().json("GET", threadPath(id) + "/diff" + (options?.ignoreWhitespace ? "?ignoreWhitespace=true" : "")),
    turnDiff: (id, run, options) => daemon().json("GET", runPath(id, run) + "/diff" + (options?.ignoreWhitespace ? "?ignoreWhitespace=true" : "")),
    reviewDiff: (id, source, options) => {
      const q = new URLSearchParams({ source: source.kind });
      if (source.kind === "commit") q.set("commit", source.sha);
      if (options?.ignoreWhitespace) q.set("ignoreWhitespace", "true");
      return daemon().json("GET", threadPath(id) + "/review?" + q);
    },
    branchCommits: (id) => daemon().json("GET", threadPath(id) + "/review/commits"),
    workOutput: (id, item) => daemon().json("GET", threadPath(id) + "/work/" + encodeURIComponent(item)),
    previewRevert: (id, run) => daemon().json("GET", runPath(id, run) + "/revert"),
    revertTurn: (id, run, preview) => daemon().json("POST", runPath(id, run) + "/revert", preview),
    keepTurn: (id, run) => daemon().json("POST", runPath(id, run) + "/rewind", {}),
    revertStatus: (id, run, request) => daemon().json("GET", runPath(id, run) + "/revert/" + encodeURIComponent(request)),
    openInEditor: async (id) => { await daemon().json("POST", threadPath(id) + "/open-editor", {}); },
    ...(shell.revealPath ? { revealInFinder: (threadId: string) => shell.revealPath!(threadId) } : {}),
    closeTerminal: (id, slot) => daemon().json<void>("POST", "/v3/chat/terminal/" + encodeURIComponent(id) + "/close", { slot }),
    localServers: () => daemon().json("GET", "/v3/chat/preview/servers"),
    clearTerminal: (id, slot) => daemon().json<void>("POST", "/v3/chat/terminal/" + encodeURIComponent(id) + "/clear", { slot }),
    projectActions: (id) => daemon().json("GET", "/v3/chat/terminal/" + encodeURIComponent(id) + "/actions"),
    importProjectActions: (id) => daemon().json("POST", "/v3/chat/terminal/" + encodeURIComponent(id) + "/actions/import", {}),
    runProjectAction: (id, slot, action) => daemon().json<void>("POST", "/v3/chat/terminal/" + encodeURIComponent(id) + "/run", { slot, action }),
    openTerminal: (id, size, onOutput, onEnd, onFolder) => {
      const path = "/v3/chat/terminal/" + encodeURIComponent(id);
      const slot = size.slot ?? 0;
      const controller = new AbortController();
      const finish = (reason: "exit" | "error") => {
        if (controller.signal.aborted) return;
        controller.abort();
        onEnd(reason);
      };
      void (async () => {
        try {
          const response = await daemon().openEvents(`${path}/stream?cols=${size.cols}&rows=${size.rows}&slot=${slot}&resume=${size.resume === true}`, null, controller.signal);
          const reader = response.body?.getReader();
          if (!reader) { finish("error"); return; }
          const parser = createSseParser((event) => {
            if (controller.signal.aborted) return;
            if (event.name === "failure") { finish("error"); return; }
            if (event.name !== "terminal") return;
            const frame = parseJson<{ type: string; data?: string; snapshot?: { history?: string; cwd?: string; status?: string } }>(event.data);
            if (frame?.type === "exited" || frame?.type === "closed") { finish("exit"); return; }
            if (frame?.type === "error") { finish("error"); return; }
            // Scrollback cleared in the engine (any viewer): wipe screen and saved lines here too.
            if (frame?.type === "cleared") { onOutput("\x1b[H\x1b[2J\x1b[3J"); return; }
            if (frame?.type === "output" && frame.data) onOutput(frame.data);
            else if (frame?.snapshot) {
              if (frame.snapshot.cwd) onFolder?.(frame.snapshot.cwd);
              if (frame.snapshot.history && frame.type === "snapshot") onOutput(frame.snapshot.history);
              if (frame.snapshot.status === "exited") finish("exit");
              else if (frame.snapshot.status === "error") finish("error");
            }
          });
          for (;;) { const part = await reader.read(); if (part.done) break; parser.push(part.value); }
          parser.flush();
          finish("error");
        } catch { finish("error"); }
      })();
      // Keystrokes keep their order: each write waits for the one before it.
      let queue = Promise.resolve();
      return {
        write: (input) => {
          if (controller.signal.aborted) return;
          queue = queue.then(async () => {
            for (const data of terminalChunks(input)) {
              if (controller.signal.aborted) return;
              await daemon().json("POST", path + "/write", { data, slot }, controller.signal);
            }
          }).catch(() => finish("error"));
        },
        resize: (cols, rows) => { if (!controller.signal.aborted) void daemon().json("POST", path + "/resize", { cols, rows, slot }, controller.signal).catch(() => finish("error")); },
        close: () => controller.abort(),
      };
    },
    readMarkdownFile: (path, threadId) => daemon().json("GET", `/v3/chat/files/markdown?path=${encodeURIComponent(path)}&threadId=${encodeURIComponent(threadId)}`),
    ...(options.baseUrl ? { markdownImageUrl: (src: string, filePath: string, threadId: string) => {
      if (/^https:\/\//i.test(src)) return src;
      if (/^[a-z][a-z0-9+.-]*:/i.test(src)) return null;
      const dir = filePath.slice(0, filePath.lastIndexOf("/") + 1);
      const absolute = src.startsWith("/") ? src : dir + src.replace(/^\.\//, "");
      return `${options.baseUrl}/v3/chat/files/image?path=${encodeURIComponent(absolute)}&threadId=${encodeURIComponent(threadId)}`;
    } } : {}),
    openFileInEditor: async (path, threadId, at) => { await daemon().json("POST", "/v3/chat/files/open-editor", { path, threadId, ...at }); },
    listEditors: () => daemon().json("GET", "/v3/chat/editors"),
    readWorkspaceFile: (path, scope) => daemon().json("GET", "/v3/chat/files/read?" + new URLSearchParams({ path, threadId: scope })),
    listFiles: (scope, dir) => daemon().json("GET", "/v3/chat/files/entries?" + new URLSearchParams({ threadId: scope, dir })),
    findFiles: (scope, q) => daemon().json("GET", "/v3/chat/files/find?" + new URLSearchParams({ threadId: scope, q })),
    searchFileContents: (scope, search) => daemon().json("GET", "/v3/chat/files/grep?" + new URLSearchParams({ threadId: scope, q: search.query,
      caseSensitive: String(Boolean(search.caseSensitive)), wholeWord: String(Boolean(search.wholeWord)), regex: String(Boolean(search.regex)) })),
    dispatchGesture: (request) => daemon().json("POST", "/v3/gestures", request),
    brainPeople: () => daemon().json("GET", "/v3/brain/people"),
    promiseCounts: () => daemon().json("GET", "/v3/brain/promises"),
    actOnAsk: (thread, ask, action) => daemon().json("POST", threadPath(thread) + "/asks/" + encodeURIComponent(ask), action),
    listOpenAsks: () => daemon().json("GET", "/v3/chat/asks"),
    skillCatalog: () => daemon().json("GET", "/v3/skills"),
    composerFiles: (scope, query, signal) => daemon().json("GET", "/v3/chat/composer/files?" + composerQuery(scope, query), undefined, signal),
    composerCommands: (scope, signal) => daemon().json("GET", "/v3/chat/composer/commands?" + composerQuery(scope), undefined, signal),
    ...(shell.shareText ? { shareText: (text: string) => shell.shareText!(text) } : {}),
    ...(shell.printPdf ? { printPdf: (html: string) => shell.printPdf!(html) } : {}),
    sendChatMessage: async (id, text, onDelta, selection, onActivity, onDispatched, messageId, attachments, onReply) => {
      const response = await daemon().postStream(threadPath(id) + "/messages", { text, messageId: messageId ?? crypto.randomUUID(), selection, attachments: await upload(attachments) });
      onDispatched?.();
      const reader = response.body?.getReader();
      if (!reader) throw new Error("missing chat stream");
      let result: ChatMessage | undefined;
      let previous = "";
      const parser = createSseParser((event) => {
        if (event.name === "failure") throw new Error("provider turn failed");
        if (event.name === "activity") { const row = parseJson<ChatActivity>(event.data); if (row && typeof row.id === "string") onActivity?.(row); return; }
        if (event.name !== "reply" && event.name !== "done") return;
        const message = parseJson<ChatMessage>(event.data);
        if (!message || message.role !== "assistant" || typeof message.markdown !== "string") throw new Error("invalid chat frame");
        if (onReply) {
          if (typeof message.id !== "string" || !message.id) throw new Error("invalid chat frame");
          onReply(message);
        } else {
          if (message.markdown.startsWith(previous) && message.markdown.length > previous.length) {
            onDelta(message.markdown.slice(previous.length));
          }
          previous = message.markdown;
        }
        if (event.name === "done") result = message;
      });
      try {
        for (;;) {
          const part = await reader.read();
          if (part.done) break;
          parser.push(part.value);
        }
        parser.flush();
      } finally {
        await reader.cancel().catch(() => undefined);
      }
      if (!result) throw new Error("chat stream ended before completion");
      return result;
    },
    memorySequence: () => daemon().json("GET", "/v3/memory/sequence"),
    memoryIndex: () => daemon().json("GET", "/v3/memory"),
    memoryEntity: (id) => daemon().json("GET", "/v3/memory/entities/" + encodeURIComponent(id)),
    memorySearch: (query) => daemon().json("GET", "/v3/memory/search?q=" + encodeURIComponent(query)),
    memoryWritings: () => daemon().json("GET", "/v3/memory/writings"),
    memoryDays: (before, offset, lang) => {
      const query = new URLSearchParams({ offset: String(offset), timezone: Intl.DateTimeFormat().resolvedOptions().timeZone, lang: lang ?? "en" });
      if (before) query.set("before", before);
      return daemon().json("GET", "/v3/memory/days?" + query);
    },
    summarizeDay: (day, offset, lang) => daemon().json("POST", `/v3/memory/days/${day}/summary`, { offset, lang, timezone: Intl.DateTimeFormat().resolvedOptions().timeZone }),
    // preview-only: PR #123 added these to the shared contract; the Electron adapter has no backend for them yet.
    memoryGraph: notConfigured,
    cloudProfile: options.profileCloud && options.cloudOrigin
      ? async () => parseCloudProfileReply(await options.profileCloud!("read", options.cloudOrigin!))
      : notConfigured,
    saveCloudProfile: options.profileCloud && options.cloudOrigin
      ? async (profile) => parseCloudProfileReply(await options.profileCloud!("save", options.cloudOrigin!, profile))
      : undefined,
    connectCards: notConfigured,
    peoplePage: notConfigured,
    copyMarkdownCode: async (code) => {
      try {
        await clipboard.writeText(code);
      } catch {
        throw { kind: "clipboardUnavailable" };
      }
    },
    openMarkdownLink: async (url) => {
      if (!isExternalLink(url)) throw { kind: "invalidLink" };
      try {
        await shell.openExternal(url);
      } catch {
        throw { kind: "openExternalLink" };
      }
    },
  };
}

// ---------------------------------------------------------------------------
// RecordingData: the daemon does not serve recording yet
// ---------------------------------------------------------------------------

async function recordingNotImplemented(method: string): Promise<never> {
  throw new Error(`not implemented: the daemon does not serve recording yet (${method})`);
}

export const electronRecordingData: RecordingData = {
  status: () => recordingNotImplemented("recording.status"),
  start: () => recordingNotImplemented("recording.start"),
  pause: () => recordingNotImplemented("recording.pause"),
  resume: () => recordingNotImplemented("recording.resume"),
  stop: () => recordingNotImplemented("recording.stop"),
  recover: () => recordingNotImplemented("recording.recover"),
  subscribe: async () => () => undefined,
};
