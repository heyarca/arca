// Types and the data interface for the Harness v3 run and approval API
// (crates/arca-harness-api). Serde camelCase fields; tagged enums use a
// "type" tag with camelCase variants; plain enums are camelCase strings.

import { Channel } from "@tauri-apps/api/core";
import { commands } from "../bindings";
import type { HarnessStreamFrame_Deserialize, HarnessStreamFrame_Serialize } from "../bindings";

export type RunState =
  | "accepted"
  | "queued"
  | "running"
  | "awaitingApproval"
  | "succeeded"
  | "failed"
  | "stopped"
  | "needsReconciliation";

export type ApprovalState =
  | "pending"
  | "approved"
  | "executing"
  | "succeeded"
  | "failed"
  | "needsReconciliation"
  | "rejected"
  | "expired";

export type ApprovalDecision = "approve" | "reject";

export type WorkflowStep = "intake" | "worktree" | "edit" | "test" | "review" | "approval" | "pullRequest";

export type StepStatus = "pending" | "running" | "succeeded" | "failed" | "skipped";

export type DiffFile = { path: string; oldPath?: string | null; additions: number | null; deletions: number | null; patch: string | null };

export type ApprovalAction =
  | { type: "gitPush"; remote: string; branch: string; commit: string }
  | { type: "draftPullRequest"; remote: string; branch: string; commit: string; title: string };

export type ApprovalSummary = {
  approvalId: string;
  runId: string;
  state: ApprovalState;
  action: ApprovalAction;
  expiresAt: string;
};

export type RunEventKind =
  | { type: "stateChanged"; from: RunState; to: RunState }
  | { type: "userMessage"; text: string }
  | { type: "agentMessage"; text: string }
  | { type: "workflowStep"; step: WorkflowStep; status: StepStatus }
  | { type: "diffAvailable"; files: DiffFile[] }
  | { type: "testResult"; passed: number; failed: number; summary: string }
  | { type: "approvalRequested"; approval: ApprovalSummary }
  | { type: "approvalResolved"; approvalId: string; state: ApprovalState }
  | { type: "error"; code: string; message: string };

export type RunEvent = { sequence: number; runId: string; at: string; kind: RunEventKind };

export type RunSummary = {
  runId: string;
  projectId: string;
  threadId: string | null;
  state: RunState;
  lastEventSequence: number;
  createdAt: string;
  updatedAt: string;
};

// Every native page carries the owner generation it was enqueued under, so the run view
// can discard pages from a superseded owner against the current sign-in generation.
export type EventsPage =
  | { type: "events"; ownerGeneration?: number; events: RunEvent[] }
  | { type: "snapshot"; ownerGeneration?: number; run: RunSummary; events: RunEvent[] }
  | { type: "error"; ownerGeneration?: number; code: string };

export type ErrorBody = { code: string; message: string };

export type CreateRunRequest = { projectId: string; text: string; idempotencyKey: string };
export type PostMessageRequest = { text: string; idempotencyKey: string };
export type StopRunRequest = { idempotencyKey: string };
export type ApprovalRespondRequest = { decision: ApprovalDecision; idempotencyKey: string };

// A run row of the list view. The API summary carries no title, so the data
// implementation adds the text of the run's first user message when it has it.
export type RunListItem = { run: RunSummary; title: string | null };

// lastEventId resumes after that sequence, like the SSE Last-Event-ID header;
// null reads the run from the start and delivers a snapshot.
export interface HarnessData {
  /** False for the bundled chat-only daemon, which has no worker run routes. */
  supportsRuns?: boolean;
  listRuns(): Promise<RunListItem[]>;
  createRun(projectId: string, text: string, idempotencyKey: string): Promise<RunSummary>;
  getRun(runId: string): Promise<RunSummary>;
  subscribe(runId: string, lastEventId: number | null, onItem: (page: EventsPage) => void): Promise<() => void>;
  postMessage(runId: string, request: PostMessageRequest): Promise<RunSummary>;
  stopRun(runId: string, request: StopRunRequest): Promise<RunSummary>;
  respondApproval(approvalId: string, request: ApprovalRespondRequest): Promise<ApprovalSummary>;
}

export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}

export function isTerminal(state: RunState): boolean {
  return state === "succeeded" || state === "failed" || state === "stopped";
}

