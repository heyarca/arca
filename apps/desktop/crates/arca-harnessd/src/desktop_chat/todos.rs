//! To-dos the owner types. A to-do is a promise the owner owes, so it lives on
//! the same ledger as promises from meetings and shows up in `GET /v3/memory` `promises[]`.
//! The ledger needs two different parties, so the beneficiary is Arca (the keeper of the list),
//! which the memory index already hides from the people pages. A to-do's source event is a
//! `user`-channel event, which is how it is told apart from a meeting promise.
use super::brain::{Memory, brain_err, commit, hash, local_timezone, now_ms};
use super::*;
use arca_brain::{
    BrainError, Citation, DueSpec, Event, EventChannel, EventTrust, NewEvent, NewPromise,
    NewSearchDoc, Promise, PromiseState, PromiseStatus, SourceSpan,
};

const MAX_ACTION: usize = 300;
const MAX_SNOOZE_MS: i64 = 366 * 24 * 60 * 60 * 1000;

pub(super) enum Refusal {
    NotFound,
    /// Arca's own asks close from the chat checklist, not from here.
    Arca,
    /// Only a to-do the owner typed can be discarded or reopened.
    NotTodo,
    Closed,
    Changed,
    Store(BrainError),
}
impl From<BrainError> for Refusal {
    fn from(e: BrainError) -> Self {
        match e {
            BrainError::VersionConflict { .. } => Self::Changed,
            BrainError::InvalidTransition(_) => Self::Closed,
            e => Self::Store(e),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Todo {
    command_id: String,
    action: String,
    due: Option<String>,
}

/// The body of `POST /v3/brain/promises`, checked.
pub(super) fn todo_input(body: &Value) -> std::result::Result<Todo, &'static str> {
    let command_id = body["commandId"].as_str().unwrap_or_default();
    if command_id.is_empty()
        || command_id.len() > 64
        || !command_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("commandId must be 1 to 64 letters, digits, - or _");
    }
    let action = body["action"].as_str().unwrap_or_default().trim();
    if action.is_empty()
        || action.chars().count() > MAX_ACTION
        || action.chars().any(char::is_control)
    {
        return Err("action must be 1 to 300 characters without control characters");
    }
    let due = match &body["dueLocalDate"] {
        Value::Null => None,
        Value::String(d) if d.len() == 10 && d.parse::<jiff::civil::Date>().is_ok() => {
            Some(d.clone())
        }
        _ => return Err("dueLocalDate must be a real date as YYYY-MM-DD or null"),
    };
    Ok(Todo {
        command_id: command_id.into(),
        action: action.into(),
        due,
    })
}

#[derive(Debug, PartialEq)]
pub(super) enum StateAction {
    Done,
    Snooze(i64),
    Wake,
    Discard,
    Reopen,
}

/// The body of `POST /v3/brain/promises/{id}/state`, checked against `now`.
pub(super) fn state_action(
    body: &Value,
    now: i64,
) -> std::result::Result<StateAction, &'static str> {
    match body["action"].as_str() {
        Some("done") => Ok(StateAction::Done),
        Some("wake") => Ok(StateAction::Wake),
        Some("discard") => Ok(StateAction::Discard),
        Some("reopen") => Ok(StateAction::Reopen),
        Some("snooze") => match body["until"].as_i64() {
            Some(until) if until > now && until <= now + MAX_SNOOZE_MS => {
                Ok(StateAction::Snooze(until))
            }
            _ => Err("until must be a time in the future, at most 366 days away"),
        },
        _ => Err("unknown action"),
    }
}

/// The source event of a to-do the owner typed: a `user`-channel event on
/// the "todo" segment recorded by this desktop. Note sorting writes its
/// to-dos on the "ask-note-sort" segment, chat turns land on the "t3"
/// channel, and meetings on theirs, so those promises never match.
pub(super) fn is_todo_event(e: &Event) -> bool {
    e.channel == EventChannel::User && e.segment_key == "todo" && e.source_account == "desktop"
}

impl Memory {
    /// True when the promise is a to-do the owner typed: the owner
    /// owes the keeper of the list and cites the quick-add event. Only these
    /// can be discarded or reopened.
    fn is_manual_todo(&self, p: &Promise) -> bool {
        p.promisor_id == self.owner
            && p.beneficiary_id == self.arca
            && self
                .store
                .get_event(&p.source_event_id)
                .map(|e| is_todo_event(&e))
                .unwrap_or(false)
    }

