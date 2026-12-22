//! What the briefing and agent loop tests share: public sources without a network, a notifier that
//! remembers, and commitments in a temporary Brain.
use super::evidence::{ApprovedSource, ExternalEvidence, WeatherLocation};
use super::{Notifier, SourceFetch};
use crate::desktop_chat::brain::{Memory, commit, hash};
use arca_brain::{
    BrainStore, DueSpec, EntityKind, EventChannel, EventTrust, NewEvent, NewPromise, Promise,
    SourceSpan,
};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub(in crate::desktop_chat) struct FakeSources {
    pub evidence: Mutex<ExternalEvidence>,
    pub places: Mutex<Vec<WeatherLocation>>,
}

impl FakeSources {
    pub fn new(evidence: ExternalEvidence) -> Arc<Self> {
        Arc::new(Self {
            evidence: Mutex::new(evidence),
            places: Mutex::default(),
        })
    }
}

#[async_trait::async_trait]
impl SourceFetch for FakeSources {
    async fn collect(
        &self,
        _sources: &[ApprovedSource],
        _weather: Option<&WeatherLocation>,
        _now_ms: i64,
    ) -> ExternalEvidence {
        self.evidence.lock().unwrap().clone()
    }
    async fn geocode(&self, _query: &str) -> Result<Vec<WeatherLocation>, String> {
        Ok(self.places.lock().unwrap().clone())
    }
}

/// Every message Arca started, as `(thread, message, alert)`.
#[derive(Default)]
pub(in crate::desktop_chat) struct Told(pub Mutex<Vec<(String, String, bool)>>);

impl Notifier for Told {
    fn arca_spoke(&self, thread: &str, message_id: &str, alert: bool) {
        let row = (thread.to_owned(), message_id.to_owned(), alert);
        self.0.lock().unwrap().push(row);
    }
    fn history_cleared(&self, event_id: &str) {
        let row = (
            super::RESERVED_THREAD.to_owned(),
            event_id.to_owned(),
            false,
        );
        self.0.lock().unwrap().push(row);
    }
}

pub(in crate::desktop_chat) fn memory_in(dir: &Path) -> Arc<Memory> {
    let store = BrainStore::open(&dir.join("brain.sqlite3")).expect("brain store");
    Arc::new(Memory::with_store(store, dir.join("memory-thread")).expect("memory"))
}

/// An open commitment of the owner (`who` is None) or of someone else, from a source whose
/// reference is `source` (`{"title":…}` for a chat, `{"meetingId":…}` for a recording).
pub(in crate::desktop_chat) fn promise(
    memory: &Memory,
    who: Option<&str>,
    action: &str,
    due: Option<DueSpec>,
    source: Value,
) -> Promise {
    let key = format!("test {action}");
    let person = |name: &str| {
        let made = memory
            .store
            .create_entity(&commit("entity", name), EntityKind::Person, name);
        made.expect("person").value.id
    };
    let event = memory
        .store
        .record_event(
            &commit("event", &key),
            NewEvent {
                channel: EventChannel::T3,
                source_account: "local".into(),
                source_object: key.clone(),
                source_revision: "1".into(),
                segment_key: "body".into(),
                thread_key: None,
                occurred_at: 0,
                trust: EventTrust::Direct,
                source_ref: source,
                content_hash: hash(&key),
            },
        )
        .expect("event");
    let input = NewPromise {
        commitment_key: hash(&key),
        promisor_id: who.map_or_else(|| memory.owner.clone(), person),
        beneficiary_id: person("Somebody else"),
        action: action.into(),
        source_event_id: event.value.id,
        source_span: SourceSpan::Record,
        due,
    };
    let made = memory
        .store
        .add_promise(&commit("promise", &key), input, None);
    made.expect("promise").value
}

pub(in crate::desktop_chat) fn chat(title: &str) -> Value {
    json!({ "title": title })
}
