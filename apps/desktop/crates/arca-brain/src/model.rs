//! Public record and input types for the Brain store.
//!
//! Shapes follow the SQLite DDL and boundary types in
//! `docs/architecture/v3/MEMORY-ENGINE.md` and the ledger rules in
//! `docs/architecture/v3/RELATIONSHIP-OS.md`. Times are UTC epoch
//! milliseconds; validity and recording intervals are start-inclusive and
//! end-exclusive; `seq` values only compare within the same collection.

use serde::{Deserialize, Serialize};

use crate::error::BrainError;

/// Fixed namespace for the deterministic identifiers. Every stored id is a
/// UUIDv5 over the device and command ids (or over row content when no
/// command is involved), so replaying a command resolves to the row it
/// created instead of inserting a duplicate.
const ID_NAMESPACE: uuid::Uuid = uuid::Uuid::from_u128(0x4152_4341_4252_4149_4E5F_5653_0000_0001);

pub(crate) fn derived_id(domain: &str, key: &str) -> String {
    uuid::Uuid::new_v5(&ID_NAMESPACE, format!("{domain}\u{1f}{key}").as_bytes()).to_string()
}

/// One day in epoch milliseconds.
pub const DAY_MS: i64 = 86_400_000;
/// Observation window for relationship temperature, per the give/take ledger.
pub const TEMPERATURE_WINDOW_DAYS: i64 = 90;
/// Half-life of the give/take decay, per `Give = sum(weight * 0.5 ** (ageDays / 45))`.
pub const TEMPERATURE_HALF_LIFE_DAYS: f64 = 45.0;
/// Below this many observed helps in the window the temperature is "insufficient observation".
pub const TEMPERATURE_MIN_SAMPLES: i64 = 3;
/// Half-life of the direct-contact heat decay, per `heat = sum(0.5 ** (ageDays / 30))`.
pub const CONTACT_HALF_LIFE_DAYS: f64 = 30.0;
/// Contact-heat observation window, in days.
pub const CONTACT_WINDOW_DAYS: i64 = 90;
/// Recent-event section size of a dossier.
pub const DOSSIER_RECENT_EVENT_LIMIT: i64 = 10;
/// Signal window of a dossier, in days.
pub const DOSSIER_SIGNAL_WINDOW_DAYS: i64 = 90;
/// Maximum rows returned per section of [`search`](crate::BrainStore::search).
pub const SEARCH_LIMIT: usize = 20;
/// FTS5 trigram tokens need at least three characters; shorter queries fall
/// back to prefix matching over display names and aliases.
pub const FTS_MIN_QUERY_CHARS: usize = 3;
/// Legacy client traversal limit. Page membership follows the entire chain.
pub const MERGE_MAX_REDIRECT_DEPTH: usize = 8;
/// Embedding dimension of the initial vector index configuration.
pub const EMBEDDING_DIMENSION: usize = 384;
/// Constant k of Reciprocal Rank Fusion: `score(d) = sum(1 / (RRF_K + rank(d)))`.
pub const RRF_K: f64 = 60.0;

macro_rules! stored_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident => $text:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(
                #[serde(rename = $text)]
                $variant
            ),+
        }
        impl $name {
            /// Canonical text stored in the database column.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
            pub(crate) fn from_db(text: &str) -> Result<Self, BrainError> {
                match text {
                    $($text => Ok(Self::$variant),)+
                    other => Err(BrainError::Internal(format!(
                        concat!("unknown stored ", stringify!($name), ": {}"),
                        other
                    ))),
                }
            }
        }
    };
}

stored_enum!(
    /// The four entity kinds the memory engine starts with.
    EntityKind {
        Person => "person",
        Org => "org",
        Project => "project",
        Topic => "topic",
    }
);

stored_enum!(
    /// Channels an episodic event can arrive from, per the memory engine envelope.
    EventChannel {
        Recording => "recording",
        Telegram => "telegram",
        Slack => "slack",
        IMessage => "imessage",
        Email => "email",
        Browser => "browser",
        Calendar => "calendar",
        Meeting => "meeting",
        User => "user",
        T3 => "t3",
        Legacy => "legacy",
    }
);

stored_enum!(
    /// Trust level of an event source.
    EventTrust {
        Verified => "verified",
        Direct => "direct",
        External => "external",
        Derived => "derived",
    }
);

