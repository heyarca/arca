//! The executor of this build: the real git push and draft pull request executor is a
//! later task, so every external action fails with a fixed message.

use arca_harness::executor::{ActionExecutor, ExecuteError};
use arca_harness_api::ApprovalAction;
use async_trait::async_trait;

pub const DISABLED_MESSAGE: &str = "external actions are not enabled in this build";

#[derive(Debug, Default, Clone, Copy)]
pub struct DisabledExecutor;

#[async_trait]
impl ActionExecutor for DisabledExecutor {
    async fn execute(&self, _action: &ApprovalAction) -> Result<(), ExecuteError> {
        Err(ExecuteError::Failed(DISABLED_MESSAGE.into()))
    }
}
