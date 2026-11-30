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
import type {
  DesktopData,
  MeetingList,
  MeetingRead,
  ChatThread,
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
import type { ElectronSignIn } from "./electronSignIn";

const RECONNECT_DELAYS_MS = [250, 500, 1_000, 2_000, 4_000, 8_000];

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
}

export function electronHarnessData(options: ElectronHarnessOptions): HarnessData {
  const { client, ownerGeneration } = options;
  const reconnectDelaysMs = options.reconnectDelaysMs ?? RECONNECT_DELAYS_MS;

  const listRuns = async (): Promise<RunListItem[]> => {
    const list = await client.json<RunListWire>("GET", "/v3/runs");
    return list.runs;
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

  return { listRuns, createRun, getRun, subscribe, postMessage, stopRun, respondApproval };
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

export interface ElectronDesktopOptions {
  signIn: ElectronSignIn;
  shell: { openExternal(url: string): Promise<void> };
  clipboard: { writeText(text: string): Promise<void> };
}

export function electronDesktopData(options: ElectronDesktopOptions): DesktopData {
  const { signIn, shell, clipboard } = options;

  const scopedOffline = <T extends MeetingList | MeetingRead>(value: T) => ({
    generation: signIn.relayGeneration(),
    value,
  });

  /// The destination policy of src-tauri links.rs, so the Electron shell opens
  /// exactly the links the Tauri opener accepts.
  const isExternalLink = (destination: string): boolean => {
    if (/[\\\s]/.test(destination) || /[\p{Cc}\p{Cf}]/u.test(destination)) return false;
    if (/%(?![0-9A-Fa-f]{2})/.test(destination)) return false;
    let decoded: string;
    try {
      decoded = decodeURIComponent(destination);
    } catch {
      return false;
    }
    if (/[\p{Cc}\p{Cf}]/u.test(decoded)) return false;
    const schemeSplit = destination.split(":");
    if (schemeSplit.length < 2) return false;
    const scheme = schemeSplit[0] ?? "";
    const rest = destination.slice(scheme.length + 1);
    if (scheme.toLowerCase() === "mailto") {
      if (destination.includes("?") || destination.includes("#")) return false;
      return validEmail(decoded.slice(7));
    }
    if (scheme.toLowerCase() !== "http" && scheme.toLowerCase() !== "https") return false;
    const authority = rest.startsWith("//")
      ? (rest.slice(2).split(/[/?#]/)[0] ?? "")
      : "";
    if (authority === "" || authority.includes("@")) return false;
    try {
      const url = new URL(destination);
      if (url.username !== "" || url.password !== "") return false;
      const host = url.hostname;
      if (host.includes(":")) return true;
      return validDomain(host.endsWith(".") ? host.slice(0, -1) : host);
    } catch {
      return false;
    }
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
    listChatThreads: () => Promise.resolve([] satisfies ChatThread[]),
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

function validEmail(address: string): boolean {
  const at = address.indexOf("@");
  if (at === -1) return false;
  const local = address.slice(0, at);
  const host = address.slice(at + 1);
  if (local.length > 64 || address.length > 254 || !host.includes(".")) return false;
  return local.split(".").every((atom) =>
    atom !== "" && [...atom].every((ch) => /[A-Za-z0-9!#$&'*+/=_`{|}~.-]/.test(ch)),
  ) && validDomain(host);
}

function validDomain(host: string): boolean {
  return host.split(".").every((label) =>
    label.length >= 1 && label.length <= 63 && /[A-Za-z0-9]/.test(label[0] ?? "") &&
    /[A-Za-z0-9]/.test(label[label.length - 1] ?? "") &&
    [...label].every((ch) => /[A-Za-z0-9-]/.test(ch)),
  );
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

