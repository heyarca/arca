//! Harness v3 API: the request, response and event types and the service contract shared by the
//! Harness service (`arca-harness`) and its clients. Source of the API shape:
//! docs/architecture/v3/ARCHITECTURE.md section 1 (PR #82). Timestamps are RFC 3339 strings in UTC.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

macro_rules! id_type {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "specta", derive(specta::Type))]
        #[serde(transparent)]
        pub struct $name(pub String);
    )*};
}
id_type!(
    RunId,
    ThreadId,
    ProjectId,
    UserId,
    ApprovalId,
    IdempotencyKey
);

/// Run lifecycle from PR #82:
/// accepted -> queued -> running -> succeeded | failed | stopped;
/// running -> awaiting_approval -> running | stopped; running -> needs_reconciliation.
/// Edges not drawn in PR #82 and needed in practice: accepted -> failed (the orchestrator rejected
/// the command), queued -> stopped (stop before the run started), and needs_reconciliation ->
/// running | stopped (an owner lifts the hold with evidence, or a stop is proven).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Accepted,
    Queued,
    Running,
    AwaitingApproval,
    Succeeded,
    Failed,
    Stopped,
    NeedsReconciliation,
}

impl RunState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Stopped)
    }

    pub fn can_transition_to(self, next: RunState) -> bool {
        use RunState::*;
        matches!(
            (self, next),
            (Accepted, Queued)
                | (Accepted, Failed)
                | (Queued, Running)
                | (Queued, Stopped)
                | (Running, Succeeded)
                | (Running, Failed)
                | (Running, Stopped)
                | (Running, AwaitingApproval)
                | (Running, NeedsReconciliation)
                | (AwaitingApproval, Running)
                | (AwaitingApproval, Stopped)
                | (NeedsReconciliation, Running)
                | (NeedsReconciliation, Stopped)
        )
    }
}

/// Approval lifecycle from PR #82: pending -> approved -> executing -> succeeded | failed |
/// needs_reconciliation; a pending approval can also be rejected or expire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ApprovalState {
    Pending,
    Approved,
    Executing,
    Succeeded,
    Failed,
    NeedsReconciliation,
    Rejected,
    Expired,
}

impl ApprovalState {
    pub fn can_transition_to(self, next: ApprovalState) -> bool {
        use ApprovalState::*;
        matches!(
            (self, next),
            (Pending, Approved)
                | (Pending, Rejected)
                | (Pending, Expired)
                | (Approved, Executing)
                | (Executing, Succeeded)
                | (Executing, Failed)
                | (Executing, NeedsReconciliation)
        )
    }
}

/// The only external actions in the MVP (PR #82): an approved git push and a draft pull request.
/// Every field must still match at execution time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ApprovalAction {
    GitPush {
        remote: String,
        branch: String,
        commit: String,
    },
    DraftPullRequest {
        remote: String,
        branch: String,
        commit: String,
        title: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ApprovalSummary {
    pub approval_id: ApprovalId,
    pub run_id: RunId,
    pub state: ApprovalState,
    pub action: ApprovalAction,
    pub expires_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ApprovalDecision {
    Approve,
    Reject,
}

/// The fixed coding workflow drawn on the desktop (PR #82 section 4): intake, worktree, edit,
/// test, review, then approval and pull request when the run asks for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum WorkflowStep {
    Intake,
    Worktree,
    Edit,
    Test,
    Review,
    Approval,
    PullRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    /// Path relative to the project root.
    pub path: String,
    /// The previous path when the file was renamed.
    pub old_path: Option<String>,
    /// Added and removed line counts; `None` when the backend did not report them (show
    /// "unknown", never zero).
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    /// Unified diff text, when it is small enough to send in the event.
    pub patch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RunEventKind {
    StateChanged {
        from: RunState,
        to: RunState,
    },
    UserMessage {
        text: String,
    },
    AgentMessage {
        text: String,
    },
    WorkflowStep {
        step: WorkflowStep,
        status: StepStatus,
    },
    DiffAvailable {
        files: Vec<DiffFile>,
    },
    TestResult {
        passed: u32,
        failed: u32,
        summary: String,
    },
    ApprovalRequested {
        approval: ApprovalSummary,
    },
    ApprovalResolved {
        approval_id: ApprovalId,
        state: ApprovalState,
    },
    Error {
        code: String,
        message: String,
    },
}

/// One event of a run. `sequence` starts at 1 per run, increases by exactly 1, and is the SSE
/// event id clients send back as `Last-Event-ID`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub sequence: u64,
    pub run_id: RunId,
    pub at: String,
    pub kind: RunEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub run_id: RunId,
    pub project_id: ProjectId,
    pub thread_id: Option<ThreadId>,
    pub state: RunState,
    pub last_event_sequence: u64,
    pub created_at: String,
    pub updated_at: String,
}

/// One row of the run list: the run and the first user message as its title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RunListItem {
    pub run: RunSummary,
    pub title: Option<String>,
}

/// The newest runs of the caller, ordered by `updatedAt` descending, at most `RUN_LIST_LIMIT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RunList {
    pub runs: Vec<RunListItem>,
}

