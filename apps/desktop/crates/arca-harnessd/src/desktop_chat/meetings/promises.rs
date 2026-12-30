//! Owner corrections to a meeting promise's deadline, stored in the Brain ledger.
//!
//! The ledger row stays the one editable due date: a correction keeps the promise id,
//! its parties and its transcript citation, and the note keeps the originally
//! extracted date as provenance. Calendar events, transcripts and closed promises are
//! never touched.
use super::super::idle::FromPhone;
use super::*;
use actions::{local_only, meeting};
use arca_brain::{BrainError, DueSpec};
use axum::Extension;
use notes::date_ok;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct DueEdit {
    receipt: String,
    /// `null` explicitly removes the deadline.
    #[serde(default)]
    due: Option<String>,
    expected_seq: i64,
    /// One user action; a retry of the same edit is the same commit.
    edit_id: String,
}

/// The ledger head of one receipted promise, as the meeting detail shows it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PromiseHead {
    #[serde(skip)]
    pub(super) promisor: String,
    #[serde(skip)]
    pub(super) span: arca_brain::SourceSpan,
    pub seq: i64,
    pub status: String,
    pub due_at: Option<i64>,
    pub due_local_date: Option<String>,
    pub due_timezone: Option<String>,
    #[serde(skip)]
    pub(super) had_deadline: bool,
}

impl PromiseHead {
    pub fn new(p: &arca_brain::Promise) -> Self {
        Self {
            promisor: p.promisor_id.clone(),
            span: p.source_span.clone(),
            seq: p.seq,
            status: p.status.as_str().to_owned(),
            due_at: p.due_at,
            due_local_date: p.due_local_date.clone(),
            due_timezone: p.due_timezone.clone(),
            had_deadline: p.due_at.is_some() || p.due_local_date.is_some(),
        }
    }
}

fn brain_failure(error: BrainError) -> Failure {
    match error {
        BrainError::VersionConflict { .. } => {
            Failure("the promise changed; reopen the meeting and try again")
        }
        BrainError::InvalidTransition(_) => Failure("a closed promise keeps its deadline"),
        BrainError::NotFound(_) => Failure("this promise is not in the saved Memory"),
        _ => Failure("could not save the corrected due date"),
    }
}

pub(super) type Heads = std::collections::BTreeMap<String, PromiseHead>;

pub(super) fn heads_for<'a>(
    s: &Meetings,
    receipts: impl IntoIterator<Item = &'a str>,
) -> Result<Heads> {
    let receipts: Vec<_> = receipts.into_iter().collect();
    if receipts.is_empty() {
        return Ok(Heads::new());
    }
    Ok(s.brain()
        .promise_deadline_heads(&receipts)
        .map_err(|_| Failure("could not read promise states"))?
        .into_iter()
        .map(|(p, had_deadline)| {
            let mut head = PromiseHead::new(&p);
            head.had_deadline = had_deadline;
            (p.id, head)
        })
        .collect())
}

/// The ledger heads of this meeting's receipted promises, by receipt id.
pub(super) fn heads(s: &Meetings, m: &Meeting) -> Result<Heads> {
    heads_for(s, receipts(m))
}

/// The ledger promises of this meeting: from its notes, or filed from the phone's list.
pub(super) fn receipts(m: &Meeting) -> impl Iterator<Item = &str> {
    let native = m.notes.iter().flat_map(|n| &n.promises);
    let filed = m.relay.iter().filter_map(|r| r.filed.as_ref());
    native.filter_map(|p| p.receipt.as_deref()).chain(
        filed
            .flat_map(|f| f.values())
            .map(|item| item.receipt.as_str()),
    )
}

/// The rendered note combines the local extraction, replica edits and ledger.
pub(super) fn effective_notes(s: &Meetings, m: &Meeting) -> Result<Option<Notes>> {
    let heads = heads(s, m)?;
    Ok(m.notes.clone().map(|mut notes| {
        notes.promises = sync::effective_actions(m, &heads);
        ownership::name_answers(s, &heads, &mut notes.promises);
        for promise in &mut notes.promises {
            promise.proposed_owner = None;
            promise.voice_promisor = None;
            promise.voice_name = None;
        }
        notes
    }))
}

