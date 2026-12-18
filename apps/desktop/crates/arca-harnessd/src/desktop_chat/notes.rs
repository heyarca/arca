//! Notes the user writes in Memory, and Arca sorting them in the background.
//!
//! The editor saves the whole markdown as the person types (`POST /v3/notes/{id}`). When they
//! pause or leave a note it asks to settle it: the current text goes into the Brain's search
//! index, and the note joins the sorting queue. Sorting reads the note on the toolless
//! subscription path (`turns::toolless`, like asks and memory extraction) and records what it
//! found against one bookkeeping event: links to People and Projects pages that already exist,
//! and to-dos on the owner's ledger (Actions). The person's text is never changed, and undo
//! revokes that event and withdraws the to-dos nobody has touched yet.
//!
//! The queue only starts a model call while no chat run is in flight. The engine shares
//! keep-awake and provider fibers between toolless calls and runs, and a toolless call started
//! while a coding run streams can interrupt that run (see `turns::send`). A note settled during
//! a run waits, polled every few seconds, and is read after the run reaches a terminal state.

use super::brain::{Memory, brain_err, hash, local_timezone, now_ms};
use super::*;
use arca_brain::{
    BrainError, Commit, DueSpec, EntityKind, EventChannel, EventRole, EventTrust, NewEvent,
    NewPromise, Note, SourceSpan,
};
use std::{collections::VecDeque, future::Future};

const DEVICE: &str = "desktop-notes";
pub(super) const BODY_LIMIT: usize = arca_brain::NOTE_MAX_BYTES + 64 * 1024;
const BUSY_POLL: Duration = Duration::from_secs(3);
const PAUSE: Duration = Duration::from_millis(1500);
const SORT_CHARS: usize = 12_000;
const MAX_TODOS: usize = 10;
pub(super) const KINDS: [&str; 7] = [
    "person",
    "project",
    "idea",
    "todo",
    "followup",
    "journal",
    "reference",
];

/// Notes waiting to be sorted, each once, oldest first.
#[derive(Default)]
pub(super) struct Queue {
    pending: std::sync::Mutex<VecDeque<String>>,
    wake: tokio::sync::Notify,
}

impl Queue {
    pub(super) fn push(&self, id: &str) {
        let mut pending = self.pending.lock().unwrap();
        if !pending.iter().any(|known| known == id) {
            pending.push_back(id.to_owned());
        }
        drop(pending);
        self.wake.notify_one();
    }
    fn pop(&self) -> Option<String> {
        self.pending.lock().unwrap().pop_front()
    }
    fn has_work(&self) -> bool {
        !self.pending.lock().unwrap().is_empty()
    }
}

/// The queue loop. `busy` says whether a foreground run is in flight; nothing is popped, and no
/// model call starts, until it says no.
pub(super) async fn work<B, BF, S, SF>(queue: &Queue, poll: Duration, busy: B, sort: S)
where
    B: Fn() -> BF,
    BF: Future<Output = bool>,
    S: Fn(String) -> SF,
    SF: Future<Output = ()>,
{
    loop {
        while queue.has_work() {
            while busy().await {
                tokio::time::sleep(poll).await;
            }
            let Some(id) = queue.pop() else { break };
            sort(id).await;
            tokio::time::sleep(poll.min(PAUSE)).await;
        }
        queue.wake.notified().await;
    }
}

pub(super) fn spawn(s: App) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let queue = s.memory.notes.clone();
        work(&queue, BUSY_POLL, || foreground_busy(&s), |id| sort(&s, id)).await;
    })
}

/// A chat run is preparing, queued, starting, running or waiting (the engine's own projection).
/// When that cannot be read, assume one is.
async fn foreground_busy(s: &App) -> bool {
    let path = s.state.join("engine/userdata/statev2.sqlite");
    let hidden = s.memory.memory_thread();
    tokio::task::spawn_blocking(move || brain::active_chat(&path, hidden.as_deref()))
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(true)
}

