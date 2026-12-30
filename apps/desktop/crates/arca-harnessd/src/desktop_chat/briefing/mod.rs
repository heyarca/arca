//! What Arca needs to speak first: the saved settings, the clock and quiet hours, the durable event
//! queue, and the local and public evidence a message may use. The loop that turns events into
//! messages is `agent_loop`.
//!
//! - `store` — settings with their revision and audit, the ledger of what was already told, and
//!   the read-only history of the old Briefings chat.
//! - `events` — the queue and the messages Arca started.
//! - `schedule` — the injected clock, IANA zones via jiff, quiet hours that may cross midnight.
//! - `records` — deadlines, the diary and interests from the local Brain.
//! - `evidence` — approved public sources and weather.
//! - `routes` — the `/v3/briefings*` wire API.

pub(super) mod events;
pub mod evidence;
pub(super) mod records;
pub(super) use records::due_instant;
pub(super) mod routes;
pub(super) mod schedule;
pub(super) mod store;
#[cfg(test)]
pub(super) mod tests_support;

// Re-exported so the child modules reach the desktop-chat Brain through
// `super::brain`.
use super::brain;

use super::{Failure, Service};
use evidence::WeatherLocation;
use schedule::{Clock, Language, ScheduleError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

/// The old read-only Briefings conversation. It is deliberately not a valid T3
/// thread id; every chat route keys on this exact value before engine checks.
/// Arca now speaks in the main chat, so this chat only keeps its history.
pub(super) const RESERVED_THREAD: &str = "arca-briefings";
const RECENT_EVENTS: i64 = 20;

pub(super) fn is_reserved(id: &str) -> bool {
    id == RESERVED_THREAD
}

/// Persisted product settings, never environment flags. Speaking first is on until the person
/// turns it off; there is no location and no public source until they add one.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(in crate::desktop_chat) struct BriefingSettings {
    /// Arca starts conversations itself. Results of work the person asked for arrive either way.
    pub(super) enabled: bool,
    /// None follows the language of the conversation.
    pub(super) language: Option<Language>,
    /// Empty follows this Mac.
    pub(super) timezone: String,
    pub(super) morning_time: String,
    pub(super) quiet_start: String,
    pub(super) quiet_end: String,
    pub(super) deadline_nudges: bool,
    pub(super) notifications: bool,
    pub(super) interests: String,
    pub(super) display_name: String,
    pub(super) weather: Option<WeatherLocation>,
    pub(super) sources: Vec<evidence::ApprovedSource>,
}

impl Default for BriefingSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            language: None,
            timezone: String::new(),
            morning_time: "08:00".into(),
            quiet_start: "22:00".into(),
            quiet_end: "07:00".into(),
            deadline_nudges: true,
            notifications: true,
            interests: String::new(),
            display_name: String::new(),
            weather: None,
            sources: Vec::new(),
        }
    }
}

impl BriefingSettings {
    /// The zone's name: the chosen one, else this Mac's.
    pub(super) fn zone_name(&self) -> String {
        match self.timezone.trim() {
            "" => brain::local_timezone(),
            name => name.to_owned(),
        }
    }
    pub(super) fn zone(&self) -> Result<jiff::tz::TimeZone, ScheduleError> {
        schedule::zone(&self.zone_name())
    }
}

/// The approved public-source boundary: weather, feed and page collection and the location lookup,
/// injected so tests never touch the network.
#[async_trait::async_trait]
pub(crate) trait SourceFetch: Send + Sync {
    async fn collect(
        &self,
        sources: &[evidence::ApprovedSource],
        weather: Option<&WeatherLocation>,
        now_ms: i64,
    ) -> evidence::ExternalEvidence;
    async fn geocode(&self, query: &str) -> Result<Vec<WeatherLocation>, String>;
}

struct PublicSources;

#[async_trait::async_trait]
impl SourceFetch for PublicSources {
    async fn collect(
        &self,
        sources: &[evidence::ApprovedSource],
        weather: Option<&WeatherLocation>,
        now_ms: i64,
    ) -> evidence::ExternalEvidence {
        evidence::collect_external(sources, weather, now_ms).await
    }
    async fn geocode(&self, query: &str) -> Result<Vec<WeatherLocation>, String> {
        evidence::geocode(query).await
    }
}

/// The id-only events the Electron parent turns into a view refresh and, when `alert` is set, a
/// notification with generic text. Message text never crosses this pipe.
pub(crate) trait Notifier: Send + Sync {
    fn arca_spoke(&self, thread: &str, message_id: &str, alert: bool);
    fn history_cleared(&self, event_id: &str);
}