    /// Add one to-do. The same `commandId` always returns the first promise it made.
    pub(super) fn add_todo(&self, t: &Todo) -> std::result::Result<Value, BrainError> {
        let key = format!("todo\u{1f}{}", t.command_id);
        let event = self
            .store
            .record_event(
                &commit("event", &key),
                NewEvent {
                    channel: EventChannel::User,
                    source_account: "desktop".into(),
                    source_object: t.command_id.clone(),
                    source_revision: "1".into(),
                    segment_key: "todo".into(),
                    thread_key: None,
                    occurred_at: now_ms(),
                    trust: EventTrust::Direct,
                    source_ref: json!({"title": t.action.chars().take(80).collect::<String>()}),
                    content_hash: hash(&t.action),
                },
            )?
            .value
            .id;
        self.store.add_search_doc(
            &commit("doc", &key),
            NewSearchDoc {
                event_id: event.clone(),
                span_key: "body".into(),
                normalized_text: t.action.clone(),
            },
        )?;
        let promise = self.store.add_promise(
            &commit("todo", &key),
            NewPromise {
                commitment_key: hash(&key),
                promisor_id: self.owner.clone(),
                beneficiary_id: self.arca.clone(),
                action: t.action.clone(),
                source_event_id: event,
                source_span: SourceSpan::Text {
                    start_byte: 0,
                    end_byte: t.action.len() as i64,
                },
                due: t.due.as_ref().map(|date| DueSpec::LocalDate {
                    date: date.clone(),
                    timezone: local_timezone(),
                }),
            },
            None,
        )?;
        Ok(self.promise_json(&promise.value))
    }

    /// Done, snooze, wake, discard or reopen one promise, for the owner's
    /// to-dos and meeting promises. Discarding and reopening are for to-dos
    /// the owner typed; every other promise keeps them unavailable.
    pub(super) fn set_todo_state(
        &self,
        id: &str,
        action: &StateAction,
    ) -> std::result::Result<Value, Refusal> {
        self.change_state(id, action, None)
    }

    pub(super) fn answer_promise(
        &self,
        command: &str,
        id: &str,
        action: &StateAction,
    ) -> std::result::Result<(), Refusal> {
        if command.is_empty() || matches!(action, StateAction::Wake | StateAction::Reopen) {
            return Err(Refusal::NotTodo);
        }
        let receipt = commit("promise-answer", command);
        if self.store.review_answer_replayed(&receipt)? {
            return Ok(());
        }
        self.change_state(id, action, Some(&receipt)).map(|_| ())
    }