pub(super) async fn edit_due(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<FromPhone>>,
    Json(input): Json<DueEdit>,
) -> Result<Json<PromiseHead>> {
    local_only(phone)?;
    let _guard = s.worker.lock().await;
    let m = meeting(&s, id)?;
    if !receipts(&m).any(|receipt| receipt == input.receipt) {
        return Err(Failure("this promise does not belong to this meeting"));
    }
    let due = match input.due.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(date) if date_ok(date) => Some(DueSpec::LocalDate {
            date: date.to_owned(),
            timezone: if m.choice.timezone.is_empty() {
                "UTC".into()
            } else {
                m.choice.timezone.clone()
            },
        }),
        Some(_) => return Err(Failure("a due date must be a YYYY-MM-DD calendar date")),
    };
    if input.edit_id.trim().is_empty() || input.edit_id.len() > 128 {
        return Err(Failure("a correction needs its own edit identifier"));
    }
    let commit = notes::commit(
        &format!(
            "{id}/promise-due/{}/{}",
            input.receipt,
            input.edit_id.trim()
        ),
        &serde_json::to_string(&due).map_err(|_| Failure("invalid due date"))?,
    );
    let outcome = s
        .brain()
        .set_promise_due(&commit, &input.receipt, input.expected_seq, due)
        .map_err(brain_failure)?;
    Ok(Json(PromiseHead::new(&outcome.value)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_chat::meetings::tests::{fixture, service_with};
    use axum::extract::Path as AxumPath;
    use tempfile::tempdir;

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    fn receipted(s: &MeetingsApp) -> Meeting {
        let mut m = fixture(s);
        m.phase = Phase::Complete;
        notes::persist(s, &mut m).unwrap();
        s.save(&m).unwrap();
        m
    }

    fn edit(receipt: &str, due: Option<&str>, seq: i64) -> Json<DueEdit> {
        Json(DueEdit {
            receipt: receipt.into(),
            due: due.map(str::to_owned),
            expected_seq: seq,
            edit_id: Uuid::new_v4().to_string(),
        })
    }

    fn ledger_row(s: &MeetingsApp, receipt: &str) -> arca_brain::Promise {
        s.brain()
            .list_promises(None)
            .unwrap()
            .into_iter()
            .find(|p| p.id == receipt)
            .unwrap()
    }

    #[tokio::test]
    async fn qa_diagram_and_copied_notes_use_the_corrected_or_cleared_due_date() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let prompts = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = prompts.clone();
        s.set_model_call(move |prompt| {
            seen.lock().unwrap().push(prompt);
            Ok(json!({"kind":"owes","title":"Who owes what","nodes":[
                {"id":"mina","label":"Mina"},{"id":"alex","label":"Alex"}],"edges":[]})
            .to_string())
        });
        let m = receipted(&s);
        let receipt = m.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap();
        let seq = ledger_row(&s, &receipt).seq;
        let Json(_) = edit_due(
            State(s.clone()),
            AxumPath(m.id),
            None,
            edit(&receipt, Some("2026-12-18"), seq),
        )
        .await
        .unwrap();
        let question = serde_json::from_value(
            json!({"id": Uuid::new_v4(), "after": null, "question": "When is it due?"}),
        )
        .unwrap();
        let Json(_) = actions::ask(State(s.clone()), AxumPath(m.id), None, Json(question))
            .await
            .unwrap();
        diagram::ensure(&s, &m, false);
        while diagram::cached(&s, m.id).1 {
            tokio::task::yield_now().await;
        }
        let sent = prompts.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        for prompt in &sent {
            assert!(prompt.contains("2026-12-18"), "{prompt}");
            assert!(!prompt.contains("2026-12-04"), "{prompt}");
        }
        let Json(text) = recording_tools::text(State(s.clone()), AxumPath(m.id), None)
            .await
            .unwrap();
        assert_eq!(text["notes"]["promises"][0]["due"], "2026-12-18");
        let Json(_) = edit_due(
            State(s.clone()),
            AxumPath(m.id),
            None,
            edit(&receipt, None, ledger_row(&s, &receipt).seq),
        )
        .await
        .unwrap();
        let Json(text) = recording_tools::text(State(s.clone()), AxumPath(m.id), None)
            .await
            .unwrap();
        assert!(text["notes"]["promises"][0]["due"].is_null());
    }

    #[tokio::test]
    async fn a_correction_updates_the_ledger_and_keeps_the_note_extraction() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let m = receipted(&s);
        let receipt = m.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap();
        let before_map = heads(&s, &m).unwrap();
        let before = before_map.get(&receipt).unwrap().clone();
        assert_eq!(before.status, "open");
        assert_eq!(before.due_local_date.as_deref(), Some("2026-12-04"));
        let Json(corrected) = edit_due(
            State(s.clone()),
            AxumPath(m.id),
            None,
            edit(&receipt, Some("2026-12-18"), before.seq),
        )
        .await
        .unwrap();
        assert_eq!(corrected.due_local_date.as_deref(), Some("2026-12-18"));
        assert_eq!(corrected.status, "open");
        assert!(corrected.seq > before.seq);
        // The note keeps the originally extracted date; the ledger is effective.
        let reopened = s.get(m.id).unwrap();
        assert_eq!(
            reopened.notes.as_ref().unwrap().promises[0].due.as_deref(),
            Some("2026-12-04")
        );
        let head_map = heads(&s, &reopened).unwrap();
        let head = head_map.get(&receipt).unwrap().clone();
        assert_eq!(head.due_local_date.as_deref(), Some("2026-12-18"));
        // Clearing removes the deadline from the ledger only.
        let Json(cleared) = edit_due(
            State(s.clone()),
            AxumPath(m.id),
            None,
            edit(&receipt, None, corrected.seq),
        )
        .await
        .unwrap();
        assert_eq!(cleared.due_local_date, None);
        assert_eq!(cleared.due_at, None);
        let ledger = ledger_row(&s, &receipt);
        assert_eq!(ledger.due_local_date, None);
        assert_eq!(ledger.due_at, None);
        // Parties and the transcript citation are untouched.
        assert_eq!(
            ledger.source_span,
            arca_brain::SourceSpan::Audio {
                start_ms: 1200,
                end_ms: 4300
            }
        );
    }

    #[tokio::test]
    async fn a_stale_or_malformed_or_foreign_edit_is_refused() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let m = receipted(&s);
        let receipt = m.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap();
        let head_map = heads(&s, &m).unwrap();
        let head = head_map.get(&receipt).unwrap().clone();
        // A stale view never overwrites.
        assert!(
            edit_due(
                State(s.clone()),
                AxumPath(m.id),
                None,
                edit(&receipt, Some("2026-12-20"), head.seq + 5),
            )
            .await
            .is_err()
        );
        // No invented hour or partial date: only a calendar date is accepted.
        assert!(
            edit_due(
                State(s.clone()),
                AxumPath(m.id),
                None,
                edit(&receipt, Some("next Friday"), head.seq),
            )
            .await
            .is_err()
        );
        assert!(
            edit_due(
                State(s.clone()),
                AxumPath(m.id),
                None,
                edit(&receipt, Some("2026-12-20T15:00:00Z"), head.seq),
            )
            .await
            .is_err()
        );
        // A promise from another meeting is not editable through this meeting.
        let other = receipted(&s);
        let other_receipt = other.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap();
        assert!(
            edit_due(
                State(s.clone()),
                AxumPath(m.id),
                None,
                edit(&other_receipt, Some("2026-12-20"), head.seq),
            )
            .await
            .is_err()
        );
        assert_eq!(
            ledger_row(&s, &receipt).due_local_date.as_deref(),
            Some("2026-12-04")
        );
    }

    #[tokio::test]
    async fn a_closed_promise_keeps_its_deadline() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let m = receipted(&s);
        let receipt = m.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap();
        let head_map = heads(&s, &m).unwrap();
        let head = head_map.get(&receipt).unwrap().clone();
        let event = s
            .brain()
            .record_event(
                &notes::commit(&format!("{}/verdict", m.id), "verdict"),
                arca_brain::NewEvent {
                    channel: arca_brain::EventChannel::Recording,
                    source_account: "local".into(),
                    source_object: m.id.to_string(),
                    source_revision: "v".into(),
                    segment_key: "transcript".into(),
                    thread_key: None,
                    occurred_at: now(),
                    trust: arca_brain::EventTrust::Direct,
                    source_ref: json!({"meetingId": m.id.to_string()}),
                    content_hash: "v".into(),
                },
            )
            .unwrap()
            .value;
        s.brain()
            .set_promise_state(
                &notes::commit(&format!("{}/done", m.id), "done"),
                &receipt,
                head.seq,
                arca_brain::PromiseState::Done {
                    evidence: arca_brain::Citation {
                        event_id: event.id.clone(),
                        span: arca_brain::SourceSpan::Audio {
                            start_ms: 1200,
                            end_ms: 4300,
                        },
                    },
                },
            )
            .unwrap();
        let closed_map = heads(&s, &m).unwrap();
        let closed = closed_map.get(&receipt).unwrap().clone();
        assert_eq!(closed.status, "done");
        assert!(
            edit_due(
                State(s.clone()),
                AxumPath(m.id),
                None,
                edit(&receipt, Some("2026-12-20"), closed.seq),
            )
            .await
            .is_err()
        );
        assert_eq!(
            ledger_row(&s, &receipt).due_local_date.as_deref(),
            Some("2026-12-04")
        );
    }
}