stored_enum!(
    /// Kinds of entity alias keys.
    AliasKind {
        Name => "name",
        Email => "email",
        Phone => "phone",
        Handle => "handle",
        Speaker => "speaker",
    }
);

impl AliasKind {
    /// Only provider-invariant identities may be marked verified.
    pub fn can_be_verified(self) -> bool {
        matches!(self, Self::Email | Self::Phone | Self::Handle)
    }
}

stored_enum!(
    /// Role of an entity in an event.
    EventRole {
        Speaker => "speaker",
        Sender => "sender",
        Recipient => "recipient",
        Attendee => "attendee",
        Mentioned => "mentioned",
    }
);

stored_enum!(
    /// Registered claim predicates. Object-bearing predicates must carry
    /// `object_entity_id`; the rest must carry `value`. `decision` is a
    /// decision its subject (a project, or the owner) made: its value is
    /// `{text, why?, decidedBy?}`, one slot per decision, and a later
    /// decision that replaces it supersedes it. `note` is a remembered quote
    /// and `preference` a taste signal, both `{text}`.
    ClaimPredicate {
        Role => "role",
        Affiliation => "affiliation",
        ContactPreference => "contact_preference",
        ContractTerm => "contract_term",
        WorksAt => "works_at",
        WorksOn => "works_on",
        Knows => "knows",
        IntroducedBy => "introduced_by",
        RelatedTo => "related_to",
        Decision => "decision",
        Note => "note",
        Preference => "preference",
    }
);

impl ClaimPredicate {
    /// Predicates that point at another entity instead of a scalar value.
    pub fn requires_object(self) -> bool {
        matches!(
            self,
            Self::WorksAt | Self::WorksOn | Self::Knows | Self::IntroducedBy | Self::RelatedTo
        )
    }
}

stored_enum!(
    /// Who asserted a fact: the user directly, the AI deriving it from
    /// context, or a confirmed or authority-backed source. `ai`-derived
    /// claims are the ones dossier and chat surfaces badge as unconfirmed.
    Provenance {
        Ai => "ai",
        User => "user",
        Verified => "verified",
    }
);

impl Provenance {
    /// Confirmation strength: verified > user > ai. A confirmation flow
    /// raises an AI-derived claim with
    /// [`supersede_claim`](crate::BrainStore::supersede_claim) carrying the
    /// stronger provenance.
    pub fn rank(self) -> u8 {
        match self {
            Self::Ai => 0,
            Self::User => 1,
            Self::Verified => 2,
        }
    }
}

stored_enum!(
    /// Lifecycle status of a promise, per `promise_history`. `discarded` is
    /// the desktop to-do's retirement: the owner takes an accidentally typed
    /// to-do off the list without a done or broken verdict.
    PromiseStatus {
        Open => "open",
        Done => "done",
        Broken => "broken",
        Snoozed => "snoozed",
        Discarded => "discarded",
    }
);

stored_enum!(
    /// Kinds of relationship signals.
    SignalKind {
        DirectContact => "direct_contact",
        Reply => "reply",
        Give => "give",
        Take => "take",
    }
);

stored_enum!(
    /// Whether an evidence row supports or contradicts its claim.
    EvidencePolarity {
        Supports => "supports",
        Contradicts => "contradicts",
    }
);

/// The command receipt a caller supplies for every mutating call that writes
/// a commit. `(device_id, command_id)` is unique; a replay with the same
/// `request_hash` returns the rows the first execution created, and a replay
/// with a different hash is a conflict. AI-driven writes use the same
/// receipts as user gestures, so retries dedupe identically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub device_id: String,
    pub command_id: String,
    pub request_hash: String,
}

impl Commit {
    pub fn new(
        device_id: impl Into<String>,
        command_id: impl Into<String>,
        request_hash: impl Into<String>,
    ) -> Self {
        Self {
            device_id: device_id.into(),
            command_id: command_id.into(),
            request_hash: request_hash.into(),
        }
    }
}

/// A row a mutation produced, plus whether the store already had it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WriteOutcome<T> {
    pub value: T,
    /// True when an identical earlier command (or identical row) was already
    /// recorded and nothing new was written.
    pub existed: bool,
}

impl<T> WriteOutcome<T> {
    pub(crate) fn fresh(value: T) -> Self {
        Self {
            value,
            existed: false,
        }
    }

