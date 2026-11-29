use crate::frame::RpcExitFailure;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum T3Error {
    #[error("The T3 endpoint is not reachable or not a permitted WebSocket origin: {0}")]
    Connection(String),
    /// The `GET /ws` upgrade handshake was refused with an HTTP status
    /// (docs/rust-rewrite/t3.md: the server rejects the socket before
    /// accepting it). The status is the real handshake status, so callers
    /// can tell an auth refusal (401, 403) from a version or availability
    /// refusal without parsing error text.
    #[error("The T3 server refused the WebSocket upgrade with HTTP {status}")]
    UpgradeRefused { status: u16 },
    #[error("The T3 server sent a malformed or unexpected {tag} frame: {message}")]
    Protocol { tag: String, message: String },
    #[error("The T3 server rejected the request: {summary}")]
    Rejected {
        summary: String,
        failure: RpcExitFailure,
    },
    #[error("The T3 connection closed: {0}")]
    Closed(String),
}

impl T3Error {
    pub fn protocol(tag: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Protocol {
            tag: tag.into(),
            message: message.into(),
        }
    }

    pub fn rejected(failure: RpcExitFailure) -> Self {
        let summary = failure
            .errors
            .iter()
            .filter_map(|error| {
                error
                    .message
                    .clone()
                    .or_else(|| error.tag.clone().map(|tag| format!("error {tag}")))
            })
            .collect::<Vec<_>>()
            .join("; ");
        let summary = if summary.is_empty() {
            "unknown failure".to_string()
        } else {
            summary
        };
        Self::Rejected { summary, failure }
    }

    pub fn first_error_payload(&self) -> Option<&Value> {
        match self {
            Self::Rejected { failure, .. } => failure.errors.first().map(|error| &error.raw),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::RpcErrorEnvelope;

    fn failure_with(tag: Option<&str>, message: Option<&str>) -> RpcExitFailure {
        RpcExitFailure {
            errors: vec![RpcErrorEnvelope {
                tag: tag.map(str::to_string),
                message: message.map(str::to_string),
                raw: Value::Null,
            }],
        }
    }

    #[test]
    fn rejected_summary_prefers_message_then_tag() {
        let with_message = T3Error::rejected(failure_with(Some("SomeError"), Some("went wrong")));
        assert_eq!(
            with_message.to_string(),
            "The T3 server rejected the request: went wrong"
        );

        let with_tag_only = T3Error::rejected(failure_with(Some("SomeError"), None));
        assert_eq!(
            with_tag_only.to_string(),
            "The T3 server rejected the request: error SomeError"
        );

        let empty = T3Error::rejected(failure_with(None, None));
        assert_eq!(
            empty.to_string(),
            "The T3 server rejected the request: unknown failure"
        );
    }
}
