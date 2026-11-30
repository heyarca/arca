//! Bi-temporal claims. Adding a claim that collides with an open claim on
//! the same slot supersedes it in the same commit; an explicit correction
//! keeps the old value readable for the interval it was valid for, following
//! the memory engine's late-arriving-document example.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{
    Claim, ClaimCorrection, ClaimPredicate, Commit, NewClaim, WriteOutcome, derived_id,
};
use crate::store::{BrainStore, bad_stored};

pub(crate) const CLAIM_COLUMNS: &str = "id, slot_key, subject_id, predicate, object_entity_id, value_json, \
     valid_from, valid_to, recorded_from, recorded_to, superseded_by, confidence, source_event_id";

pub(crate) fn claim_from_row(row: &rusqlite::Row<'_>) -> Result<Claim, rusqlite::Error> {
    let predicate_text: String = row.get("predicate")?;
    let value_text: Option<String> = row.get("value_json")?;
    Ok(Claim {
        id: row.get("id")?,
        slot_key: row.get("slot_key")?,
        subject_id: row.get("subject_id")?,
        predicate: ClaimPredicate::from_db(&predicate_text)
            .map_err(|error| bad_stored(3, error))?,
        object_entity_id: row.get("object_entity_id")?,
        value: match value_text {
            Some(text) => Some(serde_json::from_str(&text).map_err(|error| bad_stored(5, error))?),
            None => None,
        },
        valid_from: row.get("valid_from")?,
        valid_to: row.get("valid_to")?,
        recorded_from: row.get("recorded_from")?,
        recorded_to: row.get("recorded_to")?,
        superseded_by: row.get("superseded_by")?,
        confidence: row.get("confidence")?,
        source_event_id: row.get("source_event_id")?,
    })
}

pub(crate) fn fetch_claim_tx(
    tx: &Transaction<'_>,
    claim_id: &str,
) -> Result<Option<Claim>, BrainError> {
    let statement = format!("SELECT {CLAIM_COLUMNS} FROM claims WHERE id = ?1");
    tx.query_row(&statement, params![claim_id], claim_from_row)
        .optional()
        .map_err(BrainError::from)
}

pub(crate) fn fetch_open_slot_claim_tx(
    tx: &Transaction<'_>,
    subject_id: &str,
    slot_key: &str,
    starts_before_or_at: i64,
) -> Result<Option<Claim>, BrainError> {
    tx.query_row(
        "SELECT id, slot_key, subject_id, predicate, object_entity_id, value_json, valid_from, \
         valid_to, recorded_from, recorded_to, superseded_by, confidence, source_event_id
         FROM claims
         WHERE subject_id = ?1 AND slot_key = ?2 AND recorded_to IS NULL
           AND (valid_to IS NULL OR valid_to > ?3)
         ORDER BY valid_from DESC, id LIMIT 1",
        params![subject_id, slot_key, starts_before_or_at],
        claim_from_row,
    )
    .optional()
    .map_err(BrainError::from)
}

pub(crate) fn insert_claim_tx(tx: &Transaction<'_>, claim: &Claim) -> Result<(), BrainError> {
    let value_text = match &claim.value {
        Some(value) => Some(serde_json::to_string(value)?),
        None => None,
    };
    tx.execute(
        "INSERT INTO claims (id, slot_key, subject_id, predicate, object_entity_id, value_json, \
         valid_from, valid_to, recorded_from, recorded_to, superseded_by, confidence, \
         source_event_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            claim.id,
            claim.slot_key,
            claim.subject_id,
            claim.predicate.as_str(),
            claim.object_entity_id,
            value_text,
            claim.valid_from,
            claim.valid_to,
            claim.recorded_from,
            claim.recorded_to,
            claim.superseded_by,
            claim.confidence,
            claim.source_event_id
        ],
    )
    .map_err(BrainError::from)?;
    Ok(())
}

/// Keep the claim value searchable through the FTS index.
pub(crate) fn insert_claim_fts_tx(
    tx: &Transaction<'_>,
    claim_id: &str,
    body: &str,
) -> Result<(), BrainError> {
    tx.execute(
        "INSERT INTO claim_fts (body, claim_id) VALUES (?1, ?2)",
        params![body, claim_id],
    )
    .map_err(BrainError::from)?;
    Ok(())
}