async fn sort(s: &App, id: String) {
    let _one = s.memory.extracting.lock().await;
    // The lock can wait behind memory extraction; a run may have started meanwhile.
    if foreground_busy(s).await {
        s.memory.notes.push(&id);
        return;
    }
    let memory = s.memory.clone();
    let note_id = id.clone();
    let Ok(Ok(Some((note, digest, prompt)))) = tokio::task::spawn_blocking(move || {
        let note = memory.store.get_note(&note_id)?;
        let digest = hash(&note.markdown);
        if note.sorting.as_ref().is_some_and(|v| {
            v["hash"] == digest.as_str() && matches!(v["state"].as_str(), Some("done" | "undone"))
        }) {
            return Ok(None);
        }
        let prompt = memory.sort_prompt(&note, &today())?;
        memory.mark_sorting(&note, &digest, "sorting")?;
        Ok::<_, BrainError>(Some((note, digest, prompt)))
    })
    .await
    else {
        return;
    };
    let reply = turns::toolless(s, &prompt).await;
    let memory = s.memory.clone();
    let outcome =
        tokio::task::spawn_blocking(
            move || match reply.ok().as_deref().and_then(parse_sorting) {
                Some(sorted) => memory
                    .apply_sorting(&note.id, &digest, sorted, now_ms())
                    .map(|_| true),
                None => memory.mark_sorting(&note, &digest, "failed").map(|_| false),
            },
        )
        .await;
    match outcome {
        Ok(Ok(true)) => eprintln!("Arca notes: note sorted"),
        Ok(Ok(false)) => eprintln!("Arca notes: sorting skipped"),
        _ => eprintln!("Arca notes: sorting not recorded"),
    }
}

fn today() -> String {
    jiff::Zoned::now().date().to_string()
}

/// What the sorter returns for one note.
#[derive(Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub(super) struct Sorted {
    kind: String,
    title: String,
    tags: Vec<String>,
    people: Vec<String>,
    projects: Vec<String>,
    todos: Vec<SortedTodo>,
}
#[derive(Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
struct SortedTodo {
    action: String,
    due: Option<String>,
}

pub(super) fn parse_sorting(reply: &str) -> Option<Sorted> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    let mut x: Sorted = serde_json::from_str(reply.get(start..=end)?).ok()?;
    x.kind = x.kind.trim().to_lowercase().replace(['-', '_', ' '], "");
    if !KINDS.contains(&x.kind.as_str()) {
        x.kind = "reference".into();
    }
    x.title = clean(&x.title).chars().take(60).collect();
    x.tags = x
        .tags
        .iter()
        .map(|t| clean(t.trim_start_matches('#')).to_lowercase())
        .filter(|t| !t.is_empty() && t.chars().count() <= 24)
        .take(3)
        .collect();
    x.todos.retain(|t| !clean(&t.action).is_empty());
    x.todos.truncate(MAX_TODOS);
    Some(x)
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(SORT_CHARS) {
        Some((cut, _)) => format!("{}\n[… cut …]", &text[..cut]),
        None => text.to_owned(),
    }
}

fn real_date(d: &str) -> bool {
    d.len() == 10 && d.parse::<jiff::civil::Date>().is_ok()
}

impl Memory {
    fn known(&self, kind: EntityKind) -> std::result::Result<Vec<(String, String)>, BrainError> {
        Ok(self
            .store
            .memory_index()?
            .entries
            .into_iter()
            .filter(|e| {
                e.entity.kind == kind && e.entity.id != self.owner && e.entity.id != self.arca
            })
            .map(|e| (e.entity.id, e.entity.display_name))
            .collect())
    }

    pub(super) fn sort_prompt(
        &self,
        note: &Note,
        today: &str,
    ) -> std::result::Result<String, BrainError> {
        let names = |kind| -> std::result::Result<Value, BrainError> {
            Ok(json!(
                self.known(kind)?
                    .into_iter()
                    .map(|(_, n)| n)
                    .take(200)
                    .collect::<Vec<_>>()
            ))
        };
        Ok(format!(
            r#"You sort one note the user wrote for themself. Reply with one JSON object only, no prose and no code fence:
{{"kind":"idea","title":"","tags":[],"people":[],"projects":[],"todos":[{{"action":"","due":null}}]}}
Rules:
- "kind" is one of: person (mostly about one person), project (about one project), idea, todo (mainly things to do), followup (what to do after a meeting or call), journal (a diary entry, how the day or the user felt), reference (facts, links or how-tos to keep).
- "title": at most 6 words in the note's language that say what it is about.
- "tags": up to 3 short topic words in the note's language, without '#'.
- "people" and "projects": only names from the known lists below that the note is about, spelled exactly as listed. Empty when none.
- "todos": things the user says they will do or must do, as short actions in the note's language, close to the note's own words. Skip checked items ("- [x]"). "due" is YYYY-MM-DD or null; today is {today}.
- Never add anything the note does not say.
Known people: {people}
Known projects: {projects}
<<<NOTE
{body}
NOTE>>>"#,
            people = names(EntityKind::Person)?,
            projects = names(EntityKind::Project)?,
            body = clip(&arca_brain::note_search_text(&note.markdown)),
        ))
    }

