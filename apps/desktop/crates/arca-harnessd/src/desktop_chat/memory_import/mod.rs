//! "Bring in my memory": find the notes and files this Mac already holds (Obsidian vaults,
//! Google Drive for desktop, Apple Notes, what coding agents remember, Slack through Composio),
//! put each document into the local Brain's search index, then read them in the background for
//! people, projects, promises and decisions.
//!
//! Everything stays on this Mac. Private files are never opened (`redact`), credential-shaped text
//! is blanked before it is stored, and the second step runs on the user's own AI subscription, one
//! document at a time with a pause between, so it can be stopped and picked up again: what is
//! indexed and what is already read lives in `ledger`.
//!
//! Documents use the Brain's `legacy` channel on purpose. The Memory timeline and its daily
//! summaries list every other channel, and thousands of old notes must not flood them or spend a
//! model call per past day.

mod ledger;
mod notes;
mod redact;
mod slack;
mod sources;

use super::*;
use arca_brain::{BrainStore, Commit, EventChannel, EventTrust, NewEvent, NewSearchDoc};
use ledger::{Ledger, Row};
use serde::Serialize;
use sha2_11::{Digest, Sha256};
use sources::Found;
use std::path::Path;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

const DEVICE: &str = "desktop-import";
pub const SOURCES: [&str; 5] = ["obsidian", "drive", "notes", "agents", "slack"];
/// Documents read for people and projects per Import press; the rest wait for "continue".
const EXTRACT_CAP: usize = 300;
/// A pause between model calls, so a big import never crowds out the person's own chats.
const EXTRACT_PAUSE: Duration = Duration::from_millis(2500);
/// A promise found in a document this old is history, not something still owed.
const STALE_PROMISE_MS: i64 = 90 * 86_400_000;
const EXTRACT_CHARS: usize = 20_000;

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn commit(op: &str, key: &str) -> Commit {
    let id = hash(key);
    Commit::new(DEVICE, format!("{op}:{id}"), id)
}
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

// --- Progress --------------------------------------------------------------------------------

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub source: String,
    /// `denied` (macOS or the person said no), `unavailable`, `slack`.
    pub reason: String,
}

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// idle · scanning · indexing · extracting · paused · done · canceled
    pub state: String,
    pub sources: Vec<String>,
    pub current: Option<String>,
    pub total: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub unreadable: usize,
    /// Documents read for people and projects this run.
    pub extracted: usize,
    /// Documents indexed but not read yet: "continue" picks them up.
    pub remaining: usize,
    /// `ai` when no signed-in subscription could take the reading step.
    pub error: Option<String>,
    pub notices: Vec<Notice>,
    pub started_at: i64,
}

pub struct Importer {
    dir: PathBuf,
    ledger: Ledger,
    status: std::sync::Mutex<Status>,
    cancel: AtomicBool,
    running: AtomicBool,
}

