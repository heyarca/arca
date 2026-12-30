//! The bidirectional promise ledger and its state machine, exactly as the
//! memory engine defines it: promises carry a caller commitment key and a
//! cited source span; every state transition is a new `promise_history` row
//! written through a commit receipt with an optimistic-concurrency
//! `expected_seq`; `done` and `broken` require evidence. The
//! `current_promises` view projects each promise's head state. The desktop's
//! to-dos add two scoped writes: `discard_promise` retires an open promise
//! without a verdict, and `reopen_promise` takes back a premature `done`.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{
    Citation, Commit, DueSpec, NewEvent, NewPromise, NewSearchDoc, Promise, PromiseHistoryRow,
    PromiseState, PromiseStatus, SourceSpan, WriteOutcome, derived_id,
};
use crate::person_views::MEMBERS;
use crate::store::{BrainStore, TxContext, bad_stored};

pub(crate) const PROMISE_COLUMNS: &str = "id, commitment_key, promisor_id, beneficiary_id, \
     action, source_event_id, source_span, seq, status, due_at, due_local_date, due_timezone, \
     snooze_until, evidence_event_id";

const HISTORY_COLUMNS: &str = "promise_id, seq, status, due_at, due_local_date, due_timezone, \
     snooze_until, evidence_event_id";

pub(crate) fn promise_from_row(row: &rusqlite::Row<'_>) -> Result<Promise, rusqlite::Error> {
    let status_text: String = row.get("status")?;
    let span_text: String = row.get("source_span")?;
    Ok(Promise {
        id: row.get("id")?,
        commitment_key: row.get("commitment_key")?,
        promisor_id: row.get("promisor_id")?,
        beneficiary_id: row.get("beneficiary_id")?,
        action: row.get("action")?,
        source_event_id: row.get("source_event_id")?,
        source_span: serde_json::from_str(&span_text).map_err(|error| bad_stored(6, error))?,
        seq: row.get("seq")?,
        status: PromiseStatus::from_db(&status_text).map_err(|error| bad_stored(8, error))?,
        due_at: row.get("due_at")?,
        due_local_date: row.get("due_local_date")?,
        due_timezone: row.get("due_timezone")?,
        snooze_until: row.get("snooze_until")?,
        evidence_event_id: row.get("evidence_event_id")?,
    })
}

fn history_from_row(row: &rusqlite::Row<'_>) -> Result<PromiseHistoryRow, rusqlite::Error> {
    let status_text: String = row.get("status")?;
    Ok(PromiseHistoryRow {
        promise_id: row.get("promise_id")?,
        seq: row.get("seq")?,
        status: PromiseStatus::from_db(&status_text).map_err(|error| bad_stored(2, error))?,
        due_at: row.get("due_at")?,
        due_local_date: row.get("due_local_date")?,
        due_timezone: row.get("due_timezone")?,
        snooze_until: row.get("snooze_until")?,
        evidence_event_id: row.get("evidence_event_id")?,
    })
}

pub(crate) fn fetch_promise_tx(
    tx: &Transaction<'_>,
    promise_id: &str,
) -> Result<Option<Promise>, BrainError> {
    let statement = format!("SELECT {PROMISE_COLUMNS} FROM page_promises WHERE id = ?1");
    tx.query_row(&statement, params![promise_id], promise_from_row)
        .optional()
        .map_err(BrainError::from)
}