struct StdoutNotifier;

impl Notifier for StdoutNotifier {
    fn arca_spoke(&self, thread: &str, message_id: &str, alert: bool) {
        println!(
            "chat-event {}",
            json!({"kind":"arca","thread":thread,"id":message_id,"notify":alert})
        );
    }
    fn history_cleared(&self, event_id: &str) {
        println!(
            "chat-event {}",
            json!({"kind":"briefing","thread":RESERVED_THREAD,"id":event_id,"notify":false})
        );
    }
}

/// One runtime per daemon process. The desktop-chat service is attached right after construction,
/// because the service struct owns the runtime in turn.
pub(super) struct Briefing {
    app: RwLock<Option<App>>,
    pub(super) memory: Arc<super::brain::Memory>,
    pub(super) store: Mutex<store::Store>,
    /// Whether the person is talking in the main chat right now.
    pub(super) conversation: super::agent_loop::Conversation,
    sources: RwLock<Arc<dyn SourceFetch>>,
    notifier: RwLock<Arc<dyn Notifier>>,
    clock: RwLock<Arc<dyn Clock>>,
    /// Wakes the loop without waiting for the minute tick.
    pub(super) notify: tokio::sync::Notify,
    pub(super) cloud_changed: tokio::sync::Notify,
}

pub(super) type BriefingApp = Arc<Briefing>;
type App = Arc<Service>;

impl Briefing {
    fn build(store: store::Store, memory: Arc<super::brain::Memory>) -> BriefingApp {
        Arc::new(Self {
            app: RwLock::new(None),
            memory,
            store: Mutex::new(store),
            conversation: Default::default(),
            sources: RwLock::new(Arc::new(PublicSources)),
            notifier: RwLock::new(Arc::new(StdoutNotifier)),
            clock: RwLock::new(Arc::new(schedule::SystemClock)),
            notify: tokio::sync::Notify::new(),
            cloud_changed: tokio::sync::Notify::new(),
        })
    }

    /// Open the store in the private profile. The service arrives with [`attach`](Self::attach).
    pub(super) fn open(
        state: &Path,
        memory: Arc<super::brain::Memory>,
    ) -> Result<BriefingApp, crate::Error> {
        let store = store::Store::open(&state.join("briefings.sqlite3")).map_err(|e| {
            crate::Error::Config(format!("cannot open the briefing store: {}", e.0))
        })?;
        Ok(Self::build(store, memory))
    }

    pub(super) fn attach(&self, app: App) {
        *self.app.write().expect("briefing service") = Some(app);
    }

    pub(super) fn display_name(&self) -> Option<String> {
        self.settings().map(|(_, settings)| settings.display_name)
    }

    /// The saved settings with their revision, or None while the store cannot be read.
    pub(super) fn settings(&self) -> Option<(i64, BriefingSettings)> {
        self.store
            .lock()
            .ok()?
            .read_settings(self.clock().now_ms())
            .map_err(|e| eprintln!("Arca briefings: {}", e.0))
            .ok()
    }

    pub(super) fn app(&self) -> Option<App> {
        self.app.read().expect("briefing service").clone()
    }
    pub(super) fn clock(&self) -> Arc<dyn Clock> {
        self.clock.read().expect("briefing clock").clone()
    }
    pub(super) fn sources(&self) -> Arc<dyn SourceFetch> {
        self.sources.read().expect("briefing sources").clone()
    }
    pub(super) fn notifier(&self) -> Arc<dyn Notifier> {
        self.notifier.read().expect("briefing notifier").clone()
    }

    #[cfg(test)]
    pub(super) fn for_tests(
        state: &Path,
        memory: Arc<super::brain::Memory>,
        _owner: &str,
    ) -> BriefingApp {
        let store = store::Store::open(&state.join("briefings.sqlite3")).expect("briefing store");
        let b = Self::build(store, memory);
        b.set_sources(tests_support::FakeSources::new(Default::default()));
        b
    }
    /// Lets go of the service, which owns this in turn, so a test's engine ends with the test.
    #[cfg(test)]
    pub(super) fn detach(&self) {
        *self.app.write().expect("briefing service") = None;
    }
    #[cfg(test)]
    pub(super) fn set_sources(&self, sources: Arc<dyn SourceFetch>) {
        *self.sources.write().expect("briefing sources") = sources;
    }
    #[cfg(test)]
    pub(super) fn set_notifier(&self, notifier: Arc<dyn Notifier>) {
        *self.notifier.write().expect("briefing notifier") = notifier;
    }
    #[cfg(test)]
    pub(super) fn set_clock(&self, clock: Arc<dyn Clock>) {
        *self.clock.write().expect("briefing clock") = clock;
    }
}

