//! Orchestrator port. The Harness owns state and intake; the orchestrator (T3 V2 through a
//! later adapter) owns thread execution. `OrchestratorUpdate` is the event feed the adapter
//! forwards into `HarnessCore::apply_update`. `FakeOrchestrator` is the test double.

use std::collections::HashMap;
use std::sync::Mutex;

use arca_harness_api::{
    ApprovalAction, ApprovalSummary, DiffFile, RunSummary, StepStatus, ThreadId, WorkflowStep,
};
use async_trait::async_trait;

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
    Completed,
    Failed {
        code: String,
        message: String,
    },
}

#[async_trait]
pub trait OrchestratorPort: Send + Sync + 'static {
    async fn dispatch(
        &self,
        command_id: &str,
        run: &RunSummary,
        text: &str,
    ) -> Result<DispatchReceipt, OrchestratorError>;
    async fn post_message(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
        text: &str,
    ) -> Result<(), OrchestratorError>;
    async fn stop(&self, command_id: &str, thread_id: &ThreadId) -> Result<(), OrchestratorError>;
    async fn resolve_approval(&self, approval: &ApprovalSummary) -> Result<(), OrchestratorError>;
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
        run: &RunSummary,
        text: &str,
    ) -> Result<DispatchReceipt, OrchestratorError> {
        self.lock().calls.push(RecordedCall::Dispatch {
            command_id: command_id.to_owned(),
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

    async fn stop(&self, command_id: &str, thread_id: &ThreadId) -> Result<(), OrchestratorError> {
        self.lock().calls.push(RecordedCall::Stop {
            command_id: command_id.to_owned(),
            thread_id: thread_id.0.clone(),
        });
        let error = self.lock().stop_error.clone();
        match error {
            Some(message) => Err(OrchestratorError::Unavailable(message)),
            None => Ok(()),
        }
    }

    async fn resolve_approval(&self, approval: &ApprovalSummary) -> Result<(), OrchestratorError> {
        self.lock().calls.push(RecordedCall::ResolveApproval {
            approval_id: approval.approval_id.0.clone(),
        });
        Ok(())
    }
}
