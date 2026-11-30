//! The bidirectional promise ledger. The creditor is owed the promise; the
//! debtor owes it. Status moves forward only: pending, then done, canceled,
//! or expired. `done` requires evidence, per the Relationship OS rule that a
//! promise only closes on a linked source.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{Commit, NewPromise, Promise, PromiseStatus, WriteOutcome, derived_id};
use crate::store::{BrainStore, bad_stored};

pub(crate) const PROMISE_COLUMNS: &str = "id, creditor_id, debtor_id, description, due_date, status, \
     evidence_event_id, created_seq";

pub(crate) fn promise_from_row(row: &rusqlite::Row<'_>) -> Result<Promise, rusqlite::Error> {
    let status_text: String = row.get("status")?;
    Ok(Promise {
        id: row.get("id")?,
        creditor_id: row.get("creditor_id")?,
        debtor_id: row.get("debtor_id")?,
        description: row.get("description")?,
        due_date: row.get("due_date")?,
        status: PromiseStatus::from_db(&status_text).map_err(|error| bad_stored(5, error))?,
        evidence_event_id: row.get("evidence_event_id")?,
        created_seq: row.get("created_seq")?,
    })
}

pub(crate) fn fetch_promise_tx(
    tx: &Transaction<'_>,
    promise_id: &str,
) -> Result<Option<Promise>, BrainError> {
    let statement = format!("SELECT {PROMISE_COLUMNS} FROM promises WHERE id = ?1");
    tx.query_row(&statement, params![promise_id], promise_from_row)
        .optional()
        .map_err(BrainError::from)
}

pub(crate) fn list_promises_tx(
    tx: &Transaction<'_>,
    entity_id: Option<&str>,
) -> Result<Vec<Promise>, BrainError> {
    let order = "ORDER BY CASE status WHEN 'pending' THEN 0 ELSE 1 END, \
                 (due_date IS NULL), due_date, created_seq, id";
    let rows = match entity_id {
        Some(entity_id) => {
            let statement = format!(
                "SELECT {PROMISE_COLUMNS} FROM promises \
                 WHERE creditor_id = ?1 OR debtor_id = ?1 {order}"
            );
            tx.prepare(&statement)
                .map_err(BrainError::from)?
                .query_map(params![entity_id], promise_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?
        }
        None => {
            let statement = format!("SELECT {PROMISE_COLUMNS} FROM promises {order}");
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

impl BrainStore {
    /// Open a promise on the ledger. Replaying the same commit returns the
    /// promise the first execution created.
    pub fn add_promise(
        &self,
        commit: &Commit,
        input: NewPromise,
    ) -> Result<WriteOutcome<Promise>, BrainError> {
        if input.creditor_id.trim().is_empty() || input.debtor_id.trim().is_empty() {
            return Err(BrainError::Invalid(
                "a promise needs a creditor and a debtor".to_string(),
            ));
        }
        if input.creditor_id == input.debtor_id {
            return Err(BrainError::Invalid(
                "a promise cannot have the same creditor and debtor".to_string(),
            ));
        }
        if input.description.trim().is_empty() {
            return Err(BrainError::Invalid(
                "promise description must not be empty".to_string(),
            ));
        }
        let promise_id = derived_id(
            "promise",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        self.with_tx(|tx| {
            if fetch_entity_tx(tx, &input.creditor_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "entity {}",
                    input.creditor_id
                )));
            }
            if fetch_entity_tx(tx, &input.debtor_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {}", input.debtor_id)));
            }
            if let Some(evidence) = &input.evidence_event_id
                && fetch_event_tx(tx, evidence)?.is_none()
            {
                return Err(BrainError::NotFound(format!("event {evidence}")));
            }
            let receipt = self.record_commit_tx(tx, commit)?;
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
                "INSERT INTO promises (id, creditor_id, debtor_id, description, due_date, status, \
                 evidence_event_id, created_seq) VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7)",
                params![
                    promise_id,
                    input.creditor_id,
                    input.debtor_id,
                    input.description.trim(),
                    input.due_date,
                    input.evidence_event_id,
                    receipt.seq
                ],
            )
            .map_err(BrainError::from)?;
            let stored = fetch_promise_tx(tx, &promise_id)?
                .ok_or_else(|| BrainError::Internal("inserted promise is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Move a promise forward in its lifecycle. `done` requires an evidence
    /// event, either already attached or passed here; done, canceled, and
    /// expired are terminal.
    pub fn update_promise_status(
        &self,
        promise_id: &str,
        status: PromiseStatus,
        evidence_event_id: Option<&str>,
    ) -> Result<Promise, BrainError> {
        self.with_tx(|tx| {
            let promise = fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::NotFound(format!("promise {promise_id}")))?;
            if let Some(evidence) = evidence_event_id
                && fetch_event_tx(tx, evidence)?.is_none()
            {
                return Err(BrainError::NotFound(format!("event {evidence}")));
            }
            if promise.status != PromiseStatus::Pending {
                return Err(BrainError::InvalidTransition(format!(
                    "promise is already {} and cannot move to {}",
                    promise.status.as_str(),
                    status.as_str()
                )));
            }
            if status == PromiseStatus::Pending {
                return Err(BrainError::InvalidTransition(
                    "promise is already pending".to_string(),
                ));
            }
            let evidence = match (promise.evidence_event_id.clone(), evidence_event_id) {
                (Some(existing), _) => Some(existing),
                (None, Some(new_evidence)) => Some(new_evidence.to_string()),
                (None, None) => None,
            };
            if status == PromiseStatus::Done && evidence.is_none() {
                return Err(BrainError::InvalidTransition(
                    "a promise can only be marked done with evidence".to_string(),
                ));
            }
            tx.execute(
                "UPDATE promises SET status = ?1, evidence_event_id = ?2 WHERE id = ?3",
                params![status.as_str(), evidence, promise_id],
            )
            .map_err(BrainError::from)?;
            fetch_promise_tx(tx, promise_id)?
                .ok_or_else(|| BrainError::Internal("updated promise is missing".to_string()))
        })
    }

    /// The ledger: every promise when `entity_id` is `None`, otherwise the
    /// promises where the entity is creditor or debtor. Pending rows come
    /// first, then by due date.
    pub fn list_promises(&self, entity_id: Option<&str>) -> Result<Vec<Promise>, BrainError> {
        self.with_tx(|tx| list_promises_tx(tx, entity_id))
    }
}