const STORE_FAILED: Failure = Failure("the briefing store is unavailable");

/// The full state document: settings with their revision, the zone they resolve to, the next
/// morning message, what keeps Arca from speaking first, the newest events with how each ended,
/// and the settings audit trail.
pub(super) fn state_json(b: &BriefingApp) -> Result<Value, Failure> {
    let now = b.clock().now_ms();
    let (revision, settings) = b.settings().ok_or(STORE_FAILED)?;
    let next = super::agent_loop::next_morning(&settings, now).map(schedule::iso);
    let silent = b.app().and_then(|s| super::agent_loop::silent(&s));
    let store = b.store.lock().map_err(|_| STORE_FAILED)?;
    let events = store
        .recent_events(RECENT_EVENTS)
        .map_err(|_| STORE_FAILED)?;
    let audit = store.audit_rows().map_err(|_| STORE_FAILED)?;
    let history = store.visible_messages().map_err(|_| STORE_FAILED)?.len();
    Ok(json!({
        "revision": revision,
        "settings": settings,
        "zone": settings.zone_name(),
        "nextScheduledAt": next,
        // Why the main chat's model cannot write first, or null.
        "silent": silent,
        "recent": events.iter().map(event_json).collect::<Vec<_>>(),
        "settingsAudit": audit.iter().map(audit_json).collect::<Vec<_>>(),
        "oldMessages": history,
    }))
}

pub(super) fn event_json(event: &events::Event) -> Value {
    json!({
        "id": event.id,
        "kind": event.kind.as_str(),
        "status": event.status,
        "reason": event.reason,
        "createdAt": schedule::iso(event.created_at),
        "settledAt": event.settled_at.map(schedule::iso),
        "messageId": event.message_id,
    })
}

fn audit_json(row: &store::AuditRow) -> Value {
    json!({"at": schedule::iso(row.at), "revision": row.revision, "fields": row.fields})
}

fn message_json(message: &store::MessageRow) -> Value {
    let meta: Value = serde_json::from_str(&message.meta_json)
        .unwrap_or_else(|_| json!({"id": message.id, "kind": message.kind, "sources": []}));
    json!({
        "id": message.id,
        "role": "assistant",
        "markdown": message.markdown,
        "createdAt": schedule::iso(message.created_at),
        "revision": message.created_at,
        "runId": Value::Null,
        "briefing": meta,
    })
}

/// The old conversation in the existing chat shapes.
fn history(b: &BriefingApp) -> Result<Value, Failure> {
    let (_, settings) = b.settings().ok_or(STORE_FAILED)?;
    let messages = b
        .store
        .lock()
        .map_err(|_| STORE_FAILED)?
        .visible_messages()
        .map_err(|_| STORE_FAILED)?;
    let now = b.clock().now_ms();
    let at = |row: Option<&store::MessageRow>| schedule::iso(row.map_or(now, |m| m.created_at));
    let (first, last) = (at(messages.first()), at(messages.last()));
    Ok(json!({
        "activeRunId": Value::Null,
        "activity": [],
        "changes": [],
        "missingChanges": false,
        "worktreePath": Value::Null,
        "id": RESERVED_THREAD,
        "briefing": true,
        "title": if settings.language == Some(Language::Ko) { "브리핑" } else { "Briefings" },
        "createdAt": first,
        "updatedAt": last,
        "lastActivity": last,
        "projectId": Value::Null,
        "provider": Value::Null,
        "model": Value::Null,
        "options": [],
        "accessMode": Value::Null,
        "interactionMode": Value::Null,
        "pinned": false,
        "archived": false,
        "status": "idle",
        "messages": messages.iter().map(message_json).collect::<Vec<_>>(),
    }))
}

/// The sidebar row, or None while the chat is empty: a profile that never had briefings has none.
/// Bodies live in the detail view, as for engine threads.
pub(super) fn list_row(b: &BriefingApp) -> Result<Option<Value>, Failure> {
    let mut row = history(b)?;
    if row["messages"].as_array().is_none_or(Vec::is_empty) {
        return Ok(None);
    }
    row["messages"] = json!([]);
    Ok(Some(row))
}

/// The read-only conversation. It reads only the local store, so it works without the engine.
pub(super) fn detail_view(b: &BriefingApp) -> Result<Value, Failure> {
    let mut view = history(b)?;
    view["pendingQuestions"] = json!([]);
    view["reactions"] = json!({});
    view["plan"] = Value::Null;
    view["runInProgress"] = json!(false);
    Ok(view)
}
