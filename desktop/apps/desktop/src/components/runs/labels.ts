import type { ApprovalState, RunState, StepStatus, WorkflowStep } from "../../data/harness";
import type { StringKey } from "../../strings/catalog";

export const runStateKey: Record<RunState, StringKey> = {
  accepted: "stateAccepted",
  queued: "stateQueued",
  running: "stateRunning",
  awaitingApproval: "stateAwaitingApproval",
  succeeded: "stateSucceeded",
  failed: "stateFailed",
  stopped: "stateStopped",
  needsReconciliation: "stateNeedsReconciliation",
};

export const stepStatusKey: Record<StepStatus, StringKey> = {
  pending: "stepPending",
  running: "stateRunning",
  succeeded: "stateSucceeded",
  failed: "stateFailed",
  skipped: "stepSkipped",
};

export const workflowStepKey: Record<WorkflowStep, StringKey> = {
  intake: "stepIntake",
  worktree: "stepWorktree",
  edit: "stepEdit",
  test: "stepTest",
  review: "stepReview",
  approval: "stepApproval",
  pullRequest: "stepPullRequest",
};

export const approvalStateKey: Record<ApprovalState, StringKey> = {
  pending: "stateAwaitingApproval",
  approved: "approvalApproved",
  executing: "approvalExecuting",
  succeeded: "stateSucceeded",
  failed: "stateFailed",
  needsReconciliation: "stateNeedsReconciliation",
  rejected: "approvalRejected",
  expired: "approvalExpired",
};

// The fixed coding workflow from PR #82; approval and pull request appear only
// when the run raises them.
export const fixedSteps: readonly WorkflowStep[] = ["intake", "worktree", "edit", "test", "review"];
export const conditionalSteps: readonly WorkflowStep[] = ["approval", "pullRequest"];

const errorKeys: Record<string, StringKey> = {
  notFound: "errNotFound",
  forbidden: "errForbidden",
  unauthorized: "errUnauthorized",
  idempotencyConflict: "errIdempotencyConflict",
  invalidTransition: "errInvalidTransition",
  approvalExpired: "errApprovalExpired",
  approvalConsumed: "errApprovalConsumed",
  unavailable: "errUnavailable",
  internal: "errInternal",
  notAvailable: "errNotAvailable",
  unsafeSocket: "errUnsafeSocket",
  identityMismatch: "errIdentityMismatch",
};

export function errorKey(code: string): StringKey {
  return errorKeys[code] ?? "loadError";
}

export function interpolate(template: string, values: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (whole, name: string) => values[name] ?? whole);
}
