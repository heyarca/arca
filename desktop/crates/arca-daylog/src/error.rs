use thiserror::Error;

/// Everything that can fail while tracking app usage or generating a day digest.
///
/// Not `Clone`/`PartialEq`: the `#[from]` IO and JSON variants carry the
/// underlying errors, which have no stable identity. Callers match on variants
/// instead of comparing whole values.
#[derive(Debug, Error)]
pub enum DayLogError {
    #[error("The Day Log file operation failed: {error}")]
    Io {
        #[from]
        error: std::io::Error,
    },
    #[error("The Day Log state serialization failed: {error}")]
    Json {
        #[from]
        error: serde_json::Error,
    },
    #[error("The day folder must be a YYYY-MM-DD date: {input}")]
    InvalidDate { input: String },
    #[error("Could not determine the local UTC offset for the day boundary.")]
    LocalTime,
    #[error("Activity tracking is already running.")]
    AlreadyTracking,
    #[error("The activity tracking thread stopped unexpectedly.")]
    TrackingThreadFailed,
    #[error("Activity tracking polls NSWorkspace, which only exists on macOS.")]
    UnsupportedPlatform,
    #[error("The Anthropic origin must be HTTPS or a local loopback HTTP origin.")]
    InvalidOrigin,
    #[error("The Anthropic API key contains characters that cannot be sent as a header value.")]
    InvalidApiKey,
    #[error("The Anthropic Messages API call failed: {error}")]
    Http {
        #[from]
        error: arca_core::transport::HttpError,
    },
    #[error("The Anthropic Messages API returned HTTP {status}: {message}")]
    Api { status: u16, message: String },
    #[error("Couldn't parse the day digest response.")]
    InvalidResponse,
}
