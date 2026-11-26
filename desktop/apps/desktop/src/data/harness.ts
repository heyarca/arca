// Types and the data interface for the Harness v3 run and approval API
// (crates/arca-harness-api). Serde camelCase fields; tagged enums use a
// "type" tag with camelCase variants; plain enums are camelCase strings.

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

export type DiffFile = { path: string; additions: number; deletions: number; patch: string | null };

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

export type EventsPage =
  | { type: "events"; events: RunEvent[] }
  | { type: "snapshot"; run: RunSummary; events: RunEvent[] };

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

function notAvailable(): never {
  throw { code: "notAvailable", message: "The native Harness bindings are not connected in this build." };
}

// Placeholder until the integrator wires the generated Tauri bindings; the
// implementation lives here so no screen touches the native layer directly.
export const nativeHarnessData: HarnessData = {
  listRuns: async () => notAvailable(),
  createRun: async () => notAvailable(),
  getRun: async () => notAvailable(),
  subscribe: async () => notAvailable(),
  postMessage: async () => notAvailable(),
  stopRun: async () => notAvailable(),
  respondApproval: async () => notAvailable(),
};
