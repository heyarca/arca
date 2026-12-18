//! Orchestrator port. The Harness owns state and intake; the orchestrator (T3 V2 through a
//! later adapter) owns thread execution. `OrchestratorUpdate` is the event feed the adapter
//! forwards into `HarnessCore::apply_update`; every update carries its `SourcePosition` so
//! replays deduplicate against the stored watermark. `FakeOrchestrator` is the test double.

use std::collections::HashMap;
use std::sync::Mutex;

use arca_harness_api::{
    ApprovalAction, ApprovalSummary, DiffFile, RunSummary, StepStatus, ThreadId, UserId,
    WorkflowStep,
};
use async_trait::async_trait;
use uuid::Uuid;

use crate::policy::AuthorizedProject;

/// The authenticated principal and the authorized project pinned at intake, passed to every
/// dispatch so the adapter never works from client-supplied identifiers alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionContext {
    pub user: UserId,
    pub project: AuthorizedProject,
}

/// Where an orchestrator update came from: one backend instance, one thread, one source
/// sequence. Replays of the same position are dropped against the stored watermark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePosition {
    pub backend_instance: String,
    pub thread_id: ThreadId,
    pub sequence: u64,
}

/// Stable command id for one keyed operation: each operation domain and every field is
/// length-delimited, so separator-bearing fields cannot collide across domains or arities.
pub fn command_id(domain: &str, fields: &[&str]) -> String {
    const NS: Uuid = Uuid::from_bytes([
        0x7a, 0x72, 0xc6, 0x4a, 0x53, 0xd4, 0x4c, 0x2e, 0x8b, 0x1f, 0x3a, 0x9d, 0xe0, 0x6c, 0x5b,
        0x17,
    ]);
    let mut bytes = Vec::new();
    for field in std::iter::once(domain).chain(fields.iter().copied()) {
        bytes.extend_from_slice(&(field.len() as u64).to_be_bytes());
        bytes.extend_from_slice(field.as_bytes());
    }
    Uuid::new_v5(&NS, &bytes).to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum OrchestratorError {
    #[error("the orchestrator rejected the command: {0}")]
    Rejected(String),
    #[error("the orchestrator is unavailable: {0}")]
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchReceipt {
    pub thread_id: ThreadId,
}

/// Receipt of a delivered stop: the cancellation or interruption was accepted by the
/// orchestrator. Terminal proof still arrives as an `OrchestratorUpdate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopReceipt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchestratorUpdate {
    Started,
    AgentMessage {
        text: String,
    },
    Step {
        step: WorkflowStep,
        status: StepStatus,
    },
    Diff {
        files: Vec<DiffFile>,
    },
    Tests {
        passed: u32,
        failed: u32,
        summary: String,
    },
    ApprovalNeeded {
        action: ApprovalAction,
    },
    /// Terminal evidence that the orchestrator cancelled or interrupted the thread.
    Stopped,
    /// A backend turn started for a previously admitted message. The stable Arca message
    /// command id ties the backend turn to the run's turn lineage.
    TurnStarted {
        message_command_id: String,
        backend_turn_id: String,
    },
    /// The backend finished a turn. `backend_turn_id` names the turn it finished; `None`
    /// means the current/latest turn. A run seals only when its last admitted turn is
    /// finished - a completion for turn A while turn B is queued finishes A only.
    Completed {
        backend_turn_id: Option<String>,
    },
    /// The backend finished a turn with a failure. `backend_turn_id` names the turn it
    /// finished; `None` means the current/latest turn. Sealing follows the same
    /// last-admitted-turn rule as `Completed`.
    Failed {
        code: String,
        message: String,
        backend_turn_id: Option<String>,
    },
}

/// The target state of an orchestrator thread snapshot. `RolledBack` never maps to a
/// terminal run state: it always lands on a held reconciliation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrchestratorSnapshotState {
    Running,
    Completed,
    Failed,
    Stopped,
    RolledBack,
}

/// A thread snapshot: the observed target state plus replacement content. Applied
/// atomically, deduplicated by source watermark like incremental updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorSnapshot {
    pub state: OrchestratorSnapshotState,
    /// The backend turn this snapshot describes; `None` means the current/latest turn.
    pub backend_turn_id: Option<String>,
    /// Replacement assistant text, when the snapshot carries one.
    pub agent_message: Option<String>,
    /// Replacement diff summary. `Some(empty)` CLEARS the previous diff; `None` carries no
    /// diff information.
    pub diff: Option<Vec<DiffFile>>,
    /// Replacement test summary (passed, failed, summary text).
    pub test_result: Option<(u32, u32, String)>,
    /// Failure code and message when `state` is `Failed`.
    pub failure: Option<(String, String)>,
}