pub const RUN_LIST_LIMIT: usize = 200;
/// Titles are the first user message cut to this many characters (Unicode scalar values).
pub const RUN_TITLE_MAX_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CreateRunRequest {
    pub project_id: ProjectId,
    pub text: String,
    pub idempotency_key: IdempotencyKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PostMessageRequest {
    pub text: String,
    pub idempotency_key: IdempotencyKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct StopRunRequest {
    pub idempotency_key: IdempotencyKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRespondRequest {
    pub decision: ApprovalDecision,
    pub idempotency_key: IdempotencyKey,
}

/// Events after a cursor. A cursor older than the retained history, or newer than the run,
/// returns a snapshot (the current summary and every retained event) instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EventsPage {
    Events {
        events: Vec<RunEvent>,
    },
    Snapshot {
        run: RunSummary,
        events: Vec<RunEvent>,
    },
}

/// `GET /v3/identity`: the account this Harness serves. A client refuses a service that is
/// provisioned for a different issuer or user than the one it is signed in as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ServiceIdentity {
    /// Canonical origin of the Arca deployment that issued the user id.
    pub issuer: String,
    pub user_id: UserId,
}

/// The per-user Harness socket, relative to the user's home directory. Local clients connect only
/// through this Unix socket; its parent directory must be owned by the user with mode 0700, and
/// both ends check that the peer runs as the same user id. No bearer secret is used locally.
pub const DEFAULT_SOCKET_PATH: &str = "Library/Application Support/Arca/Harness/harness.sock";

/// The JSON error body of every non-2xx response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HarnessError {
    #[error("not found")]
    NotFound,
    #[error("the request is not allowed for this user")]
    Forbidden,
    #[error("authentication required")]
    Unauthorized,
    #[error("the idempotency key was already used with a different body")]
    IdempotencyConflict,
    #[error("invalid transition from {from:?} to {to:?}")]
    InvalidTransition { from: RunState, to: RunState },
    #[error("the approval expired")]
    ApprovalExpired,
    #[error("the approval was already used")]
    ApprovalConsumed,
    #[error("the orchestrator is unavailable: {0}")]
    Unavailable(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl HarnessError {
    /// HTTP status and stable error code for the JSON error body.
    pub fn status_and_code(&self) -> (u16, &'static str) {
        match self {
            Self::NotFound => (404, "notFound"),
            Self::Forbidden => (403, "forbidden"),
            Self::Unauthorized => (401, "unauthorized"),
            Self::IdempotencyConflict => (409, "idempotencyConflict"),
            Self::InvalidTransition { .. } => (409, "invalidTransition"),
            Self::ApprovalExpired => (410, "approvalExpired"),
            Self::ApprovalConsumed => (409, "approvalConsumed"),
            Self::Unavailable(_) => (503, "unavailable"),
            Self::Internal(_) => (500, "internal"),
        }
    }

    pub fn body(&self) -> ErrorBody {
        ErrorBody {
            code: self.status_and_code().1.to_owned(),
            message: self.to_string(),
        }
    }
}

/// A new event was committed for `run_id`; read it with `events_after`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventCommitted {
    pub run_id: RunId,
    pub sequence: u64,
}

/// Resolves a bearer token to a user. The Harness never trusts a user id sent by the client.
#[async_trait]
pub trait Authenticator: Send + Sync + 'static {
    async fn authenticate(&self, bearer_token: &str) -> Result<UserId, HarnessError>;
}

/// The Harness v3 operations behind the HTTP API (PR #82 section 1). Every method checks that
/// `user` may access the run. `create_run` returns `true` when this call created the run and
/// `false` when the same user and idempotency key already created it with the same body.
#[async_trait]
pub trait HarnessService: Send + Sync + 'static {
    async fn create_run(
        &self,
        user: &UserId,
        request: CreateRunRequest,
    ) -> Result<(RunSummary, bool), HarnessError>;
    /// `GET /v3/runs`: not drawn in PR #82; the desktop run list needs it.
    async fn list_runs(&self, user: &UserId) -> Result<RunList, HarnessError>;
    async fn get_run(&self, user: &UserId, run_id: &RunId) -> Result<RunSummary, HarnessError>;
    async fn events_after(
        &self,
        user: &UserId,
        run_id: &RunId,
        after: Option<u64>,
    ) -> Result<EventsPage, HarnessError>;
    async fn post_message(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessError>;
    async fn stop_run(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessError>;
    async fn respond_approval(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessError>;
    /// Notifications of committed events for live streaming. A lagged receiver re-reads with
    /// `events_after` from its last delivered sequence.
    fn subscribe(&self) -> broadcast::Receiver<EventCommitted>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_follow_pr_82() {
        assert!(RunState::Accepted.can_transition_to(RunState::Queued));
        assert!(RunState::Running.can_transition_to(RunState::AwaitingApproval));
        assert!(RunState::AwaitingApproval.can_transition_to(RunState::Running));
        assert!(!RunState::Succeeded.can_transition_to(RunState::Running));
        assert!(!RunState::Accepted.can_transition_to(RunState::Running));
        assert!(ApprovalState::Pending.can_transition_to(ApprovalState::Approved));
        assert!(!ApprovalState::Approved.can_transition_to(ApprovalState::Pending));
    }

    #[test]
    fn events_use_tagged_camel_case_json() {
        let event = RunEvent {
            sequence: 3,
            run_id: RunId("run-1".into()),
            at: "2026-11-27T00:00:00Z".into(),
            kind: RunEventKind::StateChanged {
                from: RunState::Queued,
                to: RunState::Running,
            },
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["runId"], "run-1");
        assert_eq!(json["kind"]["type"], "stateChanged");
        assert_eq!(json["kind"]["to"], "running");
        assert_eq!(serde_json::from_value::<RunEvent>(json).unwrap(), event);
    }
}
