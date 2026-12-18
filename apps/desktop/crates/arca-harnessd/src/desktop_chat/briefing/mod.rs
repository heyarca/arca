//! Proactive briefings: a daemon-owned scheduler that composes one grounded
//! morning brief and at most one deadline nudge per local day from the local
//! Brain and explicitly approved public sources, and publishes each validated
//! brief as an assistant message in the read-only `arca-briefings` conversation.
//!
//! Layout and ownership:
//! - `store` — the canonical owner-bound `briefings.sqlite3` (settings, revision
//!   and audit, job reservations with durable attempt counters, committed
//!   messages, the promise+due dedup ledger) and the single publication
//!   transaction.
//! - `schedule` — the injected clock, IANA zones via jiff, quiet hours that may
//!   cross midnight, and the four-hour catch-up window.
//! - `records` — local Brain evidence and the publish-time fingerprint.
//! - `runner` — one background loop with injected model/sources/notification
//!   boundaries, durable model-call budgets, and deferral rules.
//! - `routes` — the `/v3/briefings*` wire API.
//! - `evidence` — owned by the source/evidence worker: the approved-source
//!   collection, prompt composition and validated rendering.

pub mod evidence;

mod records;
pub(super) use records::due_instant;
pub(super) mod routes;
mod runner;
mod schedule;
pub(super) mod store;

// Re-exported so the child modules reach the desktop-chat Brain through
// `super::brain`.
use super::brain;

use super::{Failure, Service};
use schedule::{Clock, Language};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

/// The reserved read-only conversation id. It is deliberately not a valid T3
/// thread id; every chat route keys on this exact value before engine checks.
pub(super) const RESERVED_THREAD: &str = "arca-briefings";

pub(super) fn is_reserved(id: &str) -> bool {
    id == RESERVED_THREAD
}

/// Product defaults: paused, unconsented, English, UTC, morning at 08:00,
/// quiet 22:00-07:00, nudges and notifications on, no location, no sources.
/// These are persisted product settings, never environment flags.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct BriefingSettings {
    pub(super) enabled: bool,
    pub(super) consent_to_model_processing: bool,
    pub(super) language: schedule::Language,
    pub(super) timezone: String,
    pub(super) morning_time: String,
    pub(super) quiet_start: String,
    pub(super) quiet_end: String,
    pub(super) deadline_nudges: bool,
    pub(super) notifications: bool,
    pub(super) interests: String,
    pub(super) display_name: String,
    pub(super) weather: Option<evidence::WeatherLocation>,
    pub(super) sources: Vec<evidence::ApprovedSource>,
}

impl Default for BriefingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            consent_to_model_processing: false,
            language: Language::En,
            timezone: "UTC".into(),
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

/// One briefing runtime per daemon process: the canonical store, the local
/// Brain reader, and the injected boundaries (clock, model, sources, notifier).
/// The desktop-chat service is attached right after construction, because the
/// service struct owns the runtime in turn.
pub(super) struct Briefing {
    app: RwLock<Option<App>>,
    pub(super) memory: Arc<super::brain::Memory>,
    pub(super) owner: String,
    pub(super) store: Mutex<store::Store>,
    model: RwLock<Arc<dyn runner::Model>>,
    sources: RwLock<Arc<dyn runner::SourceFetch>>,
    notifier: RwLock<Arc<dyn runner::Notifier>>,
    clock: RwLock<Arc<dyn Clock>>,
    /// Wakes the loop for a manual run without waiting for the minute tick.
    pub(super) notify: tokio::sync::Notify,
}

pub(super) type BriefingApp = Arc<Briefing>;
type App = Arc<Service>;