#[async_trait]
pub trait OrchestratorPort: Send + Sync + 'static {
    async fn dispatch(
        &self,
        command_id: &str,
        execution: &ExecutionContext,
        run: &RunSummary,
        text: &str,
    ) -> Result<DispatchReceipt, OrchestratorError>;
    async fn post_message(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
        text: &str,
    ) -> Result<(), OrchestratorError>;
    /// Cancels queued work or interrupts the active turn for the thread.
    async fn stop(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
    ) -> Result<StopReceipt, OrchestratorError>;
    /// Notifies the orchestrator that an approval was resolved; `command_id` is the stable
    /// operation id for deduplicating the notification.
    async fn resolve_approval(
        &self,
        command_id: &str,
        approval: &ApprovalSummary,
    ) -> Result<(), OrchestratorError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchBehavior {
    Succeed,
    Rejected,
    Unavailable,
}

const REJECTION_MESSAGE: &str = "synthetic dispatch rejection";
const OUTAGE_MESSAGE: &str = "synthetic orchestrator outage";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedCall {
    Dispatch {
        command_id: String,
        user: String,
        project_id: String,
        repo_path: String,
        run_id: String,
        text: String,
    },
    PostMessage {
        command_id: String,
        thread_id: String,
        text: String,
    },
    Stop {
        command_id: String,
        thread_id: String,
    },
    ResolveApproval {
        command_id: String,
        approval_id: String,
    },
}

#[derive(Debug, Default)]
struct FakeState {
    calls: Vec<RecordedCall>,
    dispatch_behavior: Option<DispatchBehavior>,
    stop_error: Option<String>,
    next_thread: u64,
    threads: HashMap<String, ThreadId>,
}

/// Test double: records every call, fails on demand, and returns the same thread id for a
/// repeated dispatch command id.
#[derive(Debug, Default)]
pub struct FakeOrchestrator {
    state: Mutex<FakeState>,
}

impl FakeOrchestrator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_dispatch_behavior(&self, behavior: DispatchBehavior) {
        self.lock().dispatch_behavior = Some(behavior);
    }

    pub fn fail_stop_with(&self, message: Option<String>) {
        self.lock().stop_error = message;
    }

    pub fn calls(&self) -> Vec<RecordedCall> {
        self.lock().calls.clone()
    }

    pub fn dispatch_calls(&self) -> Vec<RecordedCall> {
        self.lock()
            .calls
            .iter()
            .filter(|call| matches!(call, RecordedCall::Dispatch { .. }))
            .cloned()
            .collect()
    }

    pub fn stop_calls(&self) -> Vec<RecordedCall> {
        self.lock()
            .calls
            .iter()
            .filter(|call| matches!(call, RecordedCall::Stop { .. }))
            .cloned()
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[async_trait]
impl OrchestratorPort for FakeOrchestrator {
    async fn dispatch(
        &self,
        command_id: &str,
        execution: &ExecutionContext,
        run: &RunSummary,
        text: &str,
    ) -> Result<DispatchReceipt, OrchestratorError> {
        self.lock().calls.push(RecordedCall::Dispatch {
            command_id: command_id.to_owned(),
            user: execution.user.0.clone(),
            project_id: execution.project.id.0.clone(),
            repo_path: execution.project.repo_path.to_string_lossy().into_owned(),
            run_id: run.run_id.0.clone(),
            text: text.to_owned(),
        });
        let behavior = self
            .lock()
            .dispatch_behavior
            .unwrap_or(DispatchBehavior::Succeed);
        match behavior {
            DispatchBehavior::Rejected => {
                Err(OrchestratorError::Rejected(REJECTION_MESSAGE.into()))
            }
            DispatchBehavior::Unavailable => {
                Err(OrchestratorError::Unavailable(OUTAGE_MESSAGE.into()))
            }
            DispatchBehavior::Succeed => {
                let mut state = self.lock();
                let thread_id = state.threads.get(command_id).cloned();
                let thread_id = match thread_id {
                    Some(thread_id) => thread_id,
                    None => {
                        state.next_thread += 1;
                        let thread_id = ThreadId(format!("thread-{}", state.next_thread));
                        state
                            .threads
                            .insert(command_id.to_owned(), thread_id.clone());
                        thread_id
                    }
                };
                Ok(DispatchReceipt { thread_id })
            }
        }
    }

    async fn post_message(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
        text: &str,
    ) -> Result<(), OrchestratorError> {
        self.lock().calls.push(RecordedCall::PostMessage {
            command_id: command_id.to_owned(),
            thread_id: thread_id.0.clone(),
            text: text.to_owned(),
        });
        Ok(())
    }

    async fn stop(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
    ) -> Result<StopReceipt, OrchestratorError> {
        self.lock().calls.push(RecordedCall::Stop {
            command_id: command_id.to_owned(),
            thread_id: thread_id.0.clone(),
        });
        let error = self.lock().stop_error.clone();
        match error {
            Some(message) => Err(OrchestratorError::Unavailable(message)),
            None => Ok(StopReceipt),
        }
    }

    async fn resolve_approval(
        &self,
        command_id: &str,
        approval: &ApprovalSummary,
    ) -> Result<(), OrchestratorError> {
        self.lock().calls.push(RecordedCall::ResolveApproval {
            command_id: command_id.to_owned(),
            approval_id: approval.approval_id.0.clone(),
        });
        Ok(())
    }
}