    /// Record a sorting state (queued, sorting, failed) without touching what an earlier pass found.
    pub(super) fn mark_sorting(
        &self,
        note: &Note,
        digest: &str,
        state: &str,
    ) -> std::result::Result<Value, BrainError> {
        let mut sorting = note.sorting.clone().unwrap_or_else(|| json!({}));
        sorting["state"] = json!(state);
        sorting["pendingHash"] = json!(digest);
        self.store.set_note_sorting(&note.id, &sorting)?;
        Ok(sorting)
    }

    /// Write one sorting pass: links to known pages and to-dos, cited by one bookkeeping event.
    /// A previous pass is replaced; its to-dos that nobody touched and this pass no longer finds
    /// are withdrawn.
    pub(super) fn apply_sorting(
        &self,
        id: &str,
        digest: &str,
        x: Sorted,
        now: i64,
    ) -> std::result::Result<Value, BrainError> {
        let note = self.store.get_note(id)?;
        let revision = format!("{digest}:{now}");
        let key = format!("note-sort\u{1f}{id}\u{1f}{revision}");
        let c = |op: &str| Commit::new(DEVICE, format!("{op}:{}", hash(&key)), hash(&key));
        let event = self
            .store
            .record_event(
                &c("event"),
                NewEvent {
                    channel: EventChannel::User,
                    source_account: "desktop-note".into(),
                    source_object: id.into(),
                    source_revision: revision,
                    // "ask-" segments are the ledger's own bookkeeping, hidden from the days feed;
                    // the note's own index event is what Biography shows.
                    segment_key: "ask-note-sort".into(),
                    thread_key: None,
                    occurred_at: note.created_at,
                    trust: EventTrust::Derived,
                    source_ref: json!({"origin": "note-sort", "noteId": id, "title": note.title}),
                    content_hash: digest.into(),
                },
            )?
            .value
            .id;
        let pick = |kind, names: &[String]| -> std::result::Result<Vec<Value>, BrainError> {
            let known = self.known(kind)?;
            let mut out: Vec<Value> = vec![];
            for name in names {
                let wanted = clean(name).to_lowercase();
                if let Some((eid, display)) = known.iter().find(|(_, n)| n.to_lowercase() == wanted)
                    && !out.iter().any(|v| v["id"] == eid.as_str())
                {
                    self.store.link_event_entity(
                        &Commit::new(
                            DEVICE,
                            format!("link:{}", hash(&format!("{key}\u{1f}{eid}"))),
                            hash(&key),
                        ),
                        &event,
                        eid,
                        EventRole::Mentioned,
                    )?;
                    out.push(json!({"id": eid, "name": display}));
                }
            }
            Ok(out)
        };
        let people = pick(EntityKind::Person, &x.people)?;
        let projects = pick(EntityKind::Project, &x.projects)?;
        let tz = local_timezone();
        let mut todos = vec![];
        for t in &x.todos {
            let action: String = clean(&t.action).chars().take(300).collect();
            let commitment = hash(&format!(
                "note-todo\u{1f}{id}\u{1f}{}",
                action.to_lowercase()
            ));
            let promise =
                self.store.add_promise(
                    &Commit::new(
                        DEVICE,
                        format!("todo:{}", hash(&format!("{key}\u{1f}{commitment}"))),
                        commitment.clone(),
                    ),
                    NewPromise {
                        commitment_key: commitment,
                        promisor_id: self.owner.clone(),
                        beneficiary_id: self.arca.clone(),
                        action: action.clone(),
                        source_event_id: event.clone(),
                        source_span: SourceSpan::Record,
                        due: t.due.as_deref().filter(|d| real_date(d)).map(|d| {
                            DueSpec::LocalDate {
                                date: d.into(),
                                timezone: tz.clone(),
                            }
                        }),
                    },
                    None,
                )?;
            todos.push(json!({"id": promise.value.id, "action": action}));
        }
        if let Some(prev) = note.sorting.as_ref().filter(|p| p["state"] != "undone") {
            self.retire(prev, &todos, &format!("{key}\u{1f}replace"))?;
        }
        let sorting = json!({"state": "done", "hash": digest, "eventId": event, "kind": x.kind,
            "title": x.title, "tags": x.tags, "people": people, "projects": projects,
            "todos": todos, "sortedAt": now});
        self.store.set_note_sorting(id, &sorting)?;
        Ok(sorting)
    }