    pub(crate) fn existing(value: T) -> Self {
        Self {
            value,
            existed: true,
        }
    }
}

/// A person, org, project, or topic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub id: String,
    pub kind: EntityKind,
    pub display_name: String,
    pub created_seq: i64,
}

/// A name, email, phone, or handle bound to an entity over a validity interval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alias {
    pub id: String,
    pub entity_id: String,
    pub kind: AliasKind,
    pub namespace: String,
    pub lookup_key: String,
    pub verified: bool,
    pub valid_from: i64,
    pub valid_to: Option<i64>,
    pub source_event_id: String,
}

/// Input for [`add_alias`](crate::BrainStore::add_alias). `source_event_id`
/// is passed separately and must reference a recorded event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewAlias {
    pub kind: AliasKind,
    pub namespace: String,
    pub lookup_key: String,
    pub verified: bool,
    pub valid_from: i64,
    pub valid_to: Option<i64>,
}

/// One episodic event row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub channel: EventChannel,
    pub source_account: String,
    pub source_object: String,
    pub source_revision: String,
    pub segment_key: String,
    pub thread_key: Option<String>,
    pub occurred_at: i64,
    pub recorded_seq: i64,
    pub trust: EventTrust,
    pub source_ref: serde_json::Value,
    pub content_hash: String,
}

/// Input for [`record_event`](crate::BrainStore::record_event).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewEvent {
    pub channel: EventChannel,
    pub source_account: String,
    pub source_object: String,
    pub source_revision: String,
    pub segment_key: String,
    pub thread_key: Option<String>,
    pub occurred_at: i64,
    pub trust: EventTrust,
    pub source_ref: serde_json::Value,
    pub content_hash: String,
}

/// Byte, playback, or record position a citation points at, per the memory
/// engine's `SourceSpan` boundary type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceSpan {
    Text { start_byte: i64, end_byte: i64 },
    Audio { start_ms: i64, end_ms: i64 },
    Record,
}

/// An event plus the exact span it supports, per the memory engine's
/// `Citation` boundary type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Citation {
    pub event_id: String,
    pub span: SourceSpan,
}

/// One evidence row behind a claim. Several rows can support one claim, and
/// revoking an evidence event re-evaluates the claim on every read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimEvidence {
    pub claim_id: String,
    pub event_id: String,
    pub span: SourceSpan,
    pub polarity: EvidencePolarity,
    pub recorded_seq: i64,
    pub extractor_version: String,
}

/// Input for new evidence attached through
/// [`add_claim`](crate::BrainStore::add_claim),
/// [`supersede_claim`](crate::BrainStore::supersede_claim), or
/// [`attach_claim_evidence`](crate::BrainStore::attach_claim_evidence).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimEvidenceInput {
    pub event_id: String,
    pub span: SourceSpan,
    pub polarity: EvidencePolarity,
    pub extractor_version: String,
}

/// One bi-temporal claim. `valid_from`/`valid_to` describe real-world
/// validity; `recorded_from`/`recorded_to` describe what the engine knew and
/// when. A superseded claim keeps its row closed at the commit that replaced
/// it. A claim is readable only while at least one supporting evidence row
/// survives revocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    pub id: String,
    pub slot_key: String,
    pub subject_id: String,
    pub predicate: ClaimPredicate,
    pub object_entity_id: Option<String>,
    pub value: Option<serde_json::Value>,
    pub valid_from: i64,
    pub valid_to: Option<i64>,
    pub recorded_from: i64,
    pub recorded_to: Option<i64>,
    pub superseded_by: Option<String>,
    pub confidence: f64,
    pub provenance: Provenance,
    pub source_event_id: String,
}

impl Claim {
    pub(crate) fn value_text(&self) -> Option<String> {
        self.value
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .ok()
            .flatten()
    }
}

/// Input for [`add_claim`](crate::BrainStore::add_claim). `valid_from`
/// defaults to the recording time of the carrying commit. At least one
/// supporting evidence row is required, mirroring the extract path that
/// commits a claim together with its citations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewClaim {
    pub slot_key: String,
    pub predicate: ClaimPredicate,
    pub object_entity_id: Option<String>,
    pub value: Option<serde_json::Value>,
    pub valid_from: Option<i64>,
    pub confidence: f64,
    pub provenance: Provenance,
    pub source_event_id: String,
    pub evidence: Vec<ClaimEvidenceInput>,
}