impl Briefing {
    /// Open the canonical store in the private profile and wire the production
    /// boundaries except the engine-backed model, which needs the service and
    /// arrives with [`attach`](Self::attach).
    pub(super) fn open(
        state: &Path,
        memory: Arc<super::brain::Memory>,
        owner: &str,
    ) -> Result<BriefingApp, crate::Error> {
        let store = store::Store::open(&state.join("briefings.sqlite3")).map_err(|e| {
            crate::Error::Config(format!("cannot open the briefing store: {}", e.0))
        })?;
        Ok(Arc::new(Self {
            app: RwLock::new(None),
            memory,
            owner: owner.into(),
            store: Mutex::new(store),
            model: RwLock::new(Arc::new(runner::EngineModel::detached())),
            sources: RwLock::new(Arc::new(runner::EngineSources)),
            notifier: RwLock::new(Arc::new(runner::StdoutNotifier)),
            clock: RwLock::new(Arc::new(schedule::SystemClock)),
            notify: tokio::sync::Notify::new(),
        }))
    }

    /// Attach the desktop-chat service: the toolless model and the update
    /// admission boundary both read from it. Production wiring calls this once.
    pub(super) fn attach(&self, app: App) {
        *self.model.write().expect("briefing model") =
            Arc::new(runner::EngineModel::new(app.clone()));
        *self.app.write().expect("briefing service") = Some(app);
    }

    pub(super) fn display_name(&self) -> Option<String> {
        let (_, settings) = self
            .store
            .lock()
            .ok()?
            .read_settings(self.clock().now_ms())
            .ok()?;
        Some(settings.display_name)
    }

    pub(super) fn app(&self) -> Option<App> {
        self.app.read().expect("briefing service").clone()
    }

    pub(super) fn clock(&self) -> Arc<dyn Clock> {
        self.clock.read().expect("briefing clock").clone()
    }
    pub(super) fn model(&self) -> Arc<dyn runner::Model> {
        self.model.read().expect("briefing model").clone()
    }
    pub(super) fn sources(&self) -> Arc<dyn runner::SourceFetch> {
        self.sources.read().expect("briefing sources").clone()
    }
    pub(super) fn notifier(&self) -> Arc<dyn runner::Notifier> {
        self.notifier.read().expect("briefing notifier").clone()
    }

    /// Test-only constructor plus the injection points the backend tests use;
    /// production wiring never calls these.
    #[cfg(test)]
    pub(super) fn for_tests(
        state: &Path,
        memory: Arc<super::brain::Memory>,
        owner: &str,
    ) -> BriefingApp {
        Arc::new(Self {
            app: RwLock::new(None),
            memory,
            owner: owner.into(),
            store: Mutex::new(
                store::Store::open(&state.join("briefings.sqlite3")).expect("briefing store"),
            ),
            model: RwLock::new(tests_support::ScriptModel::new(Vec::new())),
            sources: RwLock::new(Arc::new(runner::EngineSources)),
            notifier: RwLock::new(Arc::new(runner::StdoutNotifier)),
            clock: RwLock::new(Arc::new(schedule::TestClock::at(0))),
            notify: tokio::sync::Notify::new(),
        })
    }
    #[cfg(test)]
    pub(super) fn set_model(&self, model: Arc<dyn runner::Model>) {
        *self.model.write().expect("briefing model") = model;
    }
    #[cfg(test)]
    pub(super) fn set_sources(&self, sources: Arc<dyn runner::SourceFetch>) {
        *self.sources.write().expect("briefing sources") = sources;
    }
    #[cfg(test)]
    pub(super) fn set_notifier(&self, notifier: Arc<dyn runner::Notifier>) {
        *self.notifier.write().expect("briefing notifier") = notifier;
    }
    #[cfg(test)]
    pub(super) fn set_clock(&self, clock: Arc<dyn Clock>) {
        *self.clock.write().expect("briefing clock") = clock;
    }
}

/// The full state document: settings with their revision, the next scheduled
/// instant, bounded recent runs and the settings audit trail.
pub(super) fn state_json(b: &BriefingApp) -> Result<Value, Failure> {
    let now = b.clock().now_ms();
    let mut store = b
        .store
        .lock()
        .map_err(|_| Failure("briefing store is unavailable"))?;
    let (revision, settings) = store
        .read_settings(now)
        .map_err(|e| Failure(e.store_message()))?;
    let next = runner::next_scheduled_at(b, &mut store, &settings, now);
    let runs = store
        .recent_runs()
        .map_err(|e| Failure(e.store_message()))?;
    let audit = store.audit_rows().map_err(|e| Failure(e.store_message()))?;
    Ok(json!({
        "revision": revision,
        "settings": settings,
        "nextScheduledAt": next,
        "recentRuns": runs.iter().map(run_json).collect::<Vec<_>>(),
        "settingsAudit": audit.iter().map(audit_json).collect::<Vec<_>>(),
    }))
}

