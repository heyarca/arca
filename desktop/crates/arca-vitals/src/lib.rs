//! HTTP client for the Arca cloud vitals API.
//!
//! The desktop cannot read Apple Health. The iPhone's `VitalsRelay` ships the
//! measured day files to the Arca cloud, and this crate reads the aggregated
//! result back over two GET endpoints:
//!
//! - `GET api/arca/vitals/today` — today's scores, sleep summary, focus
//!   windows, meals, calories and deep measures. The types mirror the
//!   Condition screen's `Condition*` view types one to one, so the IPC layer
//!   can forward them without reshaping.
//! - `GET api/arca/vitals/week` — the weekly focus ledger, the coach advice,
//!   and per-day score summaries.
//!
//! Requests authenticate with the device token minted by `arca-core` sign-in,
//! sent as `Authorization: Bearer <token>` (the Arca server accepts the same
//! token in either the bearer header or the `x-arca-device` header). The
//! origin follows `arca-core`'s cloud endpoint pattern: HTTPS, or loopback
//! HTTP for tests, defaulting to the production Arca origin and overridable
//! through the same `ARCA_DESKTOP_CLOUD_ORIGIN` variable.
//!
//! A response that carries no measurements — HTTP 404, or HTTP 200 with empty
//! content — surfaces as [`VitalsError::HealthUnavailable`]. Like the Swift
//! companion, the client reports a missing measurement as missing; it never
//! invents one and never treats "not measured" as zero.

#![forbid(unsafe_code)]

mod client;
mod error;
mod types;

pub use client::VitalsClient;
pub use error::VitalsError;
pub use types::*;
