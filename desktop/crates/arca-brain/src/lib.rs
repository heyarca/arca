//! ARCA Brain — the CRM data layer of the memory and relationship engine.
//!
//! One [`BrainStore`] holds one collection's SQLite ledger: the append-only
//! commit log, episodic events from every channel, entities and their
//! aliases, bi-temporal claims, the bidirectional promise ledger, give/take
//! relationship signals, and gesture receipts. A trigram FTS5 index over
//! entity names and claim values is maintained in the same transaction as
//! the rows it mirrors.
//!
//! The schema and the bi-temporal reading rules follow
//! `docs/architecture/v3/MEMORY-ENGINE.md`; the promise ledger, signal
//! aggregation, and gesture receipts follow
//! `docs/architecture/v3/RELATIONSHIP-OS.md`.
//!
//! Identifiers are deterministic: every mutating call carries a
//! [`Commit`] receipt (`device_id`, `command_id`, `request_hash`), and the
//! rows it creates derive their ids from that receipt. Replaying a commit
//! with the same hash returns the rows the first execution created; the same
//! command id with a different hash is a [`BrainError::Conflict`]. Gesture
//! receipts are keyed by `(user_id, origin, command_id)` the same way.
//!
//! Times are UTC epoch milliseconds; validity and recording intervals are
//! start-inclusive and end-exclusive. Every mutation runs in one
//! transaction, so a state change, its commit, and its search index rows are
//! all written or none are.
//!
//! All methods are blocking. The store keeps one connection behind a mutex,
//! matching the Harness store; async callers reach it through
//! `tokio::task::spawn_blocking`.
//!
//! Tests use in-memory SQLite with synthetic data only; this crate never
//! touches real accounts, transcripts, or endpoints.

#![forbid(unsafe_code)]

mod claims;
mod dossier;
mod entities;
mod error;
mod events;
mod gestures;
mod model;
mod promises;
mod schema;
mod search;
mod signals;
mod store;

pub use error::BrainError;
pub use model::{
    Alias, AliasKind, Claim, ClaimCorrection, ClaimPredicate, Commit, DAY_MS,
    DOSSIER_RECENT_EVENT_LIMIT, DOSSIER_SIGNAL_WINDOW_DAYS, Dossier, Entity, EntityEvent,
    EntityKind, Event, EventChannel, EventRole, EventTrust, FTS_MIN_QUERY_CHARS, GestureInput,
    GestureReceipt, MERGE_MAX_REDIRECT_DEPTH, NewAlias, NewClaim, NewEvent, NewPromise, Promise,
    PromiseStatus, RelationshipTemperature, SEARCH_LIMIT, SearchResults, Signal, SignalDirection,
    SignalInput, TEMPERATURE_HALF_LIFE_DAYS, TEMPERATURE_MIN_SAMPLES, TEMPERATURE_WINDOW_DAYS,
    WriteOutcome,
};
pub use store::BrainStore;
