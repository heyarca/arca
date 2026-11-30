//! Public record and input types for the Brain store.
//!
//! Times are UTC epoch milliseconds. Validity and recording intervals are
//! start-inclusive and end-exclusive, matching `docs/architecture/v3/MEMORY-ENGINE.md`.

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
/// Observation window for relationship temperature, per the Relationship OS give/take ledger.
pub const TEMPERATURE_WINDOW_DAYS: i64 = 90;
/// Half-life of the give/take decay, per `Give = sum(weight * 0.5 ** (ageDays / 45))`.
pub const TEMPERATURE_HALF_LIFE_DAYS: f64 = 45.0;
/// Below this many observed helps in the window the temperature is "insufficient observation".
pub const TEMPERATURE_MIN_SAMPLES: i64 = 3;
/// Recent-event section size of a dossier.
pub const DOSSIER_RECENT_EVENT_LIMIT: i64 = 10;
/// Signal window of a dossier, in days.
pub const DOSSIER_SIGNAL_WINDOW_DAYS: i64 = 90;
/// Maximum rows returned per section of [`search`](crate::BrainStore::search).
pub const SEARCH_LIMIT: usize = 20;
/// FTS5 trigram tokens need at least three characters; shorter queries fall
/// back to prefix matching over display names and aliases.
pub const FTS_MIN_QUERY_CHARS: usize = 3;
/// Depth cap when following an open redirect chain during a merge.
pub const MERGE_MAX_REDIRECT_DEPTH: usize = 8;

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
    /// `object_entity_id`; the rest must carry `value`.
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
    /// Lifecycle status of a promise in the bidirectional ledger.
    PromiseStatus {
        Pending => "pending",
        Done => "done",
        Canceled => "canceled",
        Expired => "expired",
    }
);

stored_enum!(
    /// Direction of a relationship signal from the viewer's perspective.
    SignalDirection {
        Give => "give",
        Take => "take",
    }
);

/// The command receipt a caller supplies for every mutating call that writes a
/// commit. `(device_id, command_id)` is unique; a replay with the same
/// `request_hash` returns the rows the first execution created, and a replay
/// with a different hash is a conflict.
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

/// Input for [`add_alias`](crate::BrainStore::add_alias). `source_event_id` is
/// passed separately and must reference a recorded event.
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

/// One bi-temporal claim. `valid_from`/`valid_to` describe real-world
/// validity; `recorded_from`/`recorded_to` describe what the engine knew and
/// when. A superseded claim keeps its row closed at the commit that replaced it.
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
/// defaults to the recording time of the carrying commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewClaim {
    pub slot_key: String,
    pub predicate: ClaimPredicate,
    pub object_entity_id: Option<String>,
    pub value: Option<serde_json::Value>,
    pub valid_from: Option<i64>,
    pub confidence: f64,
    pub source_event_id: String,
}

/// Input for [`supersede_claim`](crate::BrainStore::supersede_claim). The
/// corrected claim keeps its subject, slot key, and predicate; the value,
/// object, confidence, evidence, and new validity start come from here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimCorrection {
    pub object_entity_id: Option<String>,
    pub value: Option<serde_json::Value>,
    pub valid_from: Option<i64>,
    pub confidence: f64,
    pub source_event_id: String,
}

/// One row of the bidirectional promise ledger. The creditor is owed the
/// promise; the debtor owes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Promise {
    pub id: String,
    pub creditor_id: String,
    pub debtor_id: String,
    pub description: String,
    pub due_date: Option<i64>,
    pub status: PromiseStatus,
    pub evidence_event_id: Option<String>,
    pub created_seq: i64,
}

/// Input for [`add_promise`](crate::BrainStore::add_promise).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewPromise {
    pub creditor_id: String,
    pub debtor_id: String,
    pub description: String,
    pub due_date: Option<i64>,
    pub evidence_event_id: Option<String>,
}

/// One give/take relationship signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    pub id: String,
    pub viewer_id: String,
    pub person_id: String,
    pub direction: SignalDirection,
    pub weight: i64,
    pub occurred_at: i64,
    pub source_ref: serde_json::Value,
}

/// Input for [`add_signal`](crate::BrainStore::add_signal).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalInput {
    pub viewer_id: String,
    pub person_id: String,
    pub direction: SignalDirection,
    pub weight: i64,
    pub occurred_at: i64,
    pub source_ref: serde_json::Value,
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

/// An event linked to an entity, with the roles the entity played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityEvent {
    pub event: Event,
    pub roles: Vec<EventRole>,
}

/// The living dossier of one entity: current facts, open promises in both
/// directions, recent signals, and recent interactions, one section each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dossier {
    pub entity: Entity,
    pub facts: Vec<Claim>,
    pub open_promises_as_creditor: Vec<Promise>,
    pub open_promises_as_debtor: Vec<Promise>,
    pub recent_signals: Vec<Signal>,
    pub recent_events: Vec<EntityEvent>,
}

/// Full-text matches over entity names and current claim values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    pub entities: Vec<Entity>,
    pub claims: Vec<Claim>,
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
