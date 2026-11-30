//! Highlight and emoji gesture receipts, keyed by
//! `(user_id, origin, command_id)` per the Relationship OS record contract.
//! The same key with the same body replays the stored receipt; the same key
//! with a different body is a conflict.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::error::BrainError;
use crate::model::{GestureInput, GestureReceipt, WriteOutcome, derived_id};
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
        let gesture_id = derived_id(
            "gesture",
            &format!(
                "{}\u{1f}{}\u{1f}{}",
                input.user_id, input.origin, input.command_id
            ),
        );
        self.with_tx(|tx| {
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

    /// Fetch one receipt by its gesture id.
    pub fn get_gesture_receipt(&self, gesture_id: &str) -> Result<GestureReceipt, BrainError> {
        self.with_tx(|tx| {
            fetch_receipt_tx(tx, gesture_id)?
                .ok_or_else(|| BrainError::NotFound(format!("gesture receipt {gesture_id}")))
        })
    }
}