    fn change_state(
        &self,
        id: &str,
        action: &StateAction,
        answer: Option<&arca_brain::Commit>,
    ) -> std::result::Result<Value, Refusal> {
        let (p, _) = self
            .store
            .promise_deadline_heads(&[id])?
            .pop()
            .ok_or(Refusal::NotFound)?;
        if p.promisor_id == self.arca {
            return Err(Refusal::Arca);
        }
        // Discard and reopen are only for to-dos the owner typed here.
        // Reopen targets a done promise, so it is checked before the closed
        // gate below; the store refuses reopening anything but a done row.
        if answer.is_none()
            && matches!(action, StateAction::Discard | StateAction::Reopen)
            && !self.is_manual_todo(&p)
        {
            return Err(Refusal::NotTodo);
        }
        if !matches!(action, StateAction::Reopen)
            && matches!(
                p.status,
                PromiseStatus::Done | PromiseStatus::Broken | PromiseStatus::Discarded
            )
        {
            return Err(Refusal::Closed);
        }
        let step = |op: &str, next: PromiseState| -> std::result::Result<Promise, Refusal> {
            let key = format!("todo-{op}\u{1f}{id}\u{1f}{}", p.seq);
            if let Some(receipt) = answer {
                return Ok(self
                    .store
                    .answer_promise(receipt, id, p.seq, Some(next))?
                    .value);
            }
            Ok(self
                .store
                .set_promise_state(&commit("todo-state", &key), id, p.seq, next)?
                .value)
        };
        let scoped = |op: &str| -> std::result::Result<Promise, Refusal> {
            let key = format!("todo-{op}\u{1f}{id}\u{1f}{}", p.seq);
            let outcome = match action {
                StateAction::Reopen => {
                    self.store
                        .reopen_promise(&commit("todo-state", &key), id, p.seq)
                }
                _ => self
                    .store
                    .discard_promise(&commit("todo-state", &key), id, p.seq),
            }
            .map_err(Refusal::from)?;
            Ok(outcome.value)
        };
        let next = match action {
            StateAction::Done => {
                let text = "Marked done by you";
                // The seq keeps a second completion, after a reopen, its own event.
                let key = format!("todo-done\u{1f}{id}\u{1f}{}", p.seq);
                let event = self
                    .store
                    .record_event(
                        &commit("event", &key),
                        NewEvent {
                            channel: EventChannel::User,
                            source_account: "desktop".into(),
                            source_object: id.into(),
                            source_revision: format!("done-{}", p.seq),
                            // "ask-" segments are the ledger's own bookkeeping, hidden from the days feed.
                            segment_key: "ask-todo-done".into(),
                            thread_key: None,
                            occurred_at: now_ms(),
                            trust: EventTrust::Derived,
                            source_ref: json!({"promiseId": id}),
                            content_hash: hash(text),
                        },
                    )?
                    .value
                    .id;
                self.store.add_search_doc(
                    &commit("doc", &key),
                    NewSearchDoc {
                        event_id: event.clone(),
                        span_key: "body".into(),
                        normalized_text: text.into(),
                    },
                )?;
                step(
                    "done",
                    PromiseState::Done {
                        evidence: Citation {
                            event_id: event,
                            span: SourceSpan::Record,
                        },
                    },
                )?
            }
            StateAction::Snooze(until) => step("snooze", PromiseState::Snoozed { until: *until })?,
            StateAction::Wake if p.status == PromiseStatus::Open => p.clone(),
            StateAction::Wake => step("wake", PromiseState::Open)?,
            StateAction::Discard => match answer {
                Some(receipt) => self.store.answer_promise(receipt, id, p.seq, None)?.value,
                None => scoped("discard")?,
            },
            StateAction::Reopen => scoped("reopen")?,
        };
        Ok(self.promise_json(&next))
    }
}

fn bad(m: &'static str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"code":"badRequest","message":m})),
    )
        .into_response()
}

fn refuse(r: Refusal) -> Response {
    let (status, code, message) = match r {
        Refusal::NotFound => (StatusCode::NOT_FOUND, "notFound", "no such promise"),
        Refusal::Arca => (
            StatusCode::CONFLICT,
            "conflict",
            "Arca's own asks are closed from the chat checklist",
        ),
        Refusal::NotTodo => (
            StatusCode::CONFLICT,
            "conflict",
            "only a to-do you typed can be discarded or reopened",
        ),
        Refusal::Closed => (
            StatusCode::CONFLICT,
            "conflict",
            "this promise is already closed",
        ),
        Refusal::Changed => (
            StatusCode::CONFLICT,
            "conflict",
            "this promise changed meanwhile, try again",
        ),
        Refusal::Store(e) => return brain_err(e).into_response(),
    };
    (status, Json(json!({"code": code, "message": message}))).into_response()
}

pub(super) async fn add(State(s): State<App>, Json(body): Json<Value>) -> Response {
    let todo = match todo_input(&body) {
        Ok(t) => t,
        Err(m) => return bad(m),
    };
    let memory = s.memory.clone();
    match tokio::task::spawn_blocking(move || memory.add_todo(&todo)).await {
        Ok(Ok(promise)) => Json(json!({"promise": promise})).into_response(),
        Ok(Err(e)) => brain_err(e).into_response(),
        Err(_) => Failure("memory store failed").into_response(),
    }
}