pub(crate) fn list_promises_tx(
    tx: &Transaction<'_>,
    entity_id: Option<&str>,
) -> Result<Vec<Promise>, BrainError> {
    let order = "ORDER BY CASE status WHEN 'open' THEN 0 WHEN 'snoozed' THEN 1 ELSE 2 END, \
                 (due_at IS NULL), due_at, seq, id";
    let rows = match entity_id {
        Some(entity_id) => {
            let statement = format!(
                "SELECT {PROMISE_COLUMNS} FROM page_promises \
                 WHERE original_promisor IN {MEMBERS} OR original_beneficiary IN {MEMBERS} {order}"
            );
            tx.prepare(&statement)
                .map_err(BrainError::from)?
                .query_map(params![entity_id], promise_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?
        }
        None => {
            let table = crate::person_views::promise_table(crate::person_views::has_joins(tx)?);
            let statement = format!("SELECT {PROMISE_COLUMNS} FROM {table} {order}");
            tx.prepare(&statement)
                .map_err(BrainError::from)?
                .query_map([], promise_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?
        }
    };
    Ok(rows)
}

/// Write one history row carrying the full state. Due fields are carried
/// forward from the previous head row; `next` decides status, snooze, and
/// evidence. `due_override` replaces the due fields when a deadline edit
/// travels with the transition.
#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_history_row_tx(
    tx: &Transaction<'_>,
    promise_id: &str,
    seq: i64,
    status: PromiseStatus,
    previous: Option<&Promise>,
    due_override: Option<&DueSpec>,
    snooze_until: Option<i64>,
    evidence_event_id: Option<&str>,
) -> Result<(), BrainError> {
    let (due_at, due_local_date, due_timezone) = match due_override {
        Some(DueSpec::At(at)) => (Some(*at), None, Some("UTC".to_string())),
        Some(DueSpec::LocalDate { date, timezone }) => {
            (None, Some(date.clone()), Some(timezone.clone()))
        }
        None => match previous {
            Some(promise) => (
                promise.due_at,
                promise.due_local_date.clone(),
                promise.due_timezone.clone(),
            ),
            None => (None, None, None),
        },
    };
    tx.execute(
        "INSERT INTO promise_history (promise_id, seq, status, due_at, due_local_date, \
         due_timezone, snooze_until, evidence_event_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            promise_id,
            seq,
            status.as_str(),
            due_at,
            due_local_date,
            due_timezone,
            snooze_until,
            evidence_event_id
        ],
    )
    .map_err(BrainError::from)?;
    Ok(())
}

/// The history write a boundary `PromiseState` produces: the status it sets
/// plus the snooze and evidence it carries.
fn row_write(next: &PromiseState) -> (PromiseStatus, Option<i64>, Option<&str>) {
    match next {
        PromiseState::Open => (PromiseStatus::Open, None, None),
        PromiseState::Snoozed { until } => (PromiseStatus::Snoozed, Some(*until), None),
        PromiseState::Done { evidence } => {
            (PromiseStatus::Done, None, Some(evidence.event_id.as_str()))
        }
        PromiseState::Broken { evidence } => (
            PromiseStatus::Broken,
            None,
            Some(evidence.event_id.as_str()),
        ),
    }
}

fn validate_due_spec(spec: &DueSpec) -> Result<(), BrainError> {
    match spec {
        DueSpec::At(at) => {
            if *at <= 0 {
                return Err(BrainError::Invalid(
                    "due_at must be a positive epoch time".to_string(),
                ));
            }
        }
        DueSpec::LocalDate { date, timezone } => {
            if date.trim().is_empty() || timezone.trim().is_empty() {
                return Err(BrainError::Invalid(
                    "due_local_date and due_timezone must not be empty".to_string(),
                ));
            }
        }
    }
    Ok(())
}

/// The state carried by one history row, reconstructed for transition checks.
/// Only open and snoozed rows reach this: every caller refuses the closed
/// statuses before reading a boundary state.
fn state_of(row: &Promise) -> PromiseState {
    match row.status {
        PromiseStatus::Open => PromiseState::Open,
        PromiseStatus::Snoozed => PromiseState::Snoozed {
            until: row.snooze_until.unwrap_or(0),
        },
        PromiseStatus::Done => PromiseState::Done {
            evidence: Citation {
                event_id: row.evidence_event_id.clone().unwrap_or_default(),
                span: SourceSpan::Record,
            },
        },
        PromiseStatus::Broken => PromiseState::Broken {
            evidence: Citation {
                event_id: row.evidence_event_id.clone().unwrap_or_default(),
                span: SourceSpan::Record,
            },
        },
        // Unreachable through the callers above; a discarded row is refused
        // before any boundary state is read.
        PromiseStatus::Discarded => PromiseState::Open,
    }
}

