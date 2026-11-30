//! Highlight and emoji gesture receipts, keyed by
//! `(user_id, origin, command_id)` per the Relationship OS record contract.
//! The same key with the same body replays the stored receipt; the same key
//! with a different body is a conflict.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::error::BrainError;
use crate::model::{
    GestureInput, GestureMark, GestureMarkInput, GestureReceipt, WriteOutcome, derived_id,
};
use crate::store::BrainStore;

const RECEIPT_COLUMNS: &str = "gesture_id, user_id, collection_id, origin, command_id, \
     request_hash, target_ref, action, mapping_version, state, memory_ref, run_id";

pub(crate) fn receipt_from_row(row: &rusqlite::Row<'_>) -> Result<GestureReceipt, rusqlite::Error> {
    Ok(GestureReceipt {
        gesture_id: row.get("gesture_id")?,
        user_id: row.get("user_id")?,
        collection_id: row.get("collection_id")?,
        origin: row.get("origin")?,
        command_id: row.get("command_id")?,
        request_hash: row.get("request_hash")?,
        target_ref: row.get("target_ref")?,
        action: row.get("action")?,
        mapping_version: row.get("mapping_version")?,
        state: row.get("state")?,
        memory_ref: row.get("memory_ref")?,
        run_id: row.get("run_id")?,
    })
}

pub(crate) fn fetch_receipt_tx(
    tx: &Transaction<'_>,
    gesture_id: &str,
) -> Result<Option<GestureReceipt>, BrainError> {
    let statement = format!("SELECT {RECEIPT_COLUMNS} FROM gesture_receipts WHERE gesture_id = ?1");
    tx.query_row(&statement, params![gesture_id], receipt_from_row)
        .optional()
        .map_err(BrainError::from)
}

fn fetch_receipt_by_command_tx(
    tx: &Transaction<'_>,
    user_id: &str,
    origin: &str,
    command_id: &str,
) -> Result<Option<GestureReceipt>, BrainError> {
    tx.query_row(
        "SELECT gesture_id, user_id, collection_id, origin, command_id, request_hash, target_ref, \
         action, mapping_version, state, memory_ref, run_id
         FROM gesture_receipts WHERE user_id = ?1 AND origin = ?2 AND command_id = ?3",
        params![user_id, origin, command_id],
        receipt_from_row,
    )
    .optional()
    .map_err(BrainError::from)
}

/// The receipt id of `(user_id, origin, command_id)`, so a caller can look a
/// receipt up before it starts the work the receipt will record.
pub fn gesture_id(user_id: &str, origin: &str, command_id: &str) -> String {
    derived_id(
        "gesture",
        &format!("{user_id}\u{1f}{origin}\u{1f}{command_id}"),
    )
}

fn validate_gesture_input(input: &GestureInput) -> Result<(), BrainError> {
    for (label, text) in [
        ("user_id", &input.user_id),
        ("collection_id", &input.collection_id),
        ("origin", &input.origin),
        ("command_id", &input.command_id),
        ("request_hash", &input.request_hash),
        ("target_ref", &input.target_ref),
        ("action", &input.action),
        ("state", &input.state),
    ] {
        if text.trim().is_empty() {
            return Err(BrainError::Invalid(format!(
                "gesture {label} must not be empty"
            )));
        }
    }
    Ok(())
}