/// Close a still-recorded claim at `seq` and point its `superseded_by` at the
/// replacement. When the replacement starts strictly after the old claim
/// began, a correction copy preserves the old value's validity knowledge for
/// the interval it really covered, so as-of reads before and after the
/// correction commit both return the value the engine knew at that point.
pub(crate) fn supersede_open_claim_tx(
    tx: &Transaction<'_>,
    seq: i64,
    old: &Claim,
    new_claim_id: &str,
    new_valid_from: i64,
    index_body: &str,
) -> Result<(), BrainError> {
    if new_valid_from > old.valid_from {
        let correction_id = derived_id("claim", &format!("{new_claim_id}\u{1f}correction"));
        let correction = Claim {
            id: correction_id.clone(),
            slot_key: old.slot_key.clone(),
            subject_id: old.subject_id.clone(),
            predicate: old.predicate,
            object_entity_id: old.object_entity_id.clone(),
            value: old.value.clone(),
            valid_from: old.valid_from,
            valid_to: Some(new_valid_from),
            recorded_from: seq,
            recorded_to: None,
            superseded_by: None,
            confidence: old.confidence,
            source_event_id: old.source_event_id.clone(),
        };
        insert_claim_tx(tx, &correction)?;
        insert_claim_fts_tx(tx, &correction_id, index_body)?;
        tx.execute(
            "UPDATE claims SET recorded_to = ?1, superseded_by = ?2 WHERE id = ?3",
            params![seq, correction_id, old.id],
        )
        .map_err(BrainError::from)?;
    } else {
        tx.execute(
            "UPDATE claims SET recorded_to = ?1, superseded_by = ?2 WHERE id = ?3",
            params![seq, new_claim_id, old.id],
        )
        .map_err(BrainError::from)?;
    }
    Ok(())
}

fn claim_index_body(value: Option<&serde_json::Value>) -> String {
    fn collect(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::String(text) => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(text);
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    collect(item, out);
                }
            }
            serde_json::Value::Object(map) => {
                for item in map.values() {
                    collect(item, out);
                }
            }
            serde_json::Value::Null => {}
            other => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&other.to_string());
            }
        }
    }
    let mut body = String::new();
    if let Some(value) = value {
        collect(value, &mut body);
    }
    body
}

fn validate_claim_content(
    predicate: ClaimPredicate,
    object_entity_id: &Option<String>,
    value: &Option<serde_json::Value>,
    confidence: f64,
    slot_key: &str,
    source_event_id: &str,
) -> Result<(), BrainError> {
    if slot_key.trim().is_empty() {
        return Err(BrainError::Invalid(
            "claim slot_key must not be empty".to_string(),
        ));
    }
    if source_event_id.trim().is_empty() {
        return Err(BrainError::Invalid(
            "claim source_event_id must not be empty".to_string(),
        ));
    }
    if !(0.0..=1.0).contains(&confidence) {
        return Err(BrainError::Invalid(
            "claim confidence must be between 0.0 and 1.0".to_string(),
        ));
    }
    if predicate.requires_object() != object_entity_id.is_some() {
        return Err(BrainError::Invalid(format!(
            "predicate {} requires object_entity_id = {}",
            predicate.as_str(),
            predicate.requires_object()
        )));
    }
    if (value.is_some()) == object_entity_id.is_some() {
        return Err(BrainError::Invalid(
            "a claim carries exactly one of value or object_entity_id".to_string(),
        ));
    }
    if let Some(value) = value {
        serde_json::to_string(value)?;
    }
    Ok(())
}