    /// Hide an earlier pass: revoke its event, withdraw its untouched to-dos not in `keep`.
    fn retire(
        &self,
        prev: &Value,
        keep: &[Value],
        key: &str,
    ) -> std::result::Result<(), BrainError> {
        if let Some(event) = prev["eventId"].as_str() {
            self.store.revoke_event(
                &Commit::new(DEVICE, format!("revoke:{}", hash(key)), hash(key)),
                event,
            )?;
        }
        for todo in prev["todos"].as_array().into_iter().flatten() {
            if let Some(pid) = todo["id"].as_str()
                && !keep.iter().any(|k| k["id"] == pid)
            {
                self.store.withdraw_promise(pid)?;
            }
        }
        Ok(())
    }

    /// Undo the last sorting pass. The note stays as written; a later edit sorts it again.
    pub(super) fn undo_sorting(&self, id: &str) -> std::result::Result<Value, BrainError> {
        let note = self.store.get_note(id)?;
        let Some(prev) = note.sorting.filter(|p| p["state"] == "done") else {
            return Err(BrainError::InvalidTransition("nothing to undo".into()));
        };
        self.retire(
            &prev,
            &[],
            &format!("note-undo\u{1f}{id}\u{1f}{}", prev["eventId"]),
        )?;
        let sorting = json!({"state": "undone", "hash": prev["hash"]});
        self.store.set_note_sorting(id, &sorting)?;
        Ok(sorting)
    }

    pub(super) fn note_row(&self, n: &Note) -> Value {
        let preview: String = arca_brain::note_search_text(&n.markdown)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .skip(1)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect();
        json!({"id": n.id, "title": n.title, "preview": preview, "createdAt": n.created_at,
               "updatedAt": n.updated_at, "sorting": n.sorting})
    }

    fn note_json(&self, n: &Note) -> Value {
        let mut v = self.note_row(n);
        v["markdown"] = json!(n.markdown);
        v
    }

    /// Index the note's current text and queue it for sorting unless that text is already sorted.
    pub(super) fn settle_note(&self, id: &str) -> std::result::Result<Value, BrainError> {
        let note = self.store.get_note(id)?;
        let digest = hash(&note.markdown);
        self.store.index_note(id, &digest)?;
        let sorted = note.sorting.as_ref().is_some_and(|v| {
            v["hash"] == digest.as_str() && matches!(v["state"].as_str(), Some("done" | "undone"))
        });
        if sorted || arca_brain::note_search_text(&note.markdown).is_empty() {
            return Ok(json!({"sorting": note.sorting}));
        }
        let sorting = self.mark_sorting(&note, &digest, "queued")?;
        self.notes.push(id);
        Ok(json!({"sorting": sorting}))
    }
}

// ---- routes ----

async fn blocking(
    f: impl FnOnce() -> std::result::Result<Value, BrainError> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(BrainError::NotFound(_))) => (
            StatusCode::NOT_FOUND,
            Json(json!({"code":"notFound","message":"no such note"})),
        )
            .into_response(),
        Ok(Err(BrainError::Invalid(_) | BrainError::InvalidTransition(_))) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"code":"badRequest","message":"this note change is not valid"})),
        )
            .into_response(),
        Ok(Err(e)) => brain_err(e).into_response(),
        Err(_) => Failure("memory store failed").into_response(),
    }
}