pub(super) fn run_json(job: &store::JobRow) -> Value {
    json!({
        "id": job.id,
        "kind": job.kind.as_str(),
        "status": job.status.as_str(),
        "createdAt": schedule::iso(job.created_at),
        "updatedAt": schedule::iso(job.updated_at),
        "deliveredAt": job.delivered_at.map(schedule::iso),
        "reason": job.reason,
        "messageId": job.message_id,
    })
}

fn audit_json(row: &store::AuditRow) -> Value {
    json!({"at": schedule::iso(row.at), "revision": row.revision, "fields": row.fields})
}

fn title_for(settings: &BriefingSettings) -> &'static str {
    if settings.language == Language::Ko {
        "브리핑"
    } else {
        "Briefings"
    }
}

fn message_json(message: &store::MessageRow) -> Value {
    let meta: Value = serde_json::from_str(&message.meta_json).unwrap_or_else(
        |_| json!({"id": message.id, "kind": message.kind.as_str(), "sources": []}),
    );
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

/// The reserved conversation row projected into the existing chat shapes, with
/// `briefing: true` and an empty message list (bodies live in the detail view,
/// matching how the engine list projects threads). None while nothing was ever
/// delivered, so an empty profile has no briefing row.
pub(super) fn list_row(b: &BriefingApp) -> Result<Option<Value>, Failure> {
    let now = b.clock().now_ms();
    let mut store = b
        .store
        .lock()
        .map_err(|_| Failure("briefing store is unavailable"))?;
    if store
        .message_count()
        .map_err(|e| Failure(e.store_message()))?
        == 0
    {
        return Ok(None);
    }
    let (_, settings) = store
        .read_settings(now)
        .map_err(|e| Failure(e.store_message()))?;
    let messages = store
        .visible_messages()
        .map_err(|e| Failure(e.store_message()))?;
    let first = messages.first().map(|m| m.created_at).unwrap_or(now);
    let last = messages.last().map(|m| m.created_at).unwrap_or(now);
    Ok(Some(json!({
        "activeRunId": Value::Null,
        "activity": [],
        "changes": [],
        "missingChanges": false,
        "worktreePath": Value::Null,
        "id": RESERVED_THREAD,
        "briefing": true,
        "nextScheduledAt": runner::next_scheduled_at(b,&mut store,&settings,now),
        "title": title_for(&settings),
        "createdAt": schedule::iso(first),
        "updatedAt": schedule::iso(last),
        "lastActivity": schedule::iso(last),
        "projectId": Value::Null,
        "provider": Value::Null,
        "model": Value::Null,
        "options": [],
        "accessMode": Value::Null,
        "interactionMode": Value::Null,
        "pinned": false,
        "archived": false,
        "status": "idle",
        "messages": [],
    })))
}

/// The read-only conversation detail: normal assistant messages with briefing
/// metadata, no pending questions, no plan, no run. Reads only the canonical
/// store, so it works while the engine is unavailable.
pub(super) fn detail_view(b: &BriefingApp) -> Result<Value, Failure> {
    let now = b.clock().now_ms();
    let mut store = b
        .store
        .lock()
        .map_err(|_| Failure("briefing store is unavailable"))?;
    let (_, settings) = store
        .read_settings(now)
        .map_err(|e| Failure(e.store_message()))?;
    let messages = store
        .visible_messages()
        .map_err(|e| Failure(e.store_message()))?;
    let first = messages.first().map(|m| m.created_at).unwrap_or(now);
    let last = messages.last().map(|m| m.created_at).unwrap_or(now);
    let view = json!({
        "activeRunId": Value::Null,
        "activity": [],
        "changes": [],
        "missingChanges": false,
        "worktreePath": Value::Null,
        "id": RESERVED_THREAD,
        "briefing": true,
        "nextScheduledAt": runner::next_scheduled_at(b,&mut store,&settings,now),
        "title": title_for(&settings),
        "createdAt": schedule::iso(first),
        "updatedAt": schedule::iso(last),
        "lastActivity": schedule::iso(last),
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
        "pendingQuestions": [],
        "reactions": {},
        "plan": Value::Null,
        "runInProgress": false,
    });
    Ok(view)
}

/// Start the single background scheduler loop. The loop stops when the daemon
/// shuts down: the shutdown flag is set and the task joined, so no publication
/// runs against a dying process.
pub(super) fn spawn_loop(
    b: &BriefingApp,
) -> (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
) {
    let (shutdown, shutdown_rx) = tokio::sync::watch::channel(false);
    let b = b.clone();
    let handle = tokio::spawn(async move {
        runner::loop_task(b, shutdown_rx).await;
    });
    (shutdown, handle)
}

impl store::StoreError {
    pub(super) fn store_message(&self) -> &'static str {
        "the briefing store is unavailable"
    }
}

