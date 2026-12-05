//! Quick-add to-dos for the Actions screen. A to-do is a promise the owner owes, so it lives on
//! the same ledger as promises from meetings and shows up in `GET /v3/memory` `promises[]`.
//! The ledger needs two different parties, so the beneficiary is Arca (the keeper of the list),
//! which the memory index already hides from the people pages. A to-do's source event is a
//! `user`-channel event, which is how the screen tells it apart from a meeting promise.
use super::brain::{Memory, brain_err, commit, hash, local_timezone, now_ms};
use super::*;
use arca_brain::{
    BrainError, Citation, DueSpec, EventChannel, EventTrust, NewEvent, NewPromise, NewSearchDoc,
    Promise, PromiseState, PromiseStatus, SourceSpan,
};

const MAX_ACTION: usize = 300;
const MAX_SNOOZE_MS: i64 = 366 * 24 * 60 * 60 * 1000;

pub(super) enum Refusal {
    NotFound,
    /// Arca's own asks close from the chat checklist, not from here.
    Arca,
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
}

/// The body of `POST /v3/brain/promises/{id}/state`, checked against `now`.
pub(super) fn state_action(
    body: &Value,
    now: i64,
) -> std::result::Result<StateAction, &'static str> {
    match body["action"].as_str() {
        Some("done") => Ok(StateAction::Done),
        Some("wake") => Ok(StateAction::Wake),
        Some("snooze") => match body["until"].as_i64() {
            Some(until) if until > now && until <= now + MAX_SNOOZE_MS => {
                Ok(StateAction::Snooze(until))
            }
            _ => Err("until must be a time in the future, at most 366 days away"),
        },
        _ => Err("unknown action"),
    }
}

impl Memory {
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

    /// Done, snooze or wake one promise, for the owner's to-dos and meeting promises.
    pub(super) fn set_todo_state(
        &self,
        id: &str,
        action: &StateAction,
    ) -> std::result::Result<Value, Refusal> {
        let p = self
            .store
            .list_promises(None)?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(Refusal::NotFound)?;
        if p.promisor_id == self.arca {
            return Err(Refusal::Arca);
        }
        if matches!(p.status, PromiseStatus::Done | PromiseStatus::Broken) {
            return Err(Refusal::Closed);
        }
        let step = |op: &str, next: PromiseState| -> std::result::Result<Promise, Refusal> {
            let key = format!("todo-{op}\u{1f}{id}\u{1f}{}", p.seq);
            Ok(self
                .store
                .set_promise_state(&commit("todo-state", &key), id, p.seq, next)?
                .value)
        };
        let next = match action {
            StateAction::Done => {
                let text = "Marked done by you";
                let key = format!("todo-done\u{1f}{id}");
                let event = self
                    .store
                    .record_event(
                        &commit("event", &key),
                        NewEvent {
                            channel: EventChannel::User,
                            source_account: "desktop".into(),
                            source_object: id.into(),
                            source_revision: "done".into(),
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
}
