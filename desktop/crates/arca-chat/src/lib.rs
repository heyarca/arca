//! Device-local chat threads and the streaming model clients behind the desktop
//! Chat screen. Threads and messages persist in a per-install SQLite database.
//! Replies stream from the Anthropic Messages API, with the OpenAI Responses API
//! as the fallback, using the user's own key. Keys never enter logs, errors or
//! Debug output.

#![forbid(unsafe_code)]

mod client;
mod key;
mod prompt;
mod store;

use thiserror::Error;

pub use client::{
    ChatClient, DEFAULT_ANTHROPIC_ENDPOINT, DEFAULT_ANTHROPIC_MODEL, DEFAULT_OPENAI_ENDPOINT,
    DEFAULT_OPENAI_MODEL, MAX_OUTPUT_TOKENS, Provider, Turn,
};
pub use key::{ApiKey, KeyError, from_secret_file, from_store};
pub use prompt::SYSTEM_PROMPT;
pub use store::{ChatMessage, ChatRole, ChatStore, ChatThread, TITLE_MAX_CHARS, thread_title};

/// Everything the Chat screen can hit: local storage failures and model
/// request failures. Error values carry no request or key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ChatError {
    #[error("Chat storage failed.")]
    Persistence,
    #[error("That conversation does not exist.")]
    NotFound,
    #[error("The model service could not be reached.")]
    Transport,
    #[error("The model service returned HTTP {status}.")]
    Api { status: u16 },
    #[error("The model reported an error for this request.")]
    Provider,
    #[error("The model response could not be understood.")]
    InvalidResponse,
}

impl From<rusqlite::Error> for ChatError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Persistence
    }
}

#[cfg(test)]
mod tests;