pub(super) async fn set_state(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let action = match state_action(&body, now_ms()) {
        Ok(a) => a,
        Err(m) => return bad(m),
    };
    let memory = s.memory.clone();
    match tokio::task::spawn_blocking(move || memory.set_todo_state(&id, &action)).await {
        Ok(Ok(promise)) => Json(json!({"promise": promise})).into_response(),
        Ok(Err(r)) => refuse(r),
        Err(_) => Failure("memory store failed").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_brain::BrainStore;

    fn memory() -> Memory {
        Memory::with_store(
            BrainStore::open_in_memory().unwrap(),
            PathBuf::from("/nonexistent/memory-thread"),
        )
        .unwrap()
    }
    fn todo(command: &str, action: &str, due: Option<&str>) -> Todo {
        todo_input(&json!({"commandId": command, "action": action, "dueLocalDate": due})).unwrap()
    }
    fn indexed(m: &Memory) -> Vec<Value> {
        m.index_json().unwrap()["promises"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn quick_add_shows_in_the_index_and_a_repeated_command_never_duplicates() {
        let m = memory();
        let first = m
            .add_todo(&todo("c1", "  Call the bank  ", Some("2026-12-05")))
            .unwrap();
        let again = m
            .add_todo(&todo("c1", "Call the bank", Some("2026-12-05")))
            .unwrap();
        assert_eq!(first["id"], again["id"]);
        let rows = indexed(&m);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["id"], first["id"]);
        assert_eq!(row["action"], "Call the bank");
        assert_eq!(row["status"], "open");
        assert_eq!(row["dueLocalDate"], "2026-12-05");
        assert_eq!(row["dueTimezone"], local_timezone());
        assert_eq!(row["promisorId"], m.index_json().unwrap()["ownerId"]);
        assert_eq!(row["source"]["channel"], "user");
        assert_eq!(row["source"]["quote"], "Call the bank");
        m.add_todo(&todo("c2", "Water the plants", None)).unwrap();
        let rows = indexed(&m);
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .any(|r| r["dueLocalDate"].is_null() && r["action"] == "Water the plants")
        );
    }

    #[test]
    fn the_body_is_checked_at_the_boundary() {
        let ok = json!({"commandId":"a_B-1","action":"x","dueLocalDate":null});
        assert_eq!(
            todo_input(&ok).unwrap(),
            Todo {
                command_id: "a_B-1".into(),
                action: "x".into(),
                due: None
            }
        );
        assert!(
            todo_input(&json!({"commandId":"a","action":"x"})).is_ok(),
            "a missing date is no date"
        );
        let long = "x".repeat(301);
        let edge = "x".repeat(300);
        for action in ["", "   ", "two\nlines", "tab\there", long.as_str()] {
            assert!(
                todo_input(&json!({"commandId":"a","action":action})).is_err(),
                "{action:?}"
            );
        }
        assert!(todo_input(&json!({"commandId":"a","action":edge})).is_ok());
        assert!(todo_input(&json!({"commandId":"a"})).is_err());
        for date in [
            "2026-02-30",
            "2026-13-01",
            "26-1-1",
            "2026-1-01",
            "tomorrow",
            "",
        ] {
            assert!(
                todo_input(&json!({"commandId":"a","action":"x","dueLocalDate":date})).is_err(),
                "{date:?}"
            );
        }
        assert!(todo_input(&json!({"commandId":"a","action":"x","dueLocalDate":5})).is_err());
        assert!(
            todo_input(&json!({"commandId":"a","action":"x","dueLocalDate":"2028-02-29"})).is_ok()
        );
        let long_id = "a".repeat(65);
        for id in ["", "a b", "a/b", "../x", "한글", long_id.as_str()] {
            assert!(
                todo_input(&json!({"commandId":id,"action":"x"})).is_err(),
                "{id:?}"
            );
        }
        assert!(todo_input(&json!({"commandId":"a".repeat(64),"action":"x"})).is_ok());
    }

    #[test]
    fn done_closes_with_evidence_and_a_second_done_is_refused() {
        let m = memory();
        let id = m.add_todo(&todo("c1", "Call the bank", None)).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let done = m.set_todo_state(&id, &StateAction::Done).ok().unwrap();
        assert_eq!(done["status"], "done");
        assert!(
            indexed(&m).is_empty(),
            "a closed promise leaves the open index"
        );
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Done),
            Err(Refusal::Closed)
        ));
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Wake),
            Err(Refusal::Closed)
        ));
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Snooze(now_ms() + 1000)),
            Err(Refusal::Closed)
        ));
        let evidence = m.store.list_promises(None).unwrap()[0]
            .evidence_event_id
            .clone()
            .unwrap();
        assert_eq!(
            m.store.event_text(&evidence).unwrap().as_deref(),
            Some("Marked done by you")
        );
        assert!(matches!(
            m.set_todo_state("nope", &StateAction::Done),
            Err(Refusal::NotFound)
        ));
    }

    #[test]
    fn snooze_then_wake_round_trips_and_the_index_carries_snooze_until() {
        let m = memory();
        let id = m.add_todo(&todo("c1", "Call the bank", None)).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let until = now_ms() + 86_400_000;
        let snoozed = m
            .set_todo_state(&id, &StateAction::Snooze(until))
            .ok()
            .unwrap();
        assert_eq!(snoozed["status"], "snoozed");
        assert_eq!(snoozed["snoozeUntil"], until);
        let rows = indexed(&m);
        assert_eq!(
            (rows[0]["status"].as_str(), rows[0]["snoozeUntil"].as_i64()),
            (Some("snoozed"), Some(until))
        );
        let later = until + 1000;
        assert_eq!(
            m.set_todo_state(&id, &StateAction::Snooze(later))
                .ok()
                .unwrap()["snoozeUntil"],
            later
        );
        let woke = m.set_todo_state(&id, &StateAction::Wake).ok().unwrap();
        assert_eq!(woke["status"], "open");
        assert!(woke["snoozeUntil"].is_null());
        assert_eq!(
            m.set_todo_state(&id, &StateAction::Wake).ok().unwrap()["status"],
            "open",
            "waking an open promise is a no-op"
        );
        assert_eq!(indexed(&m).len(), 1);
    }

    #[test]
    fn the_state_body_bounds_the_snooze() {
        let now = 1_000_000_000_000;
        assert_eq!(
            state_action(&json!({"action":"done"}), now),
            Ok(StateAction::Done)
        );
        assert_eq!(
            state_action(&json!({"action":"wake","until":null}), now),
            Ok(StateAction::Wake)
        );
        assert_eq!(
            state_action(&json!({"action":"snooze","until":now + 1}), now),
            Ok(StateAction::Snooze(now + 1))
        );
        assert!(state_action(&json!({"action":"snooze","until":now + MAX_SNOOZE_MS}), now).is_ok());
        for body in [
            json!({"action":"snooze"}),
            json!({"action":"snooze","until":null}),
            json!({"action":"snooze","until":now}),
            json!({"action":"snooze","until":now + MAX_SNOOZE_MS + 1}),
            json!({"action":"snooze","until":"soon"}),
            json!({"action":"drop"}),
            json!({}),
        ] {
            assert!(state_action(&body, now).is_err(), "{body}");
        }
    }

    #[test]
    fn arca_owned_asks_are_refused_here() {
        let m = memory();
        let asks = super::super::asks::parse_asks(
            r#"{"asks":[{"action":"Create a.txt","quote":"a.txt"}]}"#,
        );
        let ids = m.record_asks("t1", "m1", "create a.txt", asks).unwrap();
        assert!(matches!(
            m.set_todo_state(&ids[0], &StateAction::Done),
            Err(Refusal::Arca)
        ));
        assert!(matches!(
            m.set_todo_state(&ids[0], &StateAction::Snooze(now_ms() + 1000)),
            Err(Refusal::Arca)
        ));
        assert!(
            indexed(&m).is_empty(),
            "asks stay out of the people's promises"
        );
    }

    #[test]
    fn a_todo_stays_out_of_the_people_pages() {
        let m = memory();
        m.add_todo(&todo("c1", "Call the bank", None)).unwrap();
        assert!(
            m.index_json().unwrap()["entries"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    /// A promise that did not come from the quick-add: `channel` and
    /// `segment` decide what its source event pretends to be.
    fn foreign_promise(m: &Memory, channel: EventChannel, segment: &str, account: &str) -> String {
        let chan = channel.as_str();
        let hana = m
            .store
            .create_entity(
                &commit("entity", "hana"),
                arca_brain::EntityKind::Person,
                "Hana",
            )
            .unwrap()
            .value
            .id;
        let event = m
            .store
            .record_event(
                &commit("event", &format!("{chan}{segment}{account}")),
                NewEvent {
                    channel,
                    source_account: account.into(),
                    source_object: "obj".into(),
                    source_revision: "1".into(),
                    segment_key: segment.into(),
                    thread_key: None,
                    occurred_at: now_ms(),
                    trust: EventTrust::Direct,
                    source_ref: json!({"title": "Somewhere else"}),
                    content_hash: hash("word"),
                },
            )
            .unwrap()
            .value
            .id;
        m.store
            .add_promise(
                &commit("promise", &format!("{chan}{segment}{account}-p")),
                NewPromise {
                    commitment_key: hash(&format!("key-{chan}")),
                    promisor_id: m.owner.clone(),
                    beneficiary_id: hana,
                    action: "Send the proposal".into(),
                    source_event_id: event,
                    source_span: SourceSpan::Record,
                    due: None,
                },
                None,
            )
            .unwrap()
            .value
            .id
    }

    /// The owner owing the keeper with the wrong source shape (a promise
    /// that looks like a to-do but was not typed).
    fn lookalike_promise(
        m: &Memory,
        channel: EventChannel,
        segment: &str,
        account: &str,
    ) -> String {
        let chan = channel.as_str();
        let event = m
            .store
            .record_event(
                &commit("event", &format!("look{chan}{segment}{account}")),
                NewEvent {
                    channel,
                    source_account: account.into(),
                    source_object: "obj".into(),
                    source_revision: "1".into(),
                    segment_key: segment.into(),
                    thread_key: None,
                    occurred_at: now_ms(),
                    trust: EventTrust::Direct,
                    source_ref: json!({"title": "Not the quick-add"}),
                    content_hash: hash("word"),
                },
            )
            .unwrap()
            .value
            .id;
        m.store
            .add_promise(
                &commit("promise", &format!("look{chan}{segment}{account}-p")),
                NewPromise {
                    commitment_key: hash(&format!("look-key-{chan}")),
                    promisor_id: m.owner.clone(),
                    beneficiary_id: m.arca.clone(),
                    action: "Pretend to-do".into(),
                    source_event_id: event,
                    source_span: SourceSpan::Record,
                    due: None,
                },
                None,
            )
            .unwrap()
            .value
            .id
    }

    fn status_of(m: &Memory, id: &str) -> String {
        m.store
            .list_promises(None)
            .unwrap()
            .into_iter()
            .find(|p| p.id == id)
            .unwrap()
            .status
            .as_str()
            .to_owned()
    }

    fn history_of(m: &Memory, id: &str) -> Vec<String> {
        m.store
            .promise_history(id)
            .unwrap()
            .iter()
            .map(|h| h.status.as_str().to_owned())
            .collect()
    }

    #[test]
    fn discard_takes_a_typed_todo_off_the_list_without_a_verdict() {
        let m = memory();
        let id = m
            .add_todo(&todo("c1", "Call the bank", Some("2026-12-05")))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let row = m.set_todo_state(&id, &StateAction::Discard).ok().unwrap();
        assert_eq!(row["status"], "discarded");
        assert_eq!(row["dueLocalDate"], "2026-12-05", "the due day stays");
        assert_eq!(row["snoozeUntil"], Value::Null);
        assert!(indexed(&m).is_empty(), "the discarded row leaves the list");
        let stored = m.store.list_promises(None).unwrap().remove(0);
        assert_eq!(stored.status, PromiseStatus::Discarded);
        assert!(
            stored.evidence_event_id.is_none(),
            "no done or broken evidence"
        );
        // Nothing about it moves again: no nudge state, no verdict.
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Done),
            Err(Refusal::Closed)
        ));
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Snooze(now_ms() + 1000)),
            Err(Refusal::Closed)
        ));
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Wake),
            Err(Refusal::Closed)
        ));
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Discard),
            Err(Refusal::Closed)
        ));
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Reopen),
            Err(Refusal::Closed)
        ));
    }

    #[test]
    fn reopen_restores_a_done_todo_with_its_id_due_and_history() {
        let m = memory();
        let id = m
            .add_todo(&todo("c1", "Call the bank", Some("2026-12-05")))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        m.set_todo_state(&id, &StateAction::Done).ok().unwrap();
        let row = m.set_todo_state(&id, &StateAction::Reopen).ok().unwrap();
        assert_eq!(row["id"], id, "the same promise, not a copy");
        assert_eq!(row["status"], "open");
        assert_eq!(row["dueLocalDate"], "2026-12-05");
        assert_eq!(row["dueTimezone"], local_timezone());
        assert_eq!(indexed(&m).len(), 1, "the row is back on the list");
        assert_eq!(history_of(&m, &id), ["open", "done", "open"]);
        // Reopening twice, or discarding a done row, is refused.
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Reopen),
            Err(Refusal::Closed)
        ));
        // Completing again records its own evidence, not the first one's.
        let first_evidence = m.store.list_promises(None).unwrap()[0]
            .evidence_event_id
            .clone();
        assert!(first_evidence.is_none(), "reopened row carries no evidence");
        m.set_todo_state(&id, &StateAction::Done).ok().unwrap();
        let again = m.store.list_promises(None).unwrap().remove(0);
        assert_eq!(again.status, PromiseStatus::Done);
        assert_eq!(history_of(&m, &id), ["open", "done", "open", "done"]);
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Discard),
            Err(Refusal::Closed)
        ));
    }

    #[test]
    fn discard_and_reopen_only_touch_todos_the_owner_typed() {
        let m = memory();
        // Meeting promise by the owner.
        let meeting = foreign_promise(&m, EventChannel::Meeting, "transcript", "desktop");
        assert!(matches!(
            m.set_todo_state(&meeting, &StateAction::Discard),
            Err(Refusal::NotTodo)
        ));
        // A lookalike: owner owes the keeper but the event is a chat turn.
        let chat = lookalike_promise(&m, EventChannel::T3, "turn", "desktop-chat");
        assert!(matches!(
            m.set_todo_state(&chat, &StateAction::Discard),
            Err(Refusal::NotTodo)
        ));
        // The same shape with a "todo" segment from another account.
        let phone = lookalike_promise(&m, EventChannel::User, "todo", "phone");
        assert!(matches!(
            m.set_todo_state(&phone, &StateAction::Discard),
            Err(Refusal::NotTodo)
        ));
        // A note-derived to-do: beneficiary is the keeper, segment is not "todo".
        let asks = super::super::asks::parse_asks(
            r#"{"asks":[{"action":"Create a.txt","quote":"a.txt"}]}"#,
        );
        m.record_asks("t1", "m1", "create a.txt", asks).unwrap();
        // Meeting promises and lookalikes also never reopen once done.
        let meeting_row = m.store.list_promises(None).unwrap().remove(0);
        assert_eq!(meeting_row.id, meeting);
        let seq = meeting_row.seq;
        let done = m
            .store
            .set_promise_state(
                &commit(
                    "done-meeting",
                    &format!("todo-state\u{1f}{meeting}\u{1f}{seq}"),
                ),
                &meeting,
                seq,
                PromiseState::Done {
                    evidence: Citation {
                        event_id: foreign_promise_event(&m),
                        span: SourceSpan::Record,
                    },
                },
            )
            .unwrap()
            .value;
        assert_eq!(done.status, PromiseStatus::Done);
        assert!(matches!(
            m.set_todo_state(&meeting, &StateAction::Reopen),
            Err(Refusal::NotTodo)
        ));
        assert!(matches!(
            m.set_todo_state(&chat, &StateAction::Reopen),
            Err(Refusal::NotTodo)
        ));
        assert!(matches!(
            m.set_todo_state(&phone, &StateAction::Reopen),
            Err(Refusal::NotTodo)
        ));
    }

    fn foreign_promise_event(m: &Memory) -> String {
        m.store
            .record_event(
                &commit("event", "evidence-for-meeting"),
                NewEvent {
                    channel: EventChannel::User,
                    source_account: "desktop".into(),
                    source_object: "evidence".into(),
                    source_revision: "1".into(),
                    segment_key: "note".into(),
                    thread_key: None,
                    occurred_at: now_ms(),
                    trust: EventTrust::Derived,
                    source_ref: json!({"title": "Done"}),
                    content_hash: hash("done"),
                },
            )
            .unwrap()
            .value
            .id
    }

    #[test]
    fn a_note_sorting_todo_is_not_a_typed_todo() {
        let m = memory();
        m.store
            .save_note("n1", "- send the estimate", 1_000)
            .unwrap();
        let x = super::super::notes::parse_sorting(
            r#"{"kind":"todo","todos":[{"action":"Send the estimate"}]}"#,
        )
        .unwrap();
        let sorting = m.apply_sorting("n1", &hash("note"), x, 2_000).unwrap();
        let id = sorting["todos"][0]["id"].as_str().unwrap().to_owned();
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Discard),
            Err(Refusal::NotTodo)
        ));
        m.set_todo_state(&id, &StateAction::Done).ok().unwrap();
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Reopen),
            Err(Refusal::NotTodo)
        ));
        assert_eq!(status_of(&m, &id), "done");
    }

    #[test]
    fn reopening_survives_a_cold_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("brain.sqlite3");
        let id = {
            let m = super::super::brain::Memory::open(&path, dir.path().join("thread")).unwrap();
            let id = m
                .add_todo(&todo("c1", "Call the bank", Some("2026-12-05")))
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned();
            m.set_todo_state(&id, &StateAction::Done).ok().unwrap();
            id
        };
        let m = super::super::brain::Memory::open(&path, dir.path().join("thread")).unwrap();
        let row = m.set_todo_state(&id, &StateAction::Reopen).ok().unwrap();
        assert_eq!(row["id"], id);
        assert_eq!(row["status"], "open");
        assert_eq!(row["dueLocalDate"], "2026-12-05");
        assert_eq!(history_of(&m, &id), ["open", "done", "open"]);
        assert_eq!(indexed(&m).len(), 1);
    }

    #[test]
    fn discarding_a_done_todo_is_refused_so_settled_promises_stay_terminal() {
        let m = memory();
        let id = m.add_todo(&todo("c1", "Call the bank", None)).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        m.set_todo_state(&id, &StateAction::Done).ok().unwrap();
        assert!(matches!(
            m.set_todo_state(&id, &StateAction::Discard),
            Err(Refusal::Closed)
        ));
        // An Arca ask is refused before the gate as before.
        let asks = super::super::asks::parse_asks(
            r#"{"asks":[{"action":"Create a.txt","quote":"a.txt"}]}"#,
        );
        let ids = m.record_asks("t1", "m1", "create a.txt", asks).unwrap();
        assert!(matches!(
            m.set_todo_state(&ids[0], &StateAction::Discard),
            Err(Refusal::Arca)
        ));
        assert!(matches!(
            m.set_todo_state(&ids[0], &StateAction::Reopen),
            Err(Refusal::Arca)
        ));
    }

    #[test]
    fn the_state_body_accepts_discard_and_reopen() {
        let now = 1_000_000_000_000;
        assert_eq!(
            state_action(&json!({"action":"discard"}), now),
            Ok(StateAction::Discard)
        );
        assert_eq!(
            state_action(&json!({"action":"reopen"}), now),
            Ok(StateAction::Reopen)
        );
    }

    #[test]
    fn phone_and_chat_answers_share_evidence_and_replay_after_a_review() {
        for kind in ["meeting", "chat", "todo"] {
            for (action, expected) in [
                (StateAction::Done, "done"),
                (StateAction::Discard, "discarded"),
                (StateAction::Snooze(now_ms() + 100_000), "snoozed"),
            ] {
                let m = memory();
                let id = match kind {
                    "meeting" => {
                        foreign_promise(&m, EventChannel::Recording, "transcript", "local")
                    }
                    "chat" => foreign_promise(&m, EventChannel::T3, "turn", "desktop-chat"),
                    _ => m.add_todo(&todo("t", "Call", None)).unwrap()["id"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                };
                m.store
                    .open_review(&commit("review", &id), "promise_owner", &id, "unclear")
                    .unwrap();
                m.answer_promise("one", &id, &action).ok().unwrap();
                assert_eq!(status_of(&m, &id), expected);
                assert!(m.store.review_resolved("promise_owner", &id).unwrap());
                let before = m.store.current_seq().unwrap();
                m.answer_promise("one", &id, &action).ok().unwrap();
                assert!(matches!(
                    m.answer_promise("two", "unknown", &action),
                    Err(Refusal::NotFound)
                ));
                if expected != "snoozed" {
                    assert!(matches!(
                        m.answer_promise("two", &id, &StateAction::Done),
                        Err(Refusal::Closed)
                    ));
                }
                assert_eq!(before, m.store.current_seq().unwrap());
                let head = m.store.list_promises(None).unwrap().pop().unwrap();
                if expected == "done" {
                    assert_eq!(
                        m.store
                            .event_text(&head.evidence_event_id.unwrap())
                            .unwrap()
                            .unwrap(),
                        "Marked done by you"
                    );
                }
            }
        }
        let m = memory();
        let asks = super::super::asks::parse_asks(
            r#"{"asks":[{"action":"Create a.txt","quote":"a.txt"}]}"#,
        );
        let ids = m.record_asks("t1", "m1", "create a.txt", asks).unwrap();
        assert!(matches!(
            m.answer_promise("no", &ids[0], &StateAction::Done),
            Err(Refusal::Arca)
        ));
    }
}
