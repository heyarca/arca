use crate::ids::EventId;
use crate::ids::ThreadId;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// The domain event header fields every `OrchestrationV2DomainEvent` member
/// carries (`packages/contracts/src/orchestrationV2.ts:2182-2191`). The payload
/// stays an opaque JSON value so unknown payload shapes still advance the
/// cursor; Arca's adapter owns typed decoding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainEvent {
    pub id: EventId,
    pub thread_id: ThreadId,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub driver: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provider_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub raw_event_id: Option<String>,
    pub occurred_at: String,
    #[serde(rename = "type")]
    pub event_type: String,
    pub payload: Value,
}

/// One item of an `orchestration.subscribeThread` stream
/// (`OrchestrationV2ThreadStreamItem`, lines 4453-4477). The server inserts
/// `synchronized` only after the initial snapshot or replay and only when the
/// subscription requested a completion marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ThreadItem {
    Snapshot {
        snapshot_sequence: u64,
        projection: Value,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        history_cursor: Option<Option<String>>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        has_more_history: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        latest_local_turn_ordinal: Option<Option<u64>>,
    },
    Event {
        sequence: u64,
        event: DomainEvent,
    },
    Synchronized,
}

impl ThreadItem {
    /// The subscription cursor this item advances to, if any. A snapshot
    /// replaces the whole view, so its sequence is the resume cursor
    /// (docs/rust-rewrite/t3.md, snapshot and cursor rules).
    pub fn cursor(&self) -> Option<u64> {
        match self {
            Self::Snapshot {
                snapshot_sequence, ..
            } => Some(*snapshot_sequence),
            Self::Event { sequence, .. } => Some(*sequence),
            Self::Synchronized => None,
        }
    }
}