impl BrainStore {
    /// Store one gesture receipt. The same `(user_id, origin, command_id)`
    /// with the same `request_hash` returns the stored receipt; with a
    /// different body it is a conflict, mirroring the HTTP 409 the gesture
    /// API returns for a reused transport id.
    pub fn add_gesture_receipt(
        &self,
        input: GestureInput,
    ) -> Result<WriteOutcome<GestureReceipt>, BrainError> {
        validate_gesture_input(&input)?;
        let gesture_id = gesture_id(&input.user_id, &input.origin, &input.command_id);
        self.with_tx(|tx, _| {
            if let Some(existing) =
                fetch_receipt_by_command_tx(tx, &input.user_id, &input.origin, &input.command_id)?
            {
                if existing.request_hash == input.request_hash {
                    return Ok(WriteOutcome::existing(existing));
                }
                return Err(BrainError::Conflict(format!(
                    "gesture command {} from origin {} was already recorded with a different body",
                    input.command_id, input.origin
                )));
            }
            tx.execute(
                "INSERT INTO gesture_receipts (gesture_id, user_id, collection_id, origin, \
                 command_id, request_hash, target_ref, action, mapping_version, state, \
                 memory_ref, run_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    gesture_id,
                    input.user_id,
                    input.collection_id,
                    input.origin,
                    input.command_id,
                    input.request_hash,
                    input.target_ref,
                    input.action,
                    input.mapping_version,
                    input.state,
                    input.memory_ref,
                    input.run_id
                ],
            )
            .map_err(BrainError::from)?;
            let stored = fetch_receipt_tx(tx, &gesture_id)?
                .ok_or_else(|| BrainError::Internal("inserted receipt is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Only acknowledge an Execute reservation after the engine accepted its launch.
    pub fn finish_execute(&self, id: &str) -> Result<(), BrainError> {
        self.with_tx(|tx, _| {
            if tx.execute("UPDATE gesture_receipts SET state='accepted' WHERE gesture_id=?1 AND action='execute' AND run_id IS NOT NULL", [id])? == 0 {
                return Err(BrainError::NotFound(id.into()));
            }
            Ok(())
        })
    }

    /// Desktop reaction history in acceptance order. Older receipt producers also use this table.
    pub fn chat_reactions(
        &self,
        owner: &str,
        thread: &str,
    ) -> Result<Vec<GestureReceipt>, BrainError> {
        self.with_tx(|tx, _| {
            let sql = format!(
                "SELECT {RECEIPT_COLUMNS} FROM gesture_receipts
                WHERE user_id = ?1 AND origin = 'desktop' AND collection_id = 'chat'
                AND action LIKE 'reaction:%' AND CASE WHEN json_valid(target_ref)
                THEN json_extract(target_ref, '$.threadId') END = ?2 ORDER BY rowid"
            );
            let mut stmt = tx.prepare(&sql)?;
            Ok(stmt
                .query_map(params![owner, thread], receipt_from_row)?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Fetch one receipt by its gesture id.
    pub fn get_gesture_receipt(&self, gesture_id: &str) -> Result<GestureReceipt, BrainError> {
        self.with_tx(|tx, _| {
            fetch_receipt_tx(tx, gesture_id)?
                .ok_or_else(|| BrainError::NotFound(format!("gesture receipt {gesture_id}")))
        })
    }

    /// Project one gesture into its Brain-side marker: the
    /// `(user, collection, canonical target, action family)` tuple is the
    /// identity, so reacting twice to the same target reuses the stored
    /// marker (the doc's receipt-reuse rule). A different gesture id under
    /// the same tuple conflicts. `event_id` is the Brain event the gesture
    /// produced.
    pub fn record_gesture_mark(
        &self,
        commit: &crate::model::Commit,
        input: GestureMarkInput,
    ) -> Result<WriteOutcome<GestureMark>, BrainError> {
        for (label, text) in [
            ("gesture_id", &input.gesture_id),
            ("user_id", &input.user_id),
            ("collection_id", &input.collection_id),
            ("action_family", &input.action_family),
            ("canonical_target", &input.canonical_target),
            ("event_id", &input.event_id),
        ] {
            if text.trim().is_empty() {
                return Err(BrainError::Invalid(format!(
                    "gesture mark {label} must not be empty"
                )));
            }
        }
        let mark_id = derived_id(
            "gesture_mark",
            &format!(
                "{}\u{1f}{}\u{1f}{}\u{1f}{}",
                input.user_id, input.collection_id, input.canonical_target, input.action_family
            ),
        );
        self.with_tx(|tx, context| {
            if fetch_receipt_tx(tx, &input.gesture_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "gesture receipt {}",
                    input.gesture_id
                )));
            }
            if crate::events::fetch_event_tx(tx, &input.event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {}", input.event_id)));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match fetch_mark_tx(tx, &mark_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its gesture mark is missing",
                        commit.command_id
                    ))),
                };
            }
            let existing: Option<String> = tx
                .query_row(
                    "SELECT id FROM gesture_marks
                     WHERE user_id = ?1 AND collection_id = ?2
                       AND canonical_target = ?3 AND action_family = ?4",
                    params![
                        input.user_id,
                        input.collection_id,
                        input.canonical_target,
                        input.action_family
                    ],
                    |row| row.get(0),
                )
                .optional()
                .map_err(BrainError::from)?;
            if let Some(id) = existing {
                let mark = fetch_mark_tx(tx, &id)?.ok_or_else(|| {
                    BrainError::Internal("gesture mark row is missing".to_string())
                })?;
                return Ok(WriteOutcome::existing(mark));
            }
            tx.execute(
                "INSERT INTO gesture_marks (id, gesture_id, user_id, collection_id, action_family, \
                 canonical_target, event_id, created_seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    mark_id,
                    input.gesture_id,
                    input.user_id,
                    input.collection_id,
                    input.action_family,
                    input.canonical_target,
                    input.event_id,
                    receipt.seq
                ],
            )
            .map_err(BrainError::from)?;
            let stored = fetch_mark_tx(tx, &mark_id)?.ok_or_else(|| {
                BrainError::Internal("inserted gesture mark is missing".to_string())
            })?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Fetch one gesture mark by id.
    pub fn get_gesture_mark(&self, mark_id: &str) -> Result<GestureMark, BrainError> {
        self.with_tx(|tx, _| {
            fetch_mark_tx(tx, mark_id)?
                .ok_or_else(|| BrainError::NotFound(format!("gesture mark {mark_id}")))
        })
    }
}

fn fetch_mark_tx(tx: &Transaction<'_>, mark_id: &str) -> Result<Option<GestureMark>, BrainError> {
    tx.query_row(
        "SELECT id, gesture_id, user_id, collection_id, action_family, canonical_target, event_id, \
         created_seq FROM gesture_marks WHERE id = ?1",
        params![mark_id],
        |row| {
            Ok(GestureMark {
                id: row.get(0)?,
                gesture_id: row.get(1)?,
                user_id: row.get(2)?,
                collection_id: row.get(3)?,
                action_family: row.get(4)?,
                canonical_target: row.get(5)?,
                event_id: row.get(6)?,
                created_seq: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(BrainError::from)
}