impl BrainStore {
    /// Add a claim. `valid_from` defaults to the commit's recording time and
    /// `recorded_from` is always that commit. When an open claim on the same
    /// `(subject, slot_key)` overlaps the new start, it is superseded in the
    /// same commit; re-submitting the exact same open fact returns the
    /// existing row untouched.
    pub fn add_claim(
        &self,
        commit: &Commit,
        subject_id: &str,
        input: NewClaim,
    ) -> Result<WriteOutcome<Claim>, BrainError> {
        validate_claim_content(
            input.predicate,
            &input.object_entity_id,
            &input.value,
            input.confidence,
            &input.slot_key,
            &input.source_event_id,
        )?;
        let claim_id = derived_id(
            "claim",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        let body = claim_index_body(input.value.as_ref());
        self.with_tx(|tx| {
            if fetch_entity_tx(tx, subject_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {subject_id}")));
            }
            if let Some(object_id) = &input.object_entity_id
                && fetch_entity_tx(tx, object_id)?.is_none()
            {
                return Err(BrainError::NotFound(format!("entity {object_id}")));
            }
            if fetch_event_tx(tx, &input.source_event_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "event {}",
                    input.source_event_id
                )));
            }
            let receipt = self.record_commit_tx(tx, commit)?;
            if receipt.replayed {
                return match fetch_claim_tx(tx, &claim_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its claim is missing",
                        commit.command_id
                    ))),
                };
            }
            let valid_from = input.valid_from.unwrap_or(receipt.recorded_at);
            let overlapping =
                fetch_open_slot_claim_tx(tx, subject_id, &input.slot_key, valid_from)?;
            if let Some(existing) = &overlapping {
                let same_content = existing.predicate == input.predicate
                    && existing.object_entity_id == input.object_entity_id
                    && existing.value_text() == existing_value_text(&input.value)
                    && existing.valid_to.is_none();
                if same_content {
                    return Ok(WriteOutcome::existing(existing.clone()));
                }
            }
            let claim = Claim {
                id: claim_id,
                slot_key: input.slot_key,
                subject_id: subject_id.to_string(),
                predicate: input.predicate,
                object_entity_id: input.object_entity_id,
                value: input.value,
                valid_from,
                valid_to: None,
                recorded_from: receipt.seq,
                recorded_to: None,
                superseded_by: None,
                confidence: input.confidence,
                source_event_id: input.source_event_id,
            };
            insert_claim_tx(tx, &claim)?;
            insert_claim_fts_tx(tx, &claim.id, &body)?;
            if let Some(old) = overlapping {
                supersede_open_claim_tx(tx, receipt.seq, &old, &claim.id, valid_from, &body)?;
            }
            Ok(WriteOutcome::fresh(claim))
        })
    }

    /// Replace an open claim with corrected content and a new validity start.
    /// The old row closes at this commit and keeps pointing at its
    /// replacement, so the full history stays readable through
    /// [`claims_for_subject`](Self::claims_for_subject) and
    /// [`claims_as_of`](Self::claims_as_of).
    pub fn supersede_claim(
        &self,
        commit: &Commit,
        claim_id: &str,
        correction: ClaimCorrection,
    ) -> Result<WriteOutcome<Claim>, BrainError> {
        let old = self.with_tx(|tx| {
            fetch_claim_tx(tx, claim_id)?
                .ok_or_else(|| BrainError::NotFound(format!("claim {claim_id}")))
        })?;
        validate_claim_content(
            old.predicate,
            &correction.object_entity_id,
            &correction.value,
            correction.confidence,
            &old.slot_key,
            &correction.source_event_id,
        )?;
        let new_id = derived_id(
            "claim",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        let body = claim_index_body(correction.value.as_ref());
        self.with_tx(|tx| {
            let fresh_old = fetch_claim_tx(tx, claim_id)?
                .ok_or_else(|| BrainError::NotFound(format!("claim {claim_id}")))?;
            if fresh_old != old {
                return Err(BrainError::Conflict(
                    "the claim changed between validation and the write transaction".to_string(),
                ));
            }
            if fresh_old.recorded_to.is_some() {
                return Err(BrainError::Conflict(format!(
                    "claim {claim_id} is already superseded"
                )));
            }
            if let Some(object_id) = &correction.object_entity_id
                && fetch_entity_tx(tx, object_id)?.is_none()
            {
                return Err(BrainError::NotFound(format!("entity {object_id}")));
            }
            if fetch_event_tx(tx, &correction.source_event_id)?.is_none() {
                return Err(BrainError::NotFound(format!(
                    "event {}",
                    correction.source_event_id
                )));
            }
            let receipt = self.record_commit_tx(tx, commit)?;
            if receipt.replayed {
                return match fetch_claim_tx(tx, &new_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its correction is missing",
                        commit.command_id
                    ))),
                };
            }
            let new_valid_from = correction.valid_from.unwrap_or(receipt.recorded_at);
            let corrected = Claim {
                id: new_id.clone(),
                slot_key: fresh_old.slot_key.clone(),
                subject_id: fresh_old.subject_id.clone(),
                predicate: fresh_old.predicate,
                object_entity_id: correction.object_entity_id,
                value: correction.value,
                valid_from: new_valid_from,
                valid_to: None,
                recorded_from: receipt.seq,
                recorded_to: None,
                superseded_by: None,
                confidence: correction.confidence,
                source_event_id: correction.source_event_id,
            };
            insert_claim_tx(tx, &corrected)?;
            insert_claim_fts_tx(tx, &corrected.id, &body)?;
            supersede_open_claim_tx(
                tx,
                receipt.seq,
                &fresh_old,
                &corrected.id,
                new_valid_from,
                &body,
            )?;
            Ok(WriteOutcome::fresh(corrected))
        })
    }

    /// Every claim generation of one subject, oldest recording first. Rows
    /// closed by a supersede stay here; current rows have `recorded_to` set
    /// to null.
    pub fn claims_for_subject(&self, subject_id: &str) -> Result<Vec<Claim>, BrainError> {
        self.with_tx(|tx| {
            let claims = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS} FROM claims WHERE subject_id = ?1 \
                     ORDER BY recorded_from, valid_from, id"
                ))
                .map_err(BrainError::from)?
                .query_map(params![subject_id], claim_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            Ok(claims)
        })
    }

    /// The claims about one subject that were valid at `valid_as_of` and
    /// known at commit `known_seq`, excluding anything sourced from a revoked
    /// event. This is the memory engine's as-of read.
    pub fn claims_as_of(
        &self,
        subject_id: &str,
        valid_as_of: i64,
        known_seq: i64,
    ) -> Result<Vec<Claim>, BrainError> {
        self.with_tx(|tx| {
            let claims = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS} FROM claims
                     WHERE subject_id = ?1
                       AND valid_from <= ?2
                       AND (valid_to IS NULL OR ?2 < valid_to)
                       AND recorded_from <= ?3
                       AND (recorded_to IS NULL OR ?3 < recorded_to)
                       AND NOT EXISTS (
                         SELECT 1 FROM event_revocations er
                         WHERE er.event_id = claims.source_event_id
                       )
                     ORDER BY predicate, valid_from, id"
                ))
                .map_err(BrainError::from)?
                .query_map(params![subject_id, valid_as_of, known_seq], claim_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            Ok(claims)
        })
    }
}

fn existing_value_text(value: &Option<serde_json::Value>) -> Option<String> {
    value
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .ok()
        .flatten()
}