/// Input for [`supersede_claim`](crate::BrainStore::supersede_claim). The
/// corrected claim keeps its subject, slot key, and predicate; the value,
/// object, confidence, provenance, evidence, and new validity start come
/// from here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimCorrection {
    pub object_entity_id: Option<String>,
    pub value: Option<serde_json::Value>,
    pub valid_from: Option<i64>,
    pub confidence: f64,
    pub provenance: Provenance,
    pub source_event_id: String,
    pub evidence: Vec<ClaimEvidenceInput>,
}

/// A promise on the ledger with its current state, as projected by the
/// `current_promises` view. The promisor owes the action; the beneficiary is
/// owed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Promise {
    pub id: String,
    pub commitment_key: String,
    pub promisor_id: String,
    pub beneficiary_id: String,
    pub action: String,
    pub source_event_id: String,
    pub source_span: SourceSpan,
    pub seq: i64,
    pub status: PromiseStatus,
    pub due_at: Option<i64>,
    pub due_local_date: Option<String>,
    pub due_timezone: Option<String>,
    pub snooze_until: Option<i64>,
    pub evidence_event_id: Option<String>,
}

/// A recorded state transition of one promise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromiseHistoryRow {
    pub promise_id: String,
    pub seq: i64,
    pub status: PromiseStatus,
    pub due_at: Option<i64>,
    pub due_local_date: Option<String>,
    pub due_timezone: Option<String>,
    pub snooze_until: Option<i64>,
    pub evidence_event_id: Option<String>,
}

/// The next state of a promise, per the memory engine's `PromiseState`
/// boundary type. `done` and `broken` carry the evidence that justifies the
/// verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PromiseState {
    Open,
    Snoozed { until: i64 },
    Done { evidence: Citation },
    Broken { evidence: Citation },
}

/// A due date as a UTC instant or as a local calendar date with an IANA time
/// zone, per the ledger's two due representations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DueSpec {
    At(i64),
    LocalDate { date: String, timezone: String },
}

/// Input for [`add_promise`](crate::BrainStore::add_promise).
/// `commitment_key` is the caller's dedup key for the same promise
/// re-extracted from the same source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewPromise {
    pub commitment_key: String,
    pub promisor_id: String,
    pub beneficiary_id: String,
    pub action: String,
    pub source_event_id: String,
    pub source_span: SourceSpan,
    pub due: Option<DueSpec>,
}

/// One relationship signal row. Weight applies only to give/take; reply
/// rows carry the replied-to event and the observed latency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    pub viewer_id: String,
    pub person_id: String,
    pub kind: SignalKind,
    pub event_id: String,
    pub occurred_at: i64,
    pub reply_to_event_id: Option<String>,
    pub reply_ms: Option<i64>,
    pub weight: Option<i64>,
}

/// Input for [`add_signal`](crate::BrainStore::add_signal). The
/// `(viewer, person, kind, event)` tuple is the identity, so the same help
/// observed in one event deduplicates onto one row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalInput {
    pub viewer_id: String,
    pub person_id: String,
    pub kind: SignalKind,
    pub event_id: String,
    pub occurred_at: i64,
    pub reply_to_event_id: Option<String>,
    pub reply_ms: Option<i64>,
    pub weight: Option<i64>,
}

/// The 90-day give/take aggregate of one person. `balance` is
/// `(give - take) / (give + take)` while the observation is sufficient, and
/// `None` marks the Relationship OS "insufficient observation" state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelationshipTemperature {
    pub viewer_id: String,
    pub person_id: String,
    pub give: f64,
    pub take: f64,
    pub balance: Option<f64>,
    pub samples: i64,
    pub window_days: i64,
}

/// The decayed direct-contact heat over the recent window, plus the number
/// of distinct contact days it was summed over. Same-day contact counts
/// once however many channels carried it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactHeat {
    pub viewer_id: String,
    pub person_id: String,
    pub heat: f64,
    pub contact_days: i64,
    pub window_days: i64,
}

/// One highlight or emoji receipt, keyed by `(user_id, origin, command_id)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GestureReceipt {
    pub gesture_id: String,
    pub user_id: String,
    pub collection_id: String,
    pub origin: String,
    pub command_id: String,
    pub request_hash: String,
    pub target_ref: String,
    pub action: String,
    pub mapping_version: i64,
    pub state: String,
    pub memory_ref: Option<String>,
    pub run_id: Option<String>,
}