impl BrainStore {
    /// Open a promise on the ledger with its first history row (`open`, or
    /// `snoozed` when `snooze_until` is set). The same `commitment_key`
    /// deduplicates re-extractions of the same promise; replaying the same
    /// commit returns the promise the first execution created.
    pub fn add_promise(
        &self,
        commit: &Commit,
        mut input: NewPromise,
        snooze_until: Option<i64>,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        if input.commitment_key.trim().is_empty() {
            return Err(BrainError::Invalid(
                "commitment_key must not be empty".to_string(),
            ));
        }
        if input.promisor_id.trim().is_empty() || input.beneficiary_id.trim().is_empty() {
            return Err(BrainError::Invalid(
                "a promise needs a promisor and a beneficiary".to_string(),
            ));
        }
        if input.promisor_id == input.beneficiary_id {
            return Err(BrainError::Invalid(
                "a promise cannot have the same promisor and beneficiary".to_string(),
            ));
        }
        if input.action.trim().is_empty() {
            return Err(BrainError::Invalid(
                "promise action must not be empty".to_string(),
            ));
        }
        if let Some(due) = &input.due {
            validate_due_spec(due)?;
        }
        if let Some(until) = snooze_until
            && until <= 0
        {
            return Err(BrainError::Invalid(
                "snooze_until must be a positive epoch time".to_string(),
            ));
        }
        let promise_id = derived_id(
            "promise",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        let source_span_json = serde_json::to_string(&input.source_span)?;
        self.with_tx(|tx, context| {
            input.promisor_id = crate::entities::resolve_redirect_tx(tx, &input.promisor_id)?;
            input.beneficiary_id = crate::entities::resolve_redirect_tx(tx, &input.beneficiary_id)?;
            if fetch_entity_tx(tx, &input.promisor_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "entity {}",
                    input.promisor_id
                )));
            }
            if fetch_entity_tx(tx, &input.beneficiary_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "entity {}",
                    input.beneficiary_id
                )));
            }
            if fetch_event_tx(tx, &input.source_event_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "event {}",
                    input.source_event_id
                )));
            }
            // Same commitment re-extracted under a new command: same promise.
            let existing: Option<String> = tx
                .query_row(
                    "SELECT id FROM promises WHERE commitment_key = ?1",
                    params![input.commitment_key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(BrainError::from)?;
            if let Some(id) = existing {
                let promise = fetch_promise_tx(tx, &id)?
                    .ok_or_else(|| BrainError::Internal("promise row is missing".to_string()))?;
                return Ok(WriteOutcome::existing(promise));
            }
            if input.promisor_id == input.beneficiary_id {
                return Err(BrainError::Invalid(
                    "a promise cannot have the same promisor and beneficiary".into(),
                ));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match fetch_promise_tx(tx, &promise_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its promise is missing",
                        commit.command_id
                    ))),
                };
            }
            tx.execute(
                "INSERT INTO promises (id, commitment_key, promisor_id, beneficiary_id, action, \
                 source_event_id, source_span) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    promise_id,
                    input.commitment_key,
                    input.promisor_id,
                    input.beneficiary_id,
                    input.action.trim(),
                    input.source_event_id,
                    source_span_json
                ],
            )
            .map_err(BrainError::from)?;
            let next = match snooze_until {
                Some(until) => PromiseState::Snoozed { until },
                None => PromiseState::Open,
            };
            let (status, snooze, evidence) = row_write(&next);
            insert_history_row_tx(
                tx,
                &promise_id,
                receipt.seq,
                status,
                None,
                input.due.as_ref(),
                snooze,
                evidence,
            )?;
            context.touch(&input.promisor_id);
            context.touch(&input.beneficiary_id);
            let stored = fetch_promise_tx(tx, &promise_id)?
                .ok_or_else(|| BrainError::Internal("inserted promise is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Record the next state of a promise as a new history row. `expected_seq`
    /// is the head sequence the caller's view is based on; a stale view gets
    /// [`BrainError::VersionConflict`] carrying both sequences. `done` and
    /// `broken` are verdicts and end the lifecycle; every verdict needs its
    /// evidence event, enforced by the schema and checked here. A verdict
    /// head and a discarded head take no further state here; the scoped
    /// writes are [`reopen_promise`](BrainStore::reopen_promise) and
    /// [`discard_promise`](BrainStore::discard_promise).
    pub fn set_promise_state(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
        next: PromiseState,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.transition(commit, promise_id, expected_seq, false, |_, _| {
            Ok(Some(next))
        })
    }

    /// An explicit answer also settles the ownership question in the same transaction.
    /// None retires the promise without a verdict.
    pub fn answer_promise(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
        next: Option<PromiseState>,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.transition(commit, promise_id, expected_seq, true, |_, _| Ok(next))
    }

    /// Complete a promise and file its evidence as a single ledger write.
    pub fn complete_promise(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
        answer: bool,
        evidence: (NewEvent, String),
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.transition(commit, promise_id, expected_seq, answer, |tx, context| {
            let (input, text) = evidence;
            let event_commit = Commit {
                command_id: format!("{}/completion-event", commit.command_id),
                ..commit.clone()
            };
            let event_id = self
                .record_event_tx(tx, context, &event_commit, input)?
                .value
                .id;
            let doc_commit = Commit {
                command_id: format!("{}/completion-doc", commit.command_id),
                ..commit.clone()
            };
            self.add_search_doc_tx(
                tx,
                context,
                &doc_commit,
                NewSearchDoc {
                    event_id: event_id.clone(),
                    span_key: "body".into(),
                    normalized_text: text,
                },
            )?;
            Ok(Some(PromiseState::Done {
                evidence: Citation {
                    event_id,
                    span: SourceSpan::Record,
                },
            }))
        })
    }

    fn transition(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
        answer: bool,
        next: impl FnOnce(&Transaction<'_>, &mut TxContext) -> Result<Option<PromiseState>, BrainError>,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.with_tx(|tx, context| {
            let current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            if current.seq != expected_seq {
                return Err(BrainError::VersionConflict {
                    expected_seq,
                    current_seq: current.seq,
                });
            }
            if matches!(
                current.status,
                PromiseStatus::Done | PromiseStatus::Broken | PromiseStatus::Discarded
            ) {
                return Err(BrainError::InvalidTransition(format!(
                    "promise is already {}",
                    current.status.as_str()
                )));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(WriteOutcome::existing(current));
            }
            let next = next(tx, context)?;
            if let Some(PromiseState::Snoozed { until }) = &next
                && *until <= 0
            {
                return Err(BrainError::Invalid("snooze_until must be a positive epoch time".into()));
            }
            if let Some(PromiseState::Done { evidence } | PromiseState::Broken { evidence }) = &next
                && evidence.event_id.trim().is_empty()
            {
                return Err(BrainError::Invalid("a done or broken verdict requires an evidence event".into()));
            }
            let (status, snooze, evidence) = next.as_ref().map(row_write).unwrap_or((PromiseStatus::Discarded, None, None));
            if let Some(PromiseState::Done { evidence } | PromiseState::Broken { evidence }) = &next
                && fetch_event_tx(tx, &evidence.event_id)?.is_none()
            {
                return Err(BrainError::NotFound(format!("event {}", evidence.event_id)));
            }
            insert_history_row_tx(
                tx,
                promise_id,
                receipt.seq,
                status,
                Some(&current),
                None,
                snooze,
                evidence,
            )?;
            if answer {
                tx.execute("UPDATE review_candidates SET resolved_seq = ?1 WHERE target_id = ?2 AND kind = 'promise_owner' AND resolved_seq IS NULL", params![receipt.seq, promise_id])?;
            }
            context.touch(&current.promisor_id);
            context.touch(&current.beneficiary_id);
            let stored = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::Internal("updated promise is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Reopen a promise closed by a premature `done`: a new `open` history
    /// row under `expected_seq` that carries the due fields forward, so the
    /// promise keeps its identity and deadline. `broken` keeps its verdict,
    /// and a replay of the same commit returns the row it created.
    pub fn reopen_promise(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.with_tx(|tx, context| {
            let current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            if current.seq != expected_seq {
                return Err(BrainError::VersionConflict {
                    expected_seq,
                    current_seq: current.seq,
                });
            }
            if current.status != PromiseStatus::Done {
                return Err(BrainError::InvalidTransition(format!(
                    "only a done promise can be reopened, not {}",
                    current.status.as_str()
                )));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match fetch_promise_tx(tx, promise_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its promise is missing",
                        commit.command_id
                    ))),
                };
            }
            insert_history_row_tx(
                tx,
                promise_id,
                receipt.seq,
                PromiseStatus::Open,
                Some(&current),
                None,
                None,
                None,
            )?;
            context.touch(&current.promisor_id);
            context.touch(&current.beneficiary_id);
            let stored = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::Internal("updated promise is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Retire an open promise without a verdict: a new `discarded` history
    /// row under `expected_seq`, with the due fields carried forward and
    /// nothing recorded as done or broken. A settled promise keeps its
    /// verdict, and a discarded promise stays retired.
    pub fn discard_promise(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.transition(commit, promise_id, expected_seq, false, |_, _| Ok(None))
    }

    /// Correct what an open or snoozed promise says. The wording is no state, so
    /// the promise keeps its id, deadline, history and head sequence.
    pub fn correct_promise_action(
        &self,
        commit: &Commit,
        promise_id: &str,
        action: &str,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        let action = action.trim();
        if action.is_empty() {
            return Err(BrainError::Invalid(
                "promise action must not be empty".to_string(),
            ));
        }
        self.with_tx(|tx, context| {
            let current = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            if !matches!(current.status, PromiseStatus::Open | PromiseStatus::Snoozed) {
                return Err(BrainError::InvalidTransition(
                    "a closed promise keeps its wording".to_string(),
                ));
            }
            if current.action == action {
                return Ok(WriteOutcome::existing(current));
            }
            if self.record_commit_tx(tx, context, commit)?.replayed {
                return Ok(WriteOutcome::existing(current));
            }
            tx.execute(
                "UPDATE promises SET action = ?2 WHERE id = ?1",
                params![promise_id, action],
            )?;
            context.touch(&current.promisor_id);
            context.touch(&current.beneficiary_id);
            Ok(WriteOutcome::fresh(Promise {
                action: action.to_owned(),
                ..current
            }))
        })
    }

    /// Edit a promise's deadline. Due fields live on the history row, so the
    /// edit is a transition that keeps the status and writes the new due
    /// fields, again under `expected_seq`. `None` explicitly removes the
    /// deadline; unlike state transitions it never carries the old one forward.
    pub fn set_promise_due(
        &self,
        commit: &Commit,
        promise_id: &str,
        expected_seq: i64,
        due: Option<DueSpec>,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        self.set_promises_due(vec![(commit, promise_id, expected_seq, due)])?
            .pop()
            .ok_or_else(|| BrainError::Internal("missing deadline outcome".to_string()))
    }

    /// Apply several optimistic deadline edits together. A stale or closed row aborts
    /// the entire batch; no new promises or state transitions are made.
    pub fn set_promises_due(
        &self,
        edits: Vec<(&Commit, &str, i64, Option<DueSpec>)>,
    ) -> Result<Vec<WriteOutcome<Promise>>, BrainError> {
        for (_, _, _, due) in &edits {
            if let Some(due) = due {
                validate_due_spec(due)?;
            }
        }
        self.with_tx(|tx, context| {
            let mut outcomes = Vec::with_capacity(edits.len());
            for (commit, promise_id, expected_seq, due) in edits {
                let current = fetch_promise_tx(tx, promise_id)?
                    .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
                if current.seq != expected_seq {
                    return Err(BrainError::VersionConflict {
                        expected_seq,
                        current_seq: current.seq,
                    });
                }
                if matches!(
                    current.status,
                    PromiseStatus::Done | PromiseStatus::Broken | PromiseStatus::Discarded
                ) {
                    return Err(BrainError::InvalidTransition(
                        "a closed promise keeps its deadline".to_string(),
                    ));
                }
                let receipt = self.record_commit_tx(tx, context, commit)?;
                if receipt.replayed {
                    outcomes.push(WriteOutcome::existing(current));
                    continue;
                }
                let status = current.status;
                let next = state_of(&current);
                let (snooze, evidence) = match &next {
                    PromiseState::Snoozed { until } => (Some(*until), None),
                    PromiseState::Done { evidence } | PromiseState::Broken { evidence } => {
                        (None, Some(evidence.event_id.as_str()))
                    }
                    PromiseState::Open => (None, None),
                };
                // `Some` replaces the deadline; `None` clears it. Neither carries
                // the previous fields forward the way state transitions do.
                let previous = due.as_ref().map(|_| &current);
                insert_history_row_tx(
                    tx,
                    promise_id,
                    receipt.seq,
                    status,
                    previous,
                    due.as_ref(),
                    snooze,
                    evidence,
                )?;
                context.touch(&current.promisor_id);
                context.touch(&current.beneficiary_id);
                let stored = fetch_promise_tx(tx, promise_id)?.ok_or_else(|| {
                    BrainError::Internal("updated promise is missing".to_string())
                })?;
                outcomes.push(WriteOutcome::fresh(stored));
            }
            Ok(outcomes)
        })
    }

    /// Commit times of the current promise_history rows, keyed by their sequence.
    pub fn promise_change_times(&self) -> Result<std::collections::HashMap<i64, i64>, BrainError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT DISTINCT c.seq, c.recorded_at FROM current_promises p
             JOIN commits c ON c.seq = p.seq WHERE p.status IN ('open', 'snoozed')",
        )?;
        Ok(stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    /// Every recorded transition of one promise, oldest first.
    pub fn promise_history(&self, promise_id: &str) -> Result<Vec<PromiseHistoryRow>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {HISTORY_COLUMNS} FROM promise_history
                     WHERE promise_id = ?1 ORDER BY seq"
                ))
                .map_err(BrainError::from)?
                .query_map(params![promise_id], history_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            Ok(rows)
        })
    }

    /// The ledger: every promise's current state when `entity_id` is `None`,
    /// otherwise the promises where the entity is promisor or beneficiary.
    /// Open rows come first, then snoozed, then closed ones.
    pub fn list_promises(&self, entity_id: Option<&str>) -> Result<Vec<Promise>, BrainError> {
        self.with_tx(|tx, _| {
            let canonical = entity_id
                .map(|id| crate::entities::resolve_redirect_tx(tx, id))
                .transpose()?;
            list_promises_tx(tx, canonical.as_deref())
        })
    }

    /// Read selected promise heads and whether they ever had a deadline, in
    /// one snapshot. A never-set date differs from the removal of a prior date.
    pub fn promise_deadline_heads(&self, ids: &[&str]) -> Result<Vec<(Promise, bool)>, BrainError> {
        let ids = serde_json::to_string(ids)?;
        self.with_tx(|tx, _| {
            let mut statement = tx.prepare(&format!(
                "SELECT {PROMISE_COLUMNS}, EXISTS (
                    SELECT 1 FROM promise_history h WHERE h.promise_id = page_promises.id
                      AND (h.due_at IS NOT NULL OR h.due_local_date IS NOT NULL)
                ) AS had_deadline FROM page_promises WHERE id IN (SELECT value FROM json_each(?1))"
            ))?;
            let rows = statement
                .query_map(params![ids], |row| {
                    Ok((promise_from_row(row)?, row.get("had_deadline")?))
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })
    }
}