export function mergeEvents(existing: RunEvent[], incoming: RunEvent[]): RunEvent[] {
  const bySequence = new Map(existing.map((event) => [event.sequence, event]));
  for (const event of incoming) bySequence.set(event.sequence, event);
  return [...bySequence.values()].sort((first, second) => first.sequence - second.sequence);
}

// The run view model: the last accepted summary plus the state advanced by
// events. The applied sequence lives once, in the view state, not here.
export type LiveRun = { summary: RunSummary; state: RunState };

// Lifecycle rank per the PR #82 approval contract: pending -> approved ->
// executing -> a final state; pending can also become rejected or expired.
// Sources may only move an approval forward.
export function approvalRank(state: ApprovalState): number {
  switch (state) {
    case "pending": return 0;
    case "approved": return 1;
    case "executing": return 2;
    default: return 3;
  }
}

export function errorBodyOf(error: unknown): ErrorBody | null {
  if (typeof error !== "object" || error === null) return null;
  const fields = error as Record<string, unknown>;
  return typeof fields.code === "string" && typeof fields.message === "string"
    ? { code: fields.code, message: fields.message }
    : null;
}

export function asErrorBody(error: unknown): ErrorBody {
  return errorBodyOf(error) ?? { code: "internal", message: "" };
}

function harnessErrorCode(error: unknown): string {
  if (typeof error !== "object" || error === null || !("kind" in error)) return "internal";
  const kind = (error as { kind: unknown }).kind;
  if (kind === "harness") {
    const cause = (error as { error?: unknown }).error;
    if (typeof cause === "object" && cause !== null && "kind" in cause) {
      const causeKind = (cause as { kind: unknown }).kind;
      if (typeof causeKind === "string") return causeKind;
    }
    return "internal";
  }
  if (kind === "harnessUnavailable") return "unavailable";
  if (kind === "harnessNotLinked") return "unauthorized";
  if (kind === "harnessNotSetUp") return "notAvailable";
  if (kind === "harnessUnsafeSocket") return "unsafeSocket";
  if (kind === "harnessIdentityMismatch") return "identityMismatch";
  return "internal";
}

// Screens consume ErrorBody codes, so every native harness failure is mapped once here.
async function callHarness<T>(
  command: () => Promise<{ status: "ok"; data: T } | { status: "error"; error: unknown }>,
): Promise<T> {
  const result = await command();
  if (result.status === "error") throw { code: harnessErrorCode(result.error), message: "" };
  return result.data;
}

export const nativeHarnessData: HarnessData = {
  listRuns: async () => (await callHarness(commands.harnessListRuns)).runs,
  createRun: (projectId, text, idempotencyKey) =>
    callHarness(() => commands.harnessCreateRun(projectId, text, idempotencyKey)),
  getRun: (runId) => callHarness(() => commands.harnessGetRun(runId)),
  subscribe: async (runId, lastEventId, onItem) => {
    const channel = new Channel<HarnessStreamFrame_Deserialize>();
    let open = true;
    channel.onmessage = (raw) => {
      // The harness sends the serialized wire phase, so the deserialize-side optional
      // fields are always present in channel payloads. Every page carries the owner
      // generation it was enqueued under for the run view to fence against.
      const frame = raw as HarnessStreamFrame_Serialize;
      if (!open) return;
      const item = frame.item;
      if (item.type === "event") onItem({ type: "events", ownerGeneration: frame.ownerGeneration, events: [item.event] });
      else if (item.type === "snapshot") onItem({ type: "snapshot", ownerGeneration: frame.ownerGeneration, run: item.run, events: item.events });
      else if (item.type === "error") {
        open = false;
        onItem({ type: "error", ownerGeneration: frame.ownerGeneration, code: harnessErrorCode({ kind: "harness", error: item.error }) });
      }
      else open = false;
    };
    const subscriptionId = await callHarness(() =>
      commands.harnessSubscribe(runId, lastEventId, channel),
    );
    return () => {
      if (!open) return;
      open = false;
      void commands.harnessUnsubscribe(subscriptionId);
    };
  },
  postMessage: (runId, request) =>
    callHarness(() => commands.harnessPostMessage(runId, request.text, request.idempotencyKey)),
  stopRun: (runId, request) =>
    callHarness(() => commands.harnessStopRun(runId, request.idempotencyKey)),
  respondApproval: (approvalId, request) =>
    callHarness(() =>
      commands.harnessRespondApproval(approvalId, request.decision, request.idempotencyKey),
    ),
};
