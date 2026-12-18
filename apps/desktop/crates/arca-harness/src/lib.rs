//! Harness v3 core service: a SQLite-backed implementation of
//! `arca_harness_api::HarnessService` with idempotent intake, the run and approval state
//! machines, an ordered event log, orchestrator dispatch and crash recovery. The HTTP and
//! SSE surface is a separate adapter that drives the same trait.

pub mod clock;
pub mod executor;
pub mod orchestrator;
pub mod policy;
pub mod service;

mod store;

pub use service::HarnessCore;
