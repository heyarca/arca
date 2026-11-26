use std::time::Duration;

use arca_core::transport::{HeaderMap, HttpError};
use thiserror::Error;

/// Waiting this long after a 429 without a usable Retry-After is long enough
/// for a provider quota window without looking stalled to the user.
pub(crate) const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, Error)]
pub enum TranscribeError {
    #[error("Cloud transcription needs Arca Cloud enrollment and consent first.")]
    ConsentRequired,
    #[error("The Arca Cloud origin must be HTTPS or a local loopback HTTP origin.")]
    InvalidOrigin,
    #[error("Arca Cloud rejected the device credential; enroll this device again.")]
    Unauthorized,
    #[error("Arca Cloud rate limited transcription; wait before retrying.")]
    RateLimited { retry_after: Duration },
    #[error("Arca Cloud refused this clip as too large to split further.")]
    TooLarge,
    #[error("The upload timed out; the chunk stays pending for a later retry.")]
    TimedOut,
    #[error("Arca Cloud returned HTTP {status} from /api/arca/transcribe.")]
    Server { status: u16 },
    #[error("Arca Cloud returned an invalid transcription response.")]
    InvalidResponse,
    #[error("Cloud transcription transport failed: {0}")]
    Http(HttpError),
    #[error("The saved transcription queue is unreadable or does not match this recording.")]
    InvalidQueue,
    #[error("Recording or transcription state file operation failed: {error}")]
    Io {
        #[from]
        error: std::io::Error,
    },
    #[error("Transcription state serialization failed: {error}")]
    Json {
        #[from]
        error: serde_json::Error,
    },
}

/// Retry-After may carry delay-seconds or an HTTP-date (RFC 9110); an absent
/// or unparseable value falls back to [`DEFAULT_RETRY_AFTER`]. A date already
/// in the past means an immediate retry.
pub(crate) fn retry_after(headers: &HeaderMap, now: std::time::SystemTime) -> Duration {
    headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| parse_retry_after(value, now))
        .unwrap_or(DEFAULT_RETRY_AFTER)
}

pub(crate) fn parse_retry_after(value: &str, now: std::time::SystemTime) -> Option<Duration> {
    let trimmed = value.trim();
    if let Ok(seconds) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let at = super::time::parse_http_date(trimmed)?;
    let now_unix = now.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let at = u64::try_from(at).ok()?;
    Some(Duration::from_secs(at.saturating_sub(now_unix)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn at(unix: u64) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_secs(unix)
    }

    #[test]
    fn retry_after_accepts_seconds_and_http_dates() {
        assert_eq!(parse_retry_after("7", at(0)), Some(Duration::from_secs(7)));
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", at(784111748)),
            Some(Duration::from_secs(29))
        );
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:49:37 GMT", at(9999999999)),
            Some(Duration::from_secs(0))
        );
        assert_eq!(parse_retry_after("soon", at(0)), None);
        assert_eq!(retry_after(&HeaderMap::new(), at(0)), DEFAULT_RETRY_AFTER);
    }
}