pub(super) async fn list(State(s): State<App>) -> Response {
    let m = s.memory.clone();
    blocking(move || {
        let notes = m.store.list_notes()?;
        Ok(json!({"notes": notes.iter().map(|n| m.note_row(n)).collect::<Vec<_>>()}))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    q: String,
}
pub(super) async fn search(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<SearchQuery>,
) -> Response {
    let m = s.memory.clone();
    blocking(move || {
        let mut rows = vec![];
        for id in m.store.search_notes(&q.q)? {
            if let Ok(n) = m.store.get_note(&id) {
                rows.push(m.note_row(&n));
            }
        }
        Ok(json!({"notes": rows}))
    })
    .await
}

pub(super) async fn read(State(s): State<App>, Path(id): Path<String>) -> Response {
    let m = s.memory.clone();
    blocking(move || Ok(m.note_json(&m.store.get_note(&id)?))).await
}

#[derive(Deserialize)]
pub(super) struct Save {
    markdown: String,
}
/// Save the whole text. Blank text deletes the note: an empty note is never kept.
pub(super) async fn save(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(body): Json<Save>,
) -> Response {
    let m = s.memory.clone();
    blocking(move || {
        if body.markdown.trim().is_empty() {
            m.store.delete_note(
                &Commit::new(DEVICE, format!("delete:{id}:{}", now_ms()), "blank"),
                &id,
            )?;
            return Ok(json!({"deleted": true}));
        }
        let note = m.store.save_note(&id, &body.markdown, now_ms())?;
        Ok(m.note_row(&note))
    })
    .await
}

pub(super) async fn settle(State(s): State<App>, Path(id): Path<String>) -> Response {
    let m = s.memory.clone();
    blocking(move || m.settle_note(&id)).await
}

pub(super) async fn delete(State(s): State<App>, Path(id): Path<String>) -> Response {
    let m = s.memory.clone();
    blocking(move || {
        m.store.delete_note(
            &Commit::new(DEVICE, format!("delete:{id}:{}", now_ms()), "delete"),
            &id,
        )?;
        Ok(json!({"deleted": true}))
    })
    .await
}

pub(super) async fn undo(State(s): State<App>, Path(id): Path<String>) -> Response {
    let m = s.memory.clone();
    blocking(move || Ok(json!({"sorting": m.undo_sorting(&id)?}))).await
}

// ---- phone sync ----
//
// The iPhone keeps its own copy of the notes and trades them over the phone link
// (`librarySync`, collection `notes`). Every write names the text it was based on (`base`, the
// SHA-256 of the markdown it last saw); a write against text that changed since answers
// `conflict` with the Mac's current note, and the phone keeps both texts (README, "Notes").

/// The largest note that rides the phone link, in bytes. One relay frame is 256 KiB.
// ponytail: notes with pasted images over this stay on the Mac; chunk them like meetings if needed.
pub(super) const PHONE_NOTE_BYTES: usize = 96 * 1024;
const SYNC_PAGE: usize = 200;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub(super) enum SyncOp {
    List {
        after: Option<String>,
    },
    Get {
        id: String,
    },
    #[serde(rename_all = "camelCase")]
    Put {
        id: String,
        markdown: String,
        base: Option<String>,
        updated_at: Option<i64>,
    },
    Delete {
        id: String,
        base: String,
    },
}

impl Memory {
    fn sync_row(&self, n: &Note) -> Value {
        let sorting = n.sorting.as_ref();
        json!({"id": n.id, "hash": hash(&n.markdown), "updatedAt": n.updated_at,
               "size": n.markdown.len(), "title": n.title,
               "kind": sorting.and_then(|s| s.get("kind")).cloned().unwrap_or(Value::Null),
               "tags": sorting.and_then(|s| s.get("tags")).cloned().unwrap_or(json!([]))})
    }

    fn sync_note(&self, n: &Note) -> Value {
        let mut v = self.sync_row(n);
        if n.markdown.len() > PHONE_NOTE_BYTES {
            v["tooLarge"] = json!(true);
        } else {
            v["markdown"] = json!(n.markdown);
        }
        v
    }

    fn find_note(&self, id: &str) -> std::result::Result<Option<Note>, BrainError> {
        match self.store.get_note(id) {
            Ok(n) => Ok(Some(n)),
            Err(BrainError::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(super) fn sync_notes(
        &self,
        op: SyncOp,
        now: i64,
    ) -> std::result::Result<Value, BrainError> {
        match op {
            SyncOp::List { after } => {
                let mut notes = self.store.list_notes()?;
                notes.sort_by(|a, b| a.id.cmp(&b.id));
                let rest: Vec<_> = notes
                    .iter()
                    .filter(|n| after.as_deref().is_none_or(|a| n.id.as_str() > a))
                    .collect();
                let page: Vec<Value> = rest
                    .iter()
                    .take(SYNC_PAGE)
                    .map(|n| self.sync_row(n))
                    .collect();
                let next = (rest.len() > SYNC_PAGE).then(|| rest[SYNC_PAGE - 1].id.clone());
                Ok(json!({"rows": page, "next": next}))
            }
            SyncOp::Get { id } => Ok(match self.find_note(&id)? {
                Some(n) => self.sync_note(&n),
                None => json!({"id": id, "missing": true}),
            }),
            SyncOp::Put {
                id,
                markdown,
                base,
                updated_at,
            } => {
                if markdown.len() > PHONE_NOTE_BYTES {
                    return Err(BrainError::Invalid(
                        "note is too large for the phone link".into(),
                    ));
                }
                let current = self.find_note(&id)?;
                let new = hash(&markdown);
                if let Some(c) = &current {
                    let have = hash(&c.markdown);
                    if have == new {
                        return Ok(json!({"saved": self.sync_row(c)}));
                    }
                    // A note the Mac deleted is not here: the phone's edit brings it back.
                    if base.as_deref() != Some(have.as_str()) {
                        return Ok(json!({"conflict": true, "note": self.sync_note(c)}));
                    }
                }
                if markdown.trim().is_empty() {
                    if current.is_some() {
                        self.store.delete_note(
                            &Commit::new(DEVICE, format!("phone-delete:{id}:{now}"), "blank"),
                            &id,
                        )?;
                    }
                    return Ok(json!({"deleted": true}));
                }
                // The phone's edit time orders the list, never later than now.
                let at = updated_at.filter(|t| *t > 0).map_or(now, |t| t.min(now));
                let note = self.store.save_note(&id, &markdown, at)?;
                self.settle_note(&id)?;
                Ok(json!({"saved": self.sync_row(&self.store.get_note(&note.id)?)}))
            }
            SyncOp::Delete { id, base } => {
                let Some(c) = self.find_note(&id)? else {
                    return Ok(json!({"deleted": true}));
                };
                if hash(&c.markdown) != base {
                    return Ok(json!({"conflict": true, "note": self.sync_note(&c)}));
                }
                self.store.delete_note(
                    &Commit::new(DEVICE, format!("phone-delete:{id}:{now}"), "delete"),
                    &id,
                )?;
                Ok(json!({"deleted": true}))
            }
        }
    }
}

pub(super) async fn sync(State(s): State<App>, Json(op): Json<SyncOp>) -> Response {
    let m = s.memory.clone();
    blocking(move || m.sync_notes(op, now_ms())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_brain::BrainStore;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn memory() -> Memory {
        Memory::with_store(
            BrainStore::open_in_memory().unwrap(),
            PathBuf::from("/nonexistent/memory-thread"),
        )
        .unwrap()
    }
    fn entity(m: &Memory, kind: EntityKind, name: &str) -> String {
        m.store
            .create_entity(&Commit::new("t", format!("e:{name}"), name), kind, name)
            .unwrap()
            .value
            .id
    }
    fn open_todos(m: &Memory) -> Vec<String> {
        m.index_json().unwrap()["promises"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["action"].as_str().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    #[test]
    fn notes_stay_scoped_to_one_owner_store() {
        let dir = std::env::temp_dir().join(format!("arca-notes-owner-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mine = Memory::open(&dir.join("mine.sqlite"), PathBuf::from("/nonexistent")).unwrap();
        let theirs =
            Memory::open(&dir.join("theirs.sqlite"), PathBuf::from("/nonexistent")).unwrap();
        mine.store.save_note("n1", "My saved reply", 1_000).unwrap();
        assert_eq!(
            theirs.store.list_notes().unwrap().len(),
            0,
            "a second local profile never sees another profile's notes"
        );
        assert_eq!(mine.store.list_notes().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_sorter_reply_is_read_leniently_and_bounded() {
        let x = parse_sorting(
            "Sure!\n```json\n{\"kind\":\"Follow-up\",\"title\":\"  Pilot   kickoff \",\"tags\":[\"#Pilot\",\"\",\"budget\",\"x\",\"y\"],\
             \"people\":[\"Hana Kim\"],\"todos\":[{\"action\":\"Send the estimate\",\"due\":\"2026-12-05\"},{\"action\":\"  \"}]}\n```",
        )
        .unwrap();
        assert_eq!(x.kind, "followup");
        assert_eq!(x.title, "Pilot kickoff");
        assert_eq!(x.tags, ["pilot", "budget", "x"]);
        assert_eq!(x.todos.len(), 1);
        assert_eq!(
            parse_sorting(r#"{"kind":"poem"}"#).unwrap().kind,
            "reference"
        );
        assert!(parse_sorting("no json here").is_none());
    }

    #[test]
    fn sorting_links_known_pages_files_todos_and_undo_takes_them_back() {
        let m = memory();
        let hana = entity(&m, EntityKind::Person, "Hana Kim");
        let pilot = entity(&m, EntityKind::Project, "Pilot");
        let note = m
            .store
            .save_note(
                "n1",
                "Pilot sync with Hana\n- send the estimate by friday",
                1_000,
            )
            .unwrap();
        let settled = m.settle_note("n1").unwrap();
        assert_eq!(settled["sorting"]["state"], "queued");
        assert_eq!(m.notes.pop().as_deref(), Some("n1"));
        let x = parse_sorting(&json!({"kind":"followup","title":"Pilot sync","people":["hana kim","Nobody Known"],
            "projects":["Pilot"],"todos":[{"action":"Send the estimate","due":"2026-12-05"},{"action":"Book a room","due":"friday"}]}).to_string()).unwrap();
        let sorting = m
            .apply_sorting("n1", &hash(&note.markdown), x, 2_000)
            .unwrap();
        assert_eq!(
            sorting["people"],
            json!([{"id": hana, "name": "Hana Kim"}]),
            "only pages that exist"
        );
        assert_eq!(sorting["projects"][0]["id"], pilot);
        assert_eq!(open_todos(&m), ["Book a room", "Send the estimate"]);
        let hana_page = m.entity_json(&hana).unwrap();
        assert_eq!(
            hana_page["events"][0]["noteId"], "n1",
            "the person page links back to the note"
        );
        assert_eq!(
            m.store.get_note("n1").unwrap().markdown,
            note.markdown,
            "the text is never rewritten"
        );
        assert_eq!(
            m.settle_note("n1").unwrap()["sorting"]["state"],
            "done",
            "the same text is not sorted twice"
        );
        assert!(m.notes.pop().is_none());

        let undone = m.undo_sorting("n1").unwrap();
        assert_eq!(undone["state"], "undone");
        assert!(open_todos(&m).is_empty());
        assert!(
            m.entity_json(&hana).unwrap()["events"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(m.undo_sorting("n1").is_err());
        assert_eq!(
            m.settle_note("n1").unwrap()["sorting"]["state"],
            "undone",
            "undo sticks until the text changes"
        );
    }

    #[test]
    fn a_second_pass_keeps_found_todos_and_drops_the_rest() {
        let m = memory();
        m.store.save_note("n1", "a", 1_000).unwrap();
        let pass = |todos: &[&str], at| {
            let x = parse_sorting(&json!({"kind":"todo","todos": todos.iter().map(|a| json!({"action": a})).collect::<Vec<_>>()}).to_string()).unwrap();
            m.apply_sorting("n1", "h", x, at).unwrap()
        };
        let first = pass(&["Call the bank", "Buy stamps"], 2_000);
        let second = pass(&["Call the bank"], 3_000);
        assert_eq!(
            first["todos"][0]["id"], second["todos"][0]["id"],
            "the same to-do keeps its identity"
        );
        assert_eq!(open_todos(&m), ["Call the bank"]);
        assert!(
            m.store
                .event_is_revoked(first["eventId"].as_str().unwrap())
                .unwrap()
        );
    }

    fn op(v: Value) -> SyncOp {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn phone_sync_creates_reads_and_refuses_stale_writes() {
        let m = memory();
        let put = |md: &str, base: Value| {
            m.sync_notes(
                op(json!({"op":"put","id":"p1","markdown":md,"base":base,"updatedAt":5_000})),
                9_000,
            )
            .unwrap()
        };
        let saved = put("# Groceries\n- [ ] milk", Value::Null);
        let h1 = saved["saved"]["hash"].as_str().unwrap().to_owned();
        assert_eq!(h1, hash("# Groceries\n- [ ] milk"));
        assert_eq!(saved["saved"]["updatedAt"], 5_000, "the phone's edit time");
        assert_eq!(m.store.get_note("p1").unwrap().title, "Groceries");
        assert_eq!(
            m.store.get_note("p1").unwrap().sorting.unwrap()["state"],
            "queued",
            "a phone note is queued for sorting like one typed on the Mac"
        );
        assert_eq!(
            put("# Groceries\n- [ ] milk", Value::Null)["saved"]["hash"],
            h1,
            "replaying the same text is fine"
        );

        // The Mac edits it; the phone's next write is still based on h1.
        m.store
            .save_note("p1", "# Groceries\n- [x] milk", 6_000)
            .unwrap();
        let stale = put("# Groceries\n- [ ] milk\n- [ ] eggs", json!(h1));
        assert_eq!(stale["conflict"], true);
        assert_eq!(
            stale["note"]["markdown"], "# Groceries\n- [x] milk",
            "the Mac's text comes back"
        );
        assert_eq!(
            m.store.get_note("p1").unwrap().markdown,
            "# Groceries\n- [x] milk",
            "nothing overwritten"
        );

        let current = stale["note"]["hash"].clone();
        assert!(put("# Groceries\n- [x] milk\n- [ ] eggs", current)["saved"].is_object());

        let list = m.sync_notes(op(json!({"op":"list"})), 9_000).unwrap();
        assert_eq!(list["rows"][0]["id"], "p1");
        assert_eq!(
            list["rows"][0]["hash"],
            hash("# Groceries\n- [x] milk\n- [ ] eggs")
        );
        assert!(list["next"].is_null());
        assert_eq!(
            m.sync_notes(op(json!({"op":"get","id":"nope"})), 9_000)
                .unwrap()["missing"],
            true
        );
    }

    #[test]
    fn phone_deletes_only_the_text_it_saw() {
        let m = memory();
        m.store.save_note("p1", "first", 1_000).unwrap();
        let stale = m
            .sync_notes(
                op(json!({"op":"delete","id":"p1","base":hash("older")})),
                2_000,
            )
            .unwrap();
        assert_eq!(stale["conflict"], true);
        assert!(
            m.store.get_note("p1").is_ok(),
            "a changed note survives a stale delete"
        );
        let gone = m
            .sync_notes(
                op(json!({"op":"delete","id":"p1","base":hash("first")})),
                2_000,
            )
            .unwrap();
        assert_eq!(gone["deleted"], true);
        assert!(m.store.get_note("p1").is_err());
        // An edit to a note the Mac deleted brings it back rather than losing the text.
        let back = m
            .sync_notes(op(json!({"op":"put","id":"p1","markdown":"edited on the phone","base":hash("first")})), 3_000)
            .unwrap();
        assert!(back["saved"].is_object());
    }

    #[test]
    fn phone_sync_pages_and_keeps_big_notes_on_the_mac() {
        let m = memory();
        for i in 0..(SYNC_PAGE + 5) {
            m.store.save_note(&format!("n{i:04}"), "x", 1_000).unwrap();
        }
        let first = m.sync_notes(op(json!({"op":"list"})), 2_000).unwrap();
        assert_eq!(first["rows"].as_array().unwrap().len(), SYNC_PAGE);
        let rest = m
            .sync_notes(op(json!({"op":"list","after":first["next"]})), 2_000)
            .unwrap();
        assert_eq!(rest["rows"].as_array().unwrap().len(), 5);
        assert!(rest["next"].is_null());

        let big = "a".repeat(PHONE_NOTE_BYTES + 1);
        m.store.save_note("big", &big, 1_000).unwrap();
        let got = m
            .sync_notes(op(json!({"op":"get","id":"big"})), 2_000)
            .unwrap();
        assert_eq!(got["tooLarge"], true);
        assert!(got.get("markdown").is_none());
        assert!(
            m.sync_notes(op(json!({"op":"put","id":"big2","markdown":big})), 2_000)
                .is_err()
        );
    }

    #[test]
    fn notes_are_found_by_memory_search_text() {
        let m = memory();
        m.store
            .save_note("n1", "온실 견적은 금요일까지", 1_000)
            .unwrap();
        m.settle_note("n1").unwrap();
        assert_eq!(m.store.search_notes("온실").unwrap(), ["n1"]);
    }

    #[tokio::test]
    async fn sorting_never_starts_while_a_foreground_run_is_streaming() {
        const POLL: Duration = Duration::from_millis(5);
        let queue = Arc::new(Queue::default());
        let streaming = Arc::new(AtomicBool::new(true));
        let sorted = Arc::new(AtomicUsize::new(0));
        let worker = {
            let (queue, streaming, sorted) = (queue.clone(), streaming.clone(), sorted.clone());
            tokio::spawn(async move {
                work(
                    &queue,
                    POLL,
                    || {
                        let busy = streaming.load(Ordering::SeqCst);
                        async move { busy }
                    },
                    |_| {
                        sorted.fetch_add(1, Ordering::SeqCst);
                        async {}
                    },
                )
                .await
            })
        };
        queue.push("n1");
        queue.push("n1");
        tokio::time::sleep(POLL * 40).await;
        assert_eq!(
            sorted.load(Ordering::SeqCst),
            0,
            "40 polls of streaming, no model call"
        );
        assert!(queue.has_work(), "the note waits in the queue");
        streaming.store(false, Ordering::SeqCst);
        tokio::time::sleep(POLL * 20).await;
        assert_eq!(
            sorted.load(Ordering::SeqCst),
            1,
            "sorted once the run ended, and only once"
        );
        streaming.store(true, Ordering::SeqCst);
        queue.push("n2");
        tokio::time::sleep(POLL * 20).await;
        assert_eq!(
            sorted.load(Ordering::SeqCst),
            1,
            "the next note waits for the next run too"
        );
        worker.abort();
    }

    #[tokio::test]
    async fn the_real_probe_sees_a_running_chat_in_the_engine_projection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("statev2.sqlite");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_threads(thread_id, deleted_at);
             CREATE TABLE orchestration_v2_projection_runs(thread_id, status);
             INSERT INTO orchestration_v2_projection_threads VALUES ('chat',NULL);
             INSERT INTO orchestration_v2_projection_runs VALUES ('chat','running');",
        )
        .unwrap();
        assert!(brain::active_chat(&path, None).unwrap());
        db.execute(
            "UPDATE orchestration_v2_projection_runs SET status='completed'",
            [],
        )
        .unwrap();
        assert!(!brain::active_chat(&path, None).unwrap());
    }
}
