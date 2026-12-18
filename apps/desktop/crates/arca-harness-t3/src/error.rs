//! Adapter errors.

use arca_t3::T3Error;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum T3AdapterError {
    #[error("the T3 endpoint refused the adapter: {0}")]
    Connection(String),
    #[error("the adapter state directory is unusable: {0}")]
    State(String),
}

impl T3AdapterError {
    /// Maps a client transport failure onto the adapter error. Command
    /// rejections are not adapter construction failures and never take this
    /// path; they surface through `OrchestratorError`.
    pub fn from_client(error: T3Error) -> Self {
        Self::Connection(error.to_string())
    }
}
