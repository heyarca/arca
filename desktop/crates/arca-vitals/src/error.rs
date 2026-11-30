use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Everything that can go wrong while reading the vitals API. The variants
/// the Condition screen needs to distinguish — nothing relayed yet, sign-in
/// required, throttled — are named; everything else stays generic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum VitalsError {
    #[error("No vitals are available for this account yet.")]
    HealthUnavailable,
    #[error("Sign in to Arca to read your vitals.")]
    Unauthorized,
    #[error("Arca rate limited this request. Try again in {retry_after_seconds} seconds.")]
    RateLimited {
        retry_after_seconds: Option<u32>,
    },
    #[error("The vitals request timed out.")]
    Timeout,
    #[error("The Arca cloud is offline or unreachable.")]
    Network,
    #[error("Arca returned an invalid vitals response.")]
    InvalidResponse,
    #[error("Arca returned more vitals data than the desktop reads in one response.")]
    ResponseTooLarge,
    #[error("The vitals origin must be HTTPS or a local loopback HTTP origin.")]
    InvalidOrigin,
    #[error("The stored device credential is missing or malformed.")]
    InvalidCredential,
    #[error("Could not initialize the vitals client.")]
    Initialization,
    #[error("Arca returned HTTP {status} from the vitals API.")]
    Http { status: u16 },
}
