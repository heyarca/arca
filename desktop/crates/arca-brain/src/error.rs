//! Error type shared by every Brain store operation.

use thiserror::Error;

/// Errors returned by [`BrainStore`](crate::BrainStore).
#[derive(Debug, Error)]
pub enum BrainError {
    /// SQLite reported a failure.
    #[error("sqlite failure: {0}")]
    Db(#[from] rusqlite::Error),
    /// A JSON value could not be serialized or parsed.
    #[error("json failure: {0}")]
    Json(#[from] serde_json::Error),
    /// A referenced row does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// A write conflicts with an already recorded command, receipt, or merge.
    #[error("conflict: {0}")]
    Conflict(String),
    /// Input failed validation before reaching the database.
    #[error("invalid input: {0}")]
    Invalid(String),
    /// A state transition is not allowed, for example a terminal promise status.
    #[error("invalid transition: {0}")]
    InvalidTransition(String),
    /// The stored data or the store itself is in an unexpected state.
    #[error("internal error: {0}")]
    Internal(String),
}