/// Input for [`add_gesture_receipt`](crate::BrainStore::add_gesture_receipt).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GestureInput {
    pub user_id: String,
    pub collection_id: String,
    pub origin: String,
    pub command_id: String,
    pub request_hash: String,
    pub target_ref: String,
    pub action: String,
    pub mapping_version: i64,
    pub state: String,
    pub memory_ref: Option<String>,
    pub run_id: Option<String>,
}

/// The Brain-side projection of one gesture: the marker that ties a
/// highlight or reaction to the Brain event it produced, deduplicated by
/// `(user_id, collection_id, canonical_target, action_family)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GestureMark {
    pub id: String,
    pub gesture_id: String,
    pub user_id: String,
    pub collection_id: String,
    pub action_family: String,
    pub canonical_target: String,
    pub event_id: String,
    pub created_seq: i64,
}

/// Input for [`record_gesture_mark`](crate::BrainStore::record_gesture_mark).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GestureMarkInput {
    pub gesture_id: String,
    pub user_id: String,
    pub collection_id: String,
    pub action_family: String,
    pub canonical_target: String,
    pub event_id: String,
}

/// One indexed search document: a normalized text span of one event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchDoc {
    pub id: i64,
    pub event_id: String,
    pub span_key: String,
    pub normalized_text: String,
}

/// Input for [`add_search_doc`](crate::BrainStore::add_search_doc).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewSearchDoc {
    pub event_id: String,
    pub span_key: String,
    pub normalized_text: String,
}

/// A full-text hit over indexed event spans.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchDocHit {
    pub id: i64,
    pub event_id: String,
    pub span_key: String,
    pub normalized_text: String,
}

/// A nearest-neighbor hit over the vector index, when sqlite-vec is loaded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimilarDocHit {
    pub doc_id: i64,
    pub event_id: String,
    pub span_key: String,
    pub distance: f64,
}

/// An event linked to an entity, with the roles the entity played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityEvent {
    pub event: Event,
    pub roles: Vec<EventRole>,
}

/// The living dossier of one entity, one section per block of the person
/// page: current facts, promises owed to and by the entity, recent signals,
/// and recent interactions. Facts carry their provenance so the surface can
/// badge AI-derived rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dossier {
    pub entity: Entity,
    pub facts: Vec<Claim>,
    pub open_promises_as_beneficiary: Vec<Promise>,
    pub open_promises_as_promisor: Vec<Promise>,
    pub recent_signals: Vec<Signal>,
    pub recent_events: Vec<EntityEvent>,
}

/// Full-text matches over entity names and current claim values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    pub entities: Vec<Entity>,
    pub claims: Vec<Claim>,
}

/// One store change, published to subscribers after the write transaction
/// commits. `seq`, `device_id`, and `command_id` identify the carrying
/// commit when the write has one; writes without a commit receipt (signal
/// rows, promise status flips do carry commits; embeddings do not) publish
/// with those fields unset. Replayed commands publish nothing because they
/// change nothing. The feed is in-process: subscribers must drain their
/// receiver; a dropped receiver is pruned on the next publish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeEvent {
    pub seq: Option<i64>,
    pub device_id: Option<String>,
    pub command_id: Option<String>,
    pub entity_ids: Vec<String>,
}

/// Fuse ranked document-id lists with Reciprocal Rank Fusion:
/// `score(d) = sum over rankings of 1 / (RRF_K + first_rank_of_d)`. A
/// document repeated inside one ranking counts once, at its best rank. The
/// result is sorted by descending score, ties broken by ascending id.
pub fn rrf_fuse(rankings: &[Vec<i64>]) -> Vec<(i64, f64)> {
    let mut scores: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
    for ranking in rankings {
        let mut seen = std::collections::HashSet::new();
        for (index, doc_id) in ranking.iter().enumerate() {
            if seen.insert(*doc_id) {
                *scores.entry(*doc_id).or_insert(0.0) += 1.0 / (RRF_K + index as f64 + 1.0);
            }
        }
    }
    let mut fused: Vec<(i64, f64)> = scores.into_iter().collect();
    fused.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    fused
}
