//! ARCA Brain — the CRM data layer of the memory and relationship engine.
//!
//! One [`BrainStore`] holds one collection's SQLite ledger: the append-only
//! commit log, episodic events from every channel, entities and their
//! aliases, bi-temporal claims backed by multi-source evidence
//! ([`claim_evidence`]), the promise ledger with its `promise_history`
//! state machine, document-shaped relationship signals, gesture receipts
//! and their Brain-side markers, the `search_docs`/`search_fts` span index,
//! and the commit-adjacent stores (connector cursors, extraction queue,
//! review candidates, device deltas, execution requests). Entity names and
//! claim values are additionally indexed into trigram FTS5 in the same
//! transaction as the rows they mirror, and a sqlite-vec vector index can
//! be loaded on demand for the recall half of the search stack
//! ([`rrf_fuse`] fuses the ranked lists).
//!
//! The schema and the bi-temporal reading rules follow
//! `docs/architecture/v3/MEMORY-ENGINE.md`; the promise ledger, signal
//! aggregation, and gesture records follow
//! `docs/architecture/v3/RELATIONSHIP-OS.md`.
//!
//! Identifiers are deterministic: every mutating call carries a
//! [`Commit`] receipt (`device_id`, `command_id`, `request_hash`), and the
//! rows it creates derive their ids from that receipt. Replaying a commit
//! with the same hash returns the rows the first execution created; the same
//! command id with a different hash is a [`BrainError::Conflict`]. Gesture
//! receipts are keyed by `(user_id, origin, command_id)` the same way. AI
//! writes take the identical path and mark their claims with
//! [`Provenance::Ai`]; user assertions mark [`Provenance::User`], confirmed
//! facts [`Provenance::Verified`], and dossier surfaces badge the
//! AI-derived rows.
//!
//! Times are UTC epoch milliseconds; validity and recording intervals are
//! start-inclusive and end-exclusive. Every mutation runs in one
//! transaction, so a state change, its commit, and its search index rows are
//! all written or none are. After the commit, the affected entity ids are
//! published on the in-process change feed
//! ([`subscribe`](BrainStore::subscribe)); the IPC layer bridges that feed
//! to live dossier and chat updates. Replays publish nothing.
//!
//! Promise state transitions are commit-based with optimistic concurrency:
//! [`set_promise_state`](BrainStore::set_promise_state) takes the head
//! sequence the caller's view is based on and returns
//! [`BrainError::VersionConflict`] with both sequences on a stale view, as
//! the command API prescribes.
//!
//! All methods are blocking. The store keeps one connection behind a mutex,
//! matching the Harness store; async callers reach it through
//! `tokio::task::spawn_blocking`.
//!
//! Tests use in-memory SQLite, a migrated version 1 fixture, and synthetic
//! data only; this crate never touches real accounts, transcripts, or
//! endpoints.

// `deny` rather than `forbid` so the one module that must call the
// sqlite-vec extension entry points can scope an `allow` to those two calls
// (see src/vector.rs); unsafe stays banned everywhere else.
#![deny(unsafe_code)]
#![allow(clippy::too_many_arguments)]

mod claims;
mod dossier;
mod entities;
mod error;
mod events;
mod gestures;
mod memory;
mod model;
mod notes;
mod person_merges;
mod person_reviews;
mod person_views;

mod promises;
mod reviews;
mod schema;
mod search;
mod signals;
mod store;
mod vector;

pub use error::BrainError;
pub use gestures::gesture_id;
pub use memory::{Decision, MemoryEntry, MemoryIndex};
pub use model::{
    Alias, AliasKind, CONTACT_HALF_LIFE_DAYS, CONTACT_WINDOW_DAYS, ChangeEvent, Citation, Claim,
    ClaimCorrection, ClaimEvidence, ClaimEvidenceInput, ClaimPredicate, Commit, ContactHeat,
    DAY_MS, DOSSIER_RECENT_EVENT_LIMIT, DOSSIER_SIGNAL_WINDOW_DAYS, Dossier, DueSpec,
    EMBEDDING_DIMENSION, Entity, EntityEvent, EntityKind, Event, EventChannel, EventRole,
    EventTrust, EvidencePolarity, FTS_MIN_QUERY_CHARS, GestureInput, GestureMark, GestureMarkInput,
    GestureReceipt, MERGE_MAX_REDIRECT_DEPTH, NewAlias, NewClaim, NewEvent, NewPromise,
    NewSearchDoc, Promise, PromiseHistoryRow, PromiseState, PromiseStatus, Provenance, RRF_K,
    RelationshipTemperature, SEARCH_LIMIT, SearchDoc, SearchDocHit, SearchResults, Signal,
    SignalInput, SignalKind, SimilarDocHit, SourceSpan, TEMPERATURE_HALF_LIFE_DAYS,
    TEMPERATURE_MIN_SAMPLES, TEMPERATURE_WINDOW_DAYS, WriteOutcome, rrf_fuse,
};
pub use notes::{NOTE_MAX_BYTES, Note, note_search_text, note_title};
pub use reviews::ReviewCandidate;
pub use store::{BrainStore, ChangeSubscription};

pub use entities::{MeetingPerson, PersonLookup, person_name_key};
pub use person_reviews::{compatible_person_names, given_name, same_person_name};