#[cfg(test)]
mod tests_support {
    use super::*;
    use crate::desktop_chat::brain::Memory;
    use arca_brain::BrainStore;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A scriptable model: each generate pops the next answer; an empty script
    /// records the call and returns a model failure.
    pub(super) struct ScriptModel {
        pub(super) answers: Mutex<Vec<Result<String, String>>>,
        pub(super) prompts: Mutex<Vec<String>>,
        pub(super) calls: AtomicU64,
    }

    impl ScriptModel {
        pub(super) fn new(answers: Vec<Result<String, String>>) -> Arc<Self> {
            Arc::new(Self {
                answers: Mutex::new(answers),
                prompts: Mutex::new(Vec::new()),
                calls: AtomicU64::new(0),
            })
        }
        pub(super) fn calls(&self) -> u64 {
            self.calls.load(Ordering::SeqCst)
        }
        pub(super) fn prompts(&self) -> Vec<String> {
            self.prompts.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl runner::Model for ScriptModel {
        async fn generate(&self, prompt: String) -> Result<String, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.prompts.lock().unwrap().push(prompt);
            self.answers
                .lock()
                .unwrap()
                .pop()
                .unwrap_or(Err("provider-unavailable".into()))
        }
    }

    /// Scriptable external sources: no network ever.
    pub(super) struct FakeSources {
        pub(super) evidence: Mutex<super::evidence::ExternalEvidence>,
        pub(super) geocodes: Mutex<Vec<Result<Vec<super::evidence::WeatherLocation>, String>>>,
        pub(super) collect_calls: AtomicU64,
    }

    impl FakeSources {
        pub(super) fn new(evidence: super::evidence::ExternalEvidence) -> Arc<Self> {
            Arc::new(Self {
                evidence: Mutex::new(evidence),
                geocodes: Mutex::new(Vec::new()),
                collect_calls: AtomicU64::new(0),
            })
        }
    }

    #[async_trait::async_trait]
    impl runner::SourceFetch for FakeSources {
        async fn collect(
            &self,
            _sources: &[super::evidence::ApprovedSource],
            _weather: Option<&super::evidence::WeatherLocation>,
            _now_ms: i64,
        ) -> super::evidence::ExternalEvidence {
            self.collect_calls.fetch_add(1, Ordering::SeqCst);
            self.evidence.lock().unwrap().clone()
        }
        async fn geocode(
            &self,
            _query: &str,
        ) -> Result<Vec<super::evidence::WeatherLocation>, String> {
            self.geocodes
                .lock()
                .unwrap()
                .pop()
                .unwrap_or(Err("provider-unavailable".into()))
        }
    }

    /// Captures notification events instead of writing the stdout pipe.
    pub(super) struct CaptureNotifier(pub(super) Mutex<Vec<(String, bool)>>);

