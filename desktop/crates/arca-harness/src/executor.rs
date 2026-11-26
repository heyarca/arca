//! External action execution for approved approvals. A real git push or pull request
//! executor is a later task; the trait and the test double live here. The executor receives
//! the full approved binding so it can verify the pinned repository, reference and action
//! digest immediately before the effect.

use std::sync::Mutex;

use arca_harness_api::{ApprovalAction, RunId, UserId};
use async_trait::async_trait;

use crate::policy::AuthorizedProject;

#[derive(Debug, thiserror::Error)]
pub enum ExecuteError {
    #[error("the action failed: {0}")]
    Failed(String),
    #[error("the action outcome is unknown: {0}")]
    Unknown(String),
}

/// One approved execution: the run, the authorized project pinned at intake, the exact
/// action, its immutable digest, and the user who approved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedExecution {
    pub run_id: RunId,
    pub project: AuthorizedProject,
    pub action: ApprovalAction,
    pub action_digest: String,
    pub approver: UserId,
}

#[async_trait]
pub trait ActionExecutor: Send + Sync + 'static {
    /// `Err(ExecuteError::Unknown)` reports an outcome that is not known; the approval then
    /// moves to `needs_reconciliation` and the run enters a reconciliation hold.
    async fn execute(&self, execution: &ApprovedExecution) -> Result<(), ExecuteError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutorBehavior {
    Succeed,
    Fail,
    Unknown,
}

const FAILED_MESSAGE: &str = "synthetic executor failure";
const UNKNOWN_MESSAGE: &str = "synthetic unknown outcome";

#[derive(Debug, Default)]
pub struct FakeExecutor {
    state: Mutex<FakeState>,
}

#[derive(Debug, Default)]
struct FakeState {
    calls: Vec<ApprovedExecution>,
    behavior: Option<ExecutorBehavior>,
}

impl FakeExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_behavior(&self, behavior: ExecutorBehavior) {
        self.lock().behavior = Some(behavior);
    }

    pub fn calls(&self) -> Vec<ApprovedExecution> {
        self.lock().calls.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[async_trait]
impl ActionExecutor for FakeExecutor {
    async fn execute(&self, execution: &ApprovedExecution) -> Result<(), ExecuteError> {
        self.lock().calls.push(execution.clone());
        let behavior = self.lock().behavior.unwrap_or(ExecutorBehavior::Succeed);
        match behavior {
            ExecutorBehavior::Succeed => Ok(()),
            ExecutorBehavior::Fail => Err(ExecuteError::Failed(FAILED_MESSAGE.into())),
            ExecutorBehavior::Unknown => Err(ExecuteError::Unknown(UNKNOWN_MESSAGE.into())),
        }
    }
}