impl Importer {
    pub fn open(dir: PathBuf) -> Option<Self> {
        let ledger = Ledger::open(&dir.join("ledger.sqlite3")).ok()?;
        let me = Self {
            dir,
            ledger,
            status: Default::default(),
            cancel: AtomicBool::new(false),
            running: AtomicBool::new(false),
        };
        // A run that was cut off by quitting the app waits for the person; it never restarts alone.
        let (sources, phase) = me.saved();
        me.set(|s| {
            s.state = if phase == "running" { "paused" } else { "idle" }.into();
            s.remaining = me.ledger.counts(&sources).1;
            s.sources = sources;
        });
        Some(me)
    }
    fn saved(&self) -> (Vec<String>, String) {
        let j: Value = std::fs::read(self.dir.join("job.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(Value::Null);
        let sources = j["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                v.as_str()
                    .filter(|s| SOURCES.contains(s))
                    .map(str::to_owned)
            })
            .collect();
        (sources, j["phase"].as_str().unwrap_or("").to_owned())
    }
    fn save(&self, sources: &[String], phase: &str) {
        let _ = std::fs::write(
            self.dir.join("job.json"),
            json!({"sources": sources, "phase": phase}).to_string(),
        );
    }
    pub fn snapshot(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    fn set(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

static REGISTRY: LazyLock<std::sync::Mutex<HashMap<PathBuf, Arc<Importer>>>> =
    LazyLock::new(Default::default);

/// One importer per profile folder, so the status survives the Settings sheet closing.
fn importer(s: &Service) -> Option<Arc<Importer>> {
    let mut reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = reg.get(&s.state) {
        return Some(i.clone());
    }
    let i = Arc::new(Importer::open(s.state.join("memory-import"))?);
    reg.insert(s.state.clone(), i.clone());
    Some(i)
}

// --- Listing and indexing --------------------------------------------------------------------

pub struct Entry {
    /// What names it inside its source: a path, a note id, `#channel · day`.
    pub object: String,
    pub title: String,
    pub mtime: i64,
    /// Changes whenever the document may have: lets a repeat run skip it without reading it.
    pub rev: String,
    pub text: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Reader {
    File,
    Note,
    Inline,
}

pub struct Listed {
    pub entries: Vec<Entry>,
    pub reader: Reader,
    pub trust: EventTrust,
    pub notice: Option<&'static str>,
}

/// The accounts disconnected in Settings → Connections, as the Slack import reads them.
#[cfg(test)]
pub(super) fn ignored_in(state: &Path) -> Vec<String> {
    slack::ignored(state)
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

fn file_entries(found: Found) -> Vec<Entry> {
    found
        .files
        .into_iter()
        .map(|f| Entry {
            object: f.path.to_string_lossy().into_owned(),
            title: f.title,
            mtime: f.mtime_ms,
            rev: format!("{}-{}", f.mtime_ms, f.size),
            text: None,
        })
        .collect()
}

fn list_local(home: &Path, id: &str) -> Listed {
    let file = |found: Found| Listed {
        entries: file_entries(found),
        reader: Reader::File,
        trust: EventTrust::Direct,
        notice: None,
    };
    match id {
        "obsidian" => file(sources::obsidian(home)),
        "drive" => file(sources::drive(home)),
        "agents" => file(sources::agents(home)),
        "notes" => match notes::list() {
            notes::Access::Ready(list) => Listed {
                entries: list
                    .into_iter()
                    .map(|n| Entry {
                        object: n.id,
                        title: n.name,
                        mtime: n.mtime,
                        rev: n.mtime.to_string(),
                        text: None,
                    })
                    .collect(),
                reader: Reader::Note,
                trust: EventTrust::Direct,
                notice: None,
            },
            notes::Access::Denied => Listed {
                entries: vec![],
                reader: Reader::Note,
                trust: EventTrust::Direct,
                notice: Some("denied"),
            },
            notes::Access::Unavailable => Listed {
                entries: vec![],
                reader: Reader::Note,
                trust: EventTrust::Direct,
                notice: Some("unavailable"),
            },
        },
        _ => Listed {
            entries: vec![],
            reader: Reader::File,
            trust: EventTrust::Direct,
            notice: Some("unavailable"),
        },
    }
}

async fn list_slack(home: &Path, ignored: &[String]) -> Listed {
    let none = |notice| Listed {
        entries: vec![],
        reader: Reader::Inline,
        trust: EventTrust::External,
        notice: Some(notice),
    };
    let slack::State::Ready(account) = slack::state(home, ignored).await else {
        return none("unavailable");
    };
    let Ok(messages) = account.messages().await else {
        return none("slack");
    };
    let entries = slack::group(&messages)
        .into_iter()
        .map(|(title, text, mtime)| Entry {
            object: title.clone(),
            title,
            mtime,
            rev: hash(&text),
            text: Some(text),
        })
        .collect();
    Listed {
        entries,
        reader: Reader::Inline,
        trust: EventTrust::External,
        notice: None,
    }
}

fn read(reader: Reader, e: &Entry) -> Option<String> {
    match reader {
        Reader::File => sources::text(Path::new(&e.object)),
        Reader::Note => notes::read(&e.object),
        Reader::Inline => e.text.clone(),
    }
}

/// Puts one source's documents into the Brain's search index. Unchanged ones are skipped without
/// being read; a changed one replaces its older revision. Returns false when cancelled.
pub fn index_source(imp: &Importer, store: &BrainStore, source: &str, listed: Listed) -> bool {
    for e in listed.entries {
        if imp.cancelled() {
            return false;
        }
        let key = format!("{source}\u{1f}{}", e.object);
        let prior = imp.ledger.get(&key);
        if prior.as_ref().is_some_and(|p| p.rev == e.rev) {
            imp.set(|s| s.skipped += 1);
            continue;
        }
        let Some(text) = read(listed.reader, &e).and_then(|t| sources::clean(&t)) else {
            imp.set(|s| s.unreadable += 1);
            continue;
        };
        let h = hash(&text);
        if let Some(p) = prior.as_ref().filter(|p| p.hash == h) {
            let _ = imp.ledger.put(&Row {
                rev: e.rev.clone(),
                mtime: e.mtime,
                ..p.clone()
            });
            imp.set(|s| s.skipped += 1);
            continue;
        }
        if let Some(p) = &prior {
            let _ = store.revoke_event(
                &commit("revoke", &format!("{key}\u{1f}{}", p.hash)),
                &p.event,
            );
        }
        let body = format!("{}\n\n{text}", e.title);
        let stored = (|| -> std::result::Result<String, arca_brain::BrainError> {
            let event = store.record_event(
                &commit("event", &format!("{key}\u{1f}{h}")),
                NewEvent {
                    channel: EventChannel::Legacy,
                    source_account: format!("import:{source}"),
                    source_object: e.object.clone(),
                    source_revision: h.clone(),
                    segment_key: "doc".into(),
                    thread_key: Some(format!("import:{source}")),
                    occurred_at: e.mtime,
                    trust: listed.trust,
                    source_ref: json!({"origin": "import", "source": source, "title": e.title, "path": e.object, "modifiedAt": e.mtime}),
                    content_hash: h.clone(),
                },
            )?;
            store.add_search_doc(
                &commit("doc", &format!("{key}\u{1f}{h}")),
                NewSearchDoc {
                    event_id: event.value.id.clone(),
                    span_key: "body".into(),
                    normalized_text: body.clone(),
                },
            )?;
            Ok(event.value.id)
        })();
        match stored {
            Ok(event) => {
                let _ = imp.ledger.put(&Row {
                    key,
                    source: source.into(),
                    event,
                    rev: e.rev,
                    hash: h,
                    mtime: e.mtime,
                    chars: text.chars().count() as i64,
                    extracted: false,
                    title: e.title,
                });
                imp.set(|s| s.indexed += 1);
            }
            Err(_) => imp.set(|s| s.unreadable += 1),
        }
    }
    true
}

// --- Reading documents for people, projects, promises, decisions ------------------------------

type Ask = dyn Fn(String) -> Pin<Box<dyn Future<Output = std::result::Result<String, &'static str>> + Send>>
    + Send
    + Sync;

fn source_label(id: &str) -> &'static str {
    match id {
        "obsidian" => "an Obsidian note",
        "drive" => "a Google Drive document",
        "notes" => "an Apple Notes note",
        "agents" => "a note an AI coding agent keeps about the user",
        "slack" => "a day of the user's Slack conversation",
        _ => "a document",
    }
}

fn clip(body: &str) -> String {
    match body.char_indices().nth(EXTRACT_CHARS) {
        Some((cut, _)) => format!("{}\n[… cut …]", &body[..cut]),
        None => body.to_owned(),
    }
}

/// The reading prompt for one document, with the names Brain already knows so repeated mentions
/// resolve to the same pages.
fn prompt(
    memory: &brain::Memory,
    source: &str,
    title: &str,
    body: &str,
) -> std::result::Result<String, arca_brain::BrainError> {
    use arca_brain::EntityKind;
    let index = memory.store.memory_index()?;
    let names = |kind: EntityKind| {
        index
            .entries
            .iter()
            .filter(|e| e.entity.kind == kind && e.entity.id != memory.owner)
            .filter(|e| !brain::is_placeholder_person(&e.entity))
            .map(|e| e.entity.display_name.clone())
            .take(200)
            .collect::<Vec<_>>()
    };
    let keys: Vec<Value> = index
        .decisions
        .iter()
        .filter(|d| d.replaced_by.is_none())
        .map(|d| json!({"key": d.claim.slot_key.rsplit('\u{1f}').next()}))
        .take(100)
        .collect();
    Ok(format!(
        r#"You keep Arca's memory for the user. Below is {what} from the user's own files, titled "{title}". Reply with one JSON object only, no prose and no code fence:
{schema}
Rules:
- "me" is the user. Never list the user or an AI assistant as a person.
{people_rules}
- Record only real, named people and projects the document is about, and only what it states as fact. Skip generic advice, tutorials, code, and rules written for an AI assistant ("always answer in Korean" is not a person or a decision).
- promises: something one side said they will do for the other that is still open. "from" owes it, "to" is owed it; one of them is "me". "due" is YYYY-MM-DD or null.
- decisions: something the user says was decided. "text" is one sentence in first person plural in the document's language: Korean "우리는 …하기로 했다.", English "We decided to …". "key" is a short kebab-case topic; reuse a known key when it changes an earlier decision. "project" names its project, or null.
- "quote" is copied exactly from the document.
- Use the known spellings of names. Use empty arrays when nothing applies.
Known people: {people}
Known projects: {projects}
Known decisions: {keys}
<<<DOCUMENT
{body}
DOCUMENT>>>"#,
        what = source_label(source),
        schema = brain::EXTRACTION_SCHEMA,
        people_rules = brain::EXTRACTION_PEOPLE_RULES,
        people = json!(names(EntityKind::Person)),
        projects = json!(names(EntityKind::Project)),
        keys = Value::Array(keys),
        body = clip(body),
    ))
}

/// The model's reply as an extraction. A promise found in an old document is dropped.
fn reading(reply: &str, mtime: i64, now: i64) -> Option<brain::Extraction> {
    let (start, end) = (reply.find('{')?, reply.rfind('}')?);
    let mut j: Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
    if now - mtime > STALE_PROMISE_MS
        && let Some(o) = j.as_object_mut()
    {
        o.remove("promises");
    }
    brain::parse_extraction(&j.to_string())
}

/// Reads indexed documents one at a time, newest first. Returns `Some("ai")` when the model could
/// not be reached, so the run can pause instead of failing every remaining document.
async fn extract(
    imp: &Arc<Importer>,
    memory: &Arc<brain::Memory>,
    sources: &[String],
    ask: &Ask,
    pause: Duration,
    cap: usize,
) -> Option<&'static str> {
    for _ in 0..cap {
        if imp.cancelled() {
            return None;
        }
        let row = imp.ledger.pending(sources, 1).into_iter().next()?;
        let m = memory.clone();
        let (event, source, title) = (row.event.clone(), row.source.clone(), row.title.clone());
        let made = tokio::task::spawn_blocking(move || {
            let body = m.store.event_text(&event).ok().flatten()?;
            Some((prompt(&m, &source, &title, &body).ok()?, body))
        })
        .await
        .ok()
        .flatten();
        let Some((text, body)) = made else {
            imp.ledger.mark_extracted(&row.key);
            continue;
        };
        let reply = match ask(text).await {
            Ok(r) => r,
            Err(_) => return Some("ai"),
        };
        if let Some(x) = reading(&reply, row.mtime, now_ms()) {
            let (m, event) = (memory.clone(), row.event.clone());
            let _ = tokio::task::spawn_blocking(move || m.apply(&event, &body, x)).await;
        }
        imp.ledger.mark_extracted(&row.key);
        imp.set(|s| s.extracted += 1);
        tokio::time::sleep(pause).await;
    }
    None
}

/// One whole run: list, index, then read. Everything it did stays in the ledger, so cancelling or
/// quitting loses nothing.
async fn run(
    imp: Arc<Importer>,
    home: PathBuf,
    memory: Arc<brain::Memory>,
    sources: Vec<String>,
    ask: &Ask,
    pause: Duration,
    cap: usize,
) {
    imp.save(&sources, "running");
    imp.set(|s| {
        *s = Status {
            state: "scanning".into(),
            sources: sources.clone(),
            started_at: now_ms(),
            ..Default::default()
        };
    });
    let mut plan = Vec::new();
    for id in &sources {
        if imp.cancelled() {
            break;
        }
        imp.set(|s| s.current = Some(id.clone()));
        let ignored = imp.dir.parent().map(slack::ignored).unwrap_or_default();
        let listed = if id == "slack" {
            list_slack(&home, &ignored).await
        } else {
            let (h, i) = (home.clone(), id.clone());
            tokio::task::spawn_blocking(move || list_local(&h, &i))
                .await
                .unwrap_or_else(|_| Listed {
                    entries: vec![],
                    reader: Reader::File,
                    trust: EventTrust::Direct,
                    notice: Some("unavailable"),
                })
        };
        if let Some(reason) = listed.notice {
            imp.set(|s| {
                s.notices.push(Notice {
                    source: id.clone(),
                    reason: reason.into(),
                })
            });
        }
        imp.set(|s| s.total += listed.entries.len());
        plan.push((id.clone(), listed));
    }
    imp.set(|s| s.state = "indexing".into());
    for (id, listed) in plan {
        if imp.cancelled() {
            break;
        }
        imp.set(|s| s.current = Some(id.clone()));
        let (i, m) = (imp.clone(), memory.clone());
        let _ = tokio::task::spawn_blocking(move || index_source(&i, &m.store, &id, listed)).await;
    }
    let mut error = None;
    if !imp.cancelled() {
        imp.set(|s| {
            s.state = "extracting".into();
            s.current = None;
        });
        error = extract(&imp, &memory, &sources, ask, pause, cap).await;
    }
    let left = imp.ledger.counts(&sources).1;
    let canceled = imp.cancelled();
    imp.set(|s| {
        s.current = None;
        s.remaining = left;
        s.error = error.map(str::to_owned);
        s.state = if canceled {
            "canceled"
        } else if error.is_some() {
            "paused"
        } else {
            "done"
        }
        .into();
    });
    imp.save(
        &sources,
        if canceled || error.is_some() {
            "running"
        } else {
            "done"
        },
    );
}

// --- Routes ----------------------------------------------------------------------------------

fn refuse(msg: &'static str, code: StatusCode) -> Response {
    (code, Json(json!({"code": "badRequest", "message": msg}))).into_response()
}
type Phone = Option<axum::Extension<super::idle::FromPhone>>;
const FROM_PHONE: &str = "importing memory is done on the Mac";

/// Reading this Mac's files is never something a request from the phone relay may start.
fn mac_only(phone: &Phone) -> Option<Response> {
    phone
        .is_some()
        .then(|| refuse(FROM_PHONE, StatusCode::FORBIDDEN))
}

async fn scan_one(home: PathBuf, ignored: Vec<String>, id: String, ask: bool) -> Value {
    let done = |state: &str,
                count: Option<usize>,
                bytes: Option<u64>,
                labels: Vec<String>,
                truncated: bool,
                cloud: usize| {
        json!({"id": id, "state": state, "count": count, "bytes": bytes, "labels": labels, "truncated": truncated, "cloudOnly": cloud})
    };
    match id.as_str() {
        "slack" => match slack::state(&home, &ignored).await {
            slack::State::Ready(_) => done("ready", None, None, vec![], false, 0),
            slack::State::Connect(_) => done("connect", None, None, vec![], false, 0),
            slack::State::Unavailable => done("unavailable", None, None, vec![], false, 0),
        },
        // Listing Notes makes macOS ask whether Arca may control it, so it only happens when the
        // person pressed Check or Import, never from merely opening the page.
        "notes" if !ask => done(
            if notes::installed() {
                "ask"
            } else {
                "unavailable"
            },
            None,
            None,
            vec![],
            false,
            0,
        ),
        "notes" => match tokio::task::spawn_blocking(notes::list).await {
            Ok(notes::Access::Ready(list)) => done(
                if list.is_empty() { "empty" } else { "ready" },
                Some(list.len()),
                None,
                vec![],
                false,
                0,
            ),
            Ok(notes::Access::Denied) => done("denied", None, None, vec![], false, 0),
            _ => done("unavailable", None, None, vec![], false, 0),
        },
        "obsidian" | "drive" | "agents" => {
            let which = id.clone();
            let found = tokio::task::spawn_blocking(move || match which.as_str() {
                "obsidian" => sources::obsidian(&home),
                "drive" => sources::drive(&home),
                _ => sources::agents(&home),
            })
            .await
            .unwrap_or_default();
            done(
                if found.files.is_empty() && found.denied {
                    "denied"
                } else if found.files.is_empty() {
                    "empty"
                } else {
                    "ready"
                },
                Some(found.files.len()),
                Some(found.bytes()),
                found.labels.clone(),
                found.truncated,
                found.cloud_only,
            )
        }
        _ => done("unavailable", None, None, vec![], false, 0),
    }
}

/// What is on this Mac, one source at a time (`?source=`) so a slow one, like the Notes
/// permission dialog, never holds the others back. Counts and names only: no text leaves disk.
pub(super) async fn scan(
    State(s): State<App>,
    phone: Phone,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    if let Some(refused) = mac_only(&phone) {
        return refused;
    }
    let Some(id) = q.get("source").filter(|id| SOURCES.contains(&id.as_str())) else {
        return refuse("unknown source", StatusCode::BAD_REQUEST);
    };
    let ignored = slack::ignored(&s.state);
    Json(
        scan_one(
            home(),
            ignored,
            id.clone(),
            q.get("ask").is_some_and(|v| v == "1"),
        )
        .await,
    )
    .into_response()
}

pub(super) async fn status(State(s): State<App>) -> Response {
    match importer(&s) {
        Some(i) => Json(i.snapshot()).into_response(),
        None => Failure("memory import is unavailable").into_response(),
    }
}

#[derive(Deserialize, Default)]
pub(super) struct Start {
    sources: Option<Vec<String>>,
}

/// Starts (or continues) an import. Without `sources` it continues the last one.
pub(super) async fn start(
    State(s): State<App>,
    phone: Phone,
    body: Option<Json<Start>>,
) -> Response {
    if let Some(refused) = mac_only(&phone) {
        return refused;
    }
    let Some(imp) = importer(&s) else {
        return Failure("memory import is unavailable").into_response();
    };
    let (saved, _) = imp.saved();
    let wanted = body.and_then(|b| b.0.sources).unwrap_or(saved);
    if wanted.is_empty() || wanted.iter().any(|w| !SOURCES.contains(&w.as_str())) {
        return refuse("choose what to import", StatusCode::BAD_REQUEST);
    }
    let sources: Vec<String> = SOURCES
        .iter()
        .filter(|k| wanted.iter().any(|w| w == **k))
        .map(|k| (*k).to_owned())
        .collect();
    if imp.running.swap(true, Ordering::SeqCst) {
        return Json(imp.snapshot()).into_response();
    }
    imp.cancel.store(false, Ordering::SeqCst);
    imp.set(|st| {
        *st = Status {
            state: "scanning".into(),
            sources: sources.clone(),
            started_at: now_ms(),
            ..Default::default()
        };
    });
    let (app, runner, activity) = (s.clone(), imp.clone(), s.idle.track());
    tokio::spawn(async move {
        let _activity = activity;
        let ask_app = app.clone();
        let ask: Box<Ask> = Box::new(move |prompt| {
            let app = ask_app.clone();
            Box::pin(async move { super::turns::toolless(&app, &prompt).await.map_err(|f| f.0) })
        });
        run(
            runner.clone(),
            home(),
            app.memory.clone(),
            sources,
            &*ask,
            EXTRACT_PAUSE,
            EXTRACT_CAP,
        )
        .await;
        runner.running.store(false, Ordering::SeqCst);
    });
    Json(imp.snapshot()).into_response()
}

pub(super) async fn cancel(State(s): State<App>, phone: Phone) -> Response {
    if let Some(refused) = mac_only(&phone) {
        return refused;
    }
    let Some(imp) = importer(&s) else {
        return Failure("memory import is unavailable").into_response();
    };
    imp.cancel.store(true, Ordering::SeqCst);
    Json(imp.snapshot()).into_response()
}

/// The page to open so the person can connect Slack.
pub(super) async fn connect_slack(State(s): State<App>, phone: Phone) -> Response {
    if let Some(refused) = mac_only(&phone) {
        return refused;
    }
    match slack::state(&home(), &slack::ignored(&s.state)).await {
        slack::State::Connect(cfg) => match slack::connect_url(&cfg).await {
            Some(url) => Json(json!({"url": url})).into_response(),
            None => refuse("Slack could not be reached", StatusCode::BAD_GATEWAY),
        },
        slack::State::Ready(_) => refuse("Slack is already connected", StatusCode::CONFLICT),
        slack::State::Unavailable => {
            refuse("no connection service on this Mac", StatusCode::NOT_FOUND)
        }
    }
}

/// The imported documents that mention the query, for Memory's search.
pub(super) fn documents_json(
    store: &BrainStore,
    q: &str,
) -> std::result::Result<Value, arca_brain::BrainError> {
    let q = q.trim();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for hit in store.search_documents(q)? {
        if !seen.insert(hit.event_id.clone()) {
            continue;
        }
        let event = store.get_event(&hit.event_id)?;
        if event.source_ref["origin"] != "import" {
            continue;
        }
        let text = hit.normalized_text;
        let snippet = match text.find(q) {
            Some(at) => {
                let from = text[..at]
                    .char_indices()
                    .rev()
                    .nth(60)
                    .map_or(0, |(i, _)| i);
                text[from..].chars().take(200).collect::<String>()
            }
            None => text.chars().take(160).collect(),
        };
        out.push(json!({
            "eventId": event.id, "source": event.source_ref["source"], "title": event.source_ref["title"],
            "path": event.source_ref["path"], "modifiedAt": event.occurred_at, "snippet": snippet.replace('\n', " "),
        }));
    }
    Ok(json!({"documents": out}))
}

pub(super) async fn documents(
    State(s): State<App>,
    phone: Phone,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    if let Some(refused) = mac_only(&phone) {
        return refused;
    }
    let (memory, q) = (s.memory.clone(), q.get("q").cloned().unwrap_or_default());
    match tokio::task::spawn_blocking(move || documents_json(&memory.store, &q)).await {
        Ok(Ok(v)) => Json(v).into_response(),
        _ => Failure("memory store failed").into_response(),
    }
}

#[cfg(test)]
mod tests;