    impl runner::Notifier for CaptureNotifier {
        fn briefing_ready(&self, message_id: &str, notify: bool) {
            self.0
                .lock()
                .unwrap()
                .push((message_id.to_string(), notify));
        }
        fn history_cleared(&self, event_id: &str) {
            self.0.lock().unwrap().push((event_id.to_string(), false));
        }
    }

    /// A Memory wrapper over a temp Brain store for runner and route tests.
    pub(super) fn test_memory(dir: &Path) -> Arc<Memory> {
        let store = BrainStore::open(&dir.join("brain.sqlite3")).expect("brain store");
        Arc::new(Memory::with_store(store, dir.join("memory-thread")).expect("memory"))
    }

    pub(super) fn test_app(
        dir: &Path,
        owner: &str,
        now_ms: i64,
    ) -> (BriefingApp, schedule::TestClock) {
        let memory = test_memory(dir);
        let b = Briefing::for_tests(dir, memory, owner);
        let clock = schedule::TestClock::at(now_ms);
        b.set_clock(Arc::new(clock.clone()));
        (b, clock)
    }

    fn hex_of(text: &str) -> String {
        use sha2_11::{Digest, Sha256};
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// One recorded chat event with one open promise due at `due_ms`.
    pub(super) fn seed_due_promise(memory: &Memory, key: &str, due_ms: i64) -> arca_brain::Promise {
        use arca_brain::{
            Commit, DueSpec, EntityKind, EventChannel, EventTrust, NewEvent, NewPromise, SourceSpan,
        };
        let (me, them) = {
            let me = memory
                .store
                .create_entity(
                    &Commit::new(
                        "briefing-runner-tests",
                        format!("{key}-me"),
                        hex_of(&format!("{key}-me")),
                    ),
                    EntityKind::Person,
                    "Me",
                )
                .expect("seed me")
                .value
                .id;
            let them = memory
                .store
                .create_entity(
                    &Commit::new(
                        "briefing-runner-tests",
                        format!("{key}-them"),
                        hex_of(&format!("{key}-them")),
                    ),
                    EntityKind::Person,
                    "Them",
                )
                .expect("seed them")
                .value
                .id;
            (me, them)
        };
        let action = "send the report";
        let text = format!("Please remember to {action} this week.");
        let commit = Commit::new("briefing-runner-tests", key, hex_of(&text));
        let event = memory
            .store
            .record_event(
                &commit,
                NewEvent {
                    channel: EventChannel::T3,
                    source_account: "local".into(),
                    source_object: "thread".into(),
                    source_revision: "1".into(),
                    segment_key: "body".into(),
                    thread_key: Some("thread".into()),
                    occurred_at: 0,
                    trust: EventTrust::Direct,
                    source_ref: serde_json::json!({"title": "Planning chat"}),
                    content_hash: hex_of(&text),
                },
            )
            .expect("seed event")
            .value;
        memory
            .store
            .add_search_doc(
                &Commit::new("briefing-runner-tests", format!("{key}-text"), "text-hash"),
                arca_brain::NewSearchDoc {
                    event_id: event.id.clone(),
                    span_key: "body".into(),
                    normalized_text: text.clone(),
                },
            )
            .expect("seed text");
        let start = text.find(action).expect("action in text") as i64;
        memory
            .store
            .add_promise(
                &Commit::new(
                    "briefing-runner-tests",
                    format!("{key}-promise"),
                    "promise-hash",
                ),
                NewPromise {
                    commitment_key: format!("commitment-{key}"),
                    promisor_id: me,
                    beneficiary_id: them,
                    action: action.into(),
                    source_event_id: event.id,
                    source_span: SourceSpan::Text {
                        start_byte: start,
                        end_byte: start + action.len() as i64,
                    },
                    due: Some(DueSpec::At(due_ms)),
                },
                None,
            )
            .expect("seed promise")
            .value
    }

    /// A valid evidence reply citing `source_id` with its exact excerpt.
    pub(super) fn reply_for(source_id: &str, excerpt: &str, sentence: &str) -> String {
        serde_json::json!({
            "greeting": "Good morning.",
            "items": [{"id": source_id, "excerpt": excerpt, "sentence": sentence}],
            "closing": "That is everything."
        })
        .to_string()
    }
}
