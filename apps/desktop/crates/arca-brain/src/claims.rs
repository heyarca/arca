//! Bi-temporal claims with their supporting evidence. A claim is readable
//! only while at least one supporting evidence row survives revocation, and
//! the as-of read follows the memory engine query verbatim. Adding a claim
//! that collides with an open claim on the same slot supersedes it in the
//! same commit; an explicit correction keeps the old value readable for the
//! interval it was valid for, following the late-arriving-document example.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{
    Claim, ClaimCorrection, ClaimEvidence, ClaimEvidenceInput, ClaimPredicate, Commit, NewClaim,
    Provenance, WriteOutcome, derived_id,
};
use crate::person_views::MEMBERS;
use crate::store::{BrainStore, bad_stored};

pub(crate) const CLAIM_COLUMNS: &str = "id, slot_key, subject_id, predicate, object_entity_id, \
     value_json, valid_from, valid_to, recorded_from, recorded_to, superseded_by, confidence, \
     provenance, source_event_id";

pub(crate) const VISIBLE_CLAIM_SUPPORT: &str = "EXISTS (
    SELECT 1 FROM claim_evidence ce
    WHERE ce.claim_id = claims.id AND ce.polarity = 'supports'
      AND ce.recorded_seq <= ?3
      AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = ce.event_id)
)";

pub(crate) fn claim_from_row(row: &rusqlite::Row<'_>) -> Result<Claim, rusqlite::Error> {
    let predicate_text: String = row.get("predicate")?;
    let value_text: Option<String> = row.get("value_json")?;
    let provenance_text: String = row.get("provenance")?;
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
        provenance: Provenance::from_db(&provenance_text).map_err(|error| bad_stored(12, error))?,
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

/// Chat's entity-scoped slots use a unit separator after the subject ID.
fn person_claim_slot(key: &str, subject: &str, canonical: &str) -> String {
    let Some((prefix, tail)) = key.split_once('\u{1f}') else {
        return key.to_owned();
    };
    if prefix != subject {
        return key.to_owned();
    }
    format!("{canonical}\u{1f}{tail}")
}

pub(crate) fn fetch_open_slot_claim_tx(
    tx: &Transaction<'_>,
    subject_id: &str,
    slot_key: &str,
    starts_before_or_at: i64,
) -> Result<Option<Claim>, BrainError> {
    tx.query_row(
        &format!(
            "SELECT {CLAIM_COLUMNS} FROM claims
             WHERE subject_id = ?1 AND slot_key = ?2 AND recorded_to IS NULL
               AND (valid_to IS NULL OR valid_to > ?3) AND {support}
             ORDER BY valid_from DESC, id LIMIT 1",
            support = crate::person_views::SUPPORTED
        ),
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
         provenance, source_event_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, \
         ?12, ?13, ?14)",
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
            claim.provenance.as_str(),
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

fn evidence_from_row(row: &rusqlite::Row<'_>) -> Result<ClaimEvidence, rusqlite::Error> {
    let span_text: String = row.get("source_span")?;
    let polarity_text: String = row.get("polarity")?;
    Ok(ClaimEvidence {
        claim_id: row.get("claim_id")?,
        event_id: row.get("event_id")?,
        span: serde_json::from_str(&span_text).map_err(|error| bad_stored(2, error))?,
        polarity: crate::model::EvidencePolarity::from_db(&polarity_text)
            .map_err(|error| bad_stored(3, error))?,
        recorded_seq: row.get("recorded_seq")?,
        extractor_version: row.get("extractor_version")?,
    })
}

/// Insert one evidence row for a claim committed at `seq`.
fn insert_claim_evidence_tx(
    tx: &Transaction<'_>,
    claim_id: &str,
    seq: i64,
    evidence: &ClaimEvidenceInput,
) -> Result<(), BrainError> {
    tx.execute(
        "INSERT INTO claim_evidence (claim_id, event_id, source_span, polarity, recorded_seq, \
         extractor_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            claim_id,
            evidence.event_id,
            serde_json::to_string(&evidence.span)?,
            evidence.polarity.as_str(),
            seq,
            evidence.extractor_version
        ],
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
            provenance: old.provenance,
            source_event_id: old.source_event_id.clone(),
        };
        insert_claim_tx(tx, &correction)?;
        insert_claim_fts_tx(tx, &correction_id, index_body)?;
        // The correction copy inherits the old value's evidence rows so it
        // stays readable under the same source conditions.
        tx.execute(
            "INSERT OR IGNORE INTO claim_evidence
             (claim_id, event_id, source_span, polarity, recorded_seq, extractor_version)
             SELECT ?1, event_id, source_span, polarity, recorded_seq, extractor_version
             FROM claim_evidence WHERE claim_id = ?2",
            params![correction_id, old.id],
        )
        .map_err(BrainError::from)?;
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
    evidence: &[ClaimEvidenceInput],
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
    if !evidence
        .iter()
        .any(|entry| entry.polarity == crate::model::EvidencePolarity::Supports)
    {
        return Err(BrainError::Invalid(
            "a claim needs at least one supporting evidence row or it would never be readable"
                .to_string(),
        ));
    }
    Ok(())
}

/// Verify the referenced rows of one claim write and check every evidence
/// event and its extractor version.
fn validate_evidence_refs(
    tx: &Transaction<'_>,
    evidence: &[ClaimEvidenceInput],
) -> Result<(), BrainError> {
    for entry in evidence {
        if entry.extractor_version.trim().is_empty() {
            return Err(BrainError::Invalid(
                "evidence extractor_version must not be empty".to_string(),
            ));
        }
        if fetch_event_tx(tx, &entry.event_id)?.is_none() {
            return Err(BrainError::NotFound(format!("event {}", entry.event_id)));
        }
    }
    Ok(())
}

/// The doc's as-of claim read: the claim is visible when it was valid at
/// `valid_as_of`, known by commit `known_seq`, and at least one supporting
/// evidence row was recorded by `known_seq` and is not revoked.
fn visible_support_tx(
    tx: &Transaction<'_>,
    claim_id: &str,
    known_seq: i64,
) -> Result<bool, BrainError> {
    let visible = tx
        .query_row(
            "SELECT 1 FROM claim_evidence
             WHERE claim_id = ?1 AND polarity = 'supports'
               AND recorded_seq <= ?2
               AND NOT EXISTS (
                 SELECT 1 FROM event_revocations er WHERE er.event_id = claim_evidence.event_id
               )
             LIMIT 1",
            params![claim_id, known_seq],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(BrainError::from)?;
    Ok(visible.is_some())
}

impl BrainStore {
    /// Add a claim together with its evidence rows. `valid_from` defaults to
    /// the commit's recording time and `recorded_from` is always that
    /// commit. When an open claim on the same `(subject, slot_key)` overlaps
    /// the new start, it is superseded in the same commit; re-submitting the
    /// exact same open fact returns the existing row untouched.
    pub fn add_claim(
        &self,
        commit: &Commit,
        subject_id: &str,
        mut input: NewClaim,
    ) -> Result<WriteOutcome<Claim>, BrainError> {
        validate_claim_content(
            input.predicate,
            &input.object_entity_id,
            &input.value,
            input.confidence,
            &input.slot_key,
            &input.source_event_id,
            &input.evidence,
        )?;
        let claim_id = derived_id(
            "claim",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        let body = claim_index_body(input.value.as_ref());
        self.with_tx(|tx, context| {
            let canonical = crate::entities::resolve_redirect_tx(tx, subject_id)?;
            input.slot_key = person_claim_slot(&input.slot_key, subject_id, &canonical);
            let subject_id = canonical.as_str();
            canonical_object(tx, &mut input.object_entity_id)?;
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
            validate_evidence_refs(tx, &input.evidence)?;
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match tx
                    .query_row(
                        "SELECT * FROM page_claims WHERE id = ?1",
                        [&claim_id],
                        claim_from_row,
                    )
                    .optional()?
                {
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
                provenance: input.provenance,
                source_event_id: input.source_event_id,
            };
            insert_claim_tx(tx, &claim)?;
            insert_claim_fts_tx(tx, &claim.id, &body)?;
            for entry in &input.evidence {
                insert_claim_evidence_tx(tx, &claim.id, receipt.seq, entry)?;
            }
            context.touch(subject_id);
            if let Some(object_id) = &claim.object_entity_id {
                context.touch(object_id);
            }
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
        mut correction: ClaimCorrection,
    ) -> Result<WriteOutcome<Claim>, BrainError> {
        let old = self.with_tx(|tx, _| {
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
            &correction.evidence,
        )?;
        let new_id = derived_id(
            "claim",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        let body = claim_index_body(correction.value.as_ref());
        self.with_tx(|tx, context| {
            let fresh_old = fetch_claim_tx(tx, claim_id)?
                .ok_or_else(|| BrainError::NotFound(format!("claim {claim_id}")))?;
            if fresh_old != old {
                return Err(BrainError::Conflict(
                    "the claim changed between validation and the write transaction".to_string(),
                ));
            }
            if fresh_old.recorded_to.is_some() || !visible_support_tx(tx, claim_id, i64::MAX)? {
                return Err(BrainError::Conflict(format!(
                    "claim {claim_id} is already superseded"
                )));
            }
            canonical_object(tx, &mut correction.object_entity_id)?;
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
            validate_evidence_refs(tx, &correction.evidence)?;
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match tx
                    .query_row(
                        "SELECT * FROM page_claims WHERE id = ?1",
                        [&new_id],
                        claim_from_row,
                    )
                    .optional()?
                {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its correction is missing",
                        commit.command_id
                    ))),
                };
            }
            let new_valid_from = correction.valid_from.unwrap_or(receipt.recorded_at);
            let subject = crate::entities::resolve_redirect_tx(tx, &fresh_old.subject_id)?;
            let slot = person_claim_slot(&fresh_old.slot_key, &fresh_old.subject_id, &subject);
            // A correction made on the combined page belongs to its survivor.
            // Never close the member's original fact.
            let replaces = if subject == fresh_old.subject_id {
                Some(fresh_old.clone())
            } else {
                fetch_open_slot_claim_tx(tx, &subject, &slot, new_valid_from)?
            };
            let corrected = Claim {
                id: new_id.clone(),
                slot_key: slot,
                subject_id: subject,
                predicate: fresh_old.predicate,
                object_entity_id: correction.object_entity_id,
                value: correction.value,
                valid_from: new_valid_from,
                valid_to: None,
                recorded_from: receipt.seq,
                recorded_to: None,
                superseded_by: None,
                confidence: correction.confidence,
                provenance: correction.provenance,
                source_event_id: correction.source_event_id,
            };
            insert_claim_tx(tx, &corrected)?;
            insert_claim_fts_tx(tx, &corrected.id, &body)?;
            for entry in &correction.evidence {
                insert_claim_evidence_tx(tx, &corrected.id, receipt.seq, entry)?;
            }
            if let Some(previous) = replaces {
                supersede_open_claim_tx(
                    tx,
                    receipt.seq,
                    &previous,
                    &corrected.id,
                    new_valid_from,
                    &body,
                )?;
            }
            context.touch(&corrected.subject_id);
            if let Some(object_id) = &corrected.object_entity_id {
                context.touch(object_id);
            }
            Ok(WriteOutcome::fresh(corrected))
        })
    }

    /// Attach one more evidence row to an open claim — the "same value and
    /// interval, add the source" path of the doc's change handling. The
    /// `(claim, event, span)` triple is the identity, so re-attaching the
    /// same citation replays; the same span under a different polarity
    /// conflicts.
    pub fn attach_claim_evidence(
        &self,
        commit: &Commit,
        claim_id: &str,
        evidence: ClaimEvidenceInput,
    ) -> Result<WriteOutcome<ClaimEvidence>, BrainError> {
        if evidence.extractor_version.trim().is_empty() {
            return Err(BrainError::Invalid(
                "evidence extractor_version must not be empty".to_string(),
            ));
        }
        let span_json = serde_json::to_string(&evidence.span)?;
        self.with_tx(|tx, context| {
            let claim = fetch_claim_tx(tx, claim_id)?
                .ok_or_else(|| BrainError::NotFound(format!("claim {claim_id}")))?;
            if fetch_event_tx(tx, &evidence.event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {}", evidence.event_id)));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match fetch_evidence_tx(tx, claim_id, &evidence.event_id, &span_json)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its evidence row is missing",
                        commit.command_id
                    ))),
                };
            }
            let same_span: Option<String> = tx
                .query_row(
                    "SELECT polarity FROM claim_evidence
                     WHERE claim_id = ?1 AND event_id = ?2 AND source_span = ?3",
                    params![claim_id, evidence.event_id, span_json],
                    |row| row.get(0),
                )
                .optional()
                .map_err(BrainError::from)?;
            if let Some(polarity) = same_span {
                if polarity == evidence.polarity.as_str() {
                    let existing = fetch_evidence_tx(tx, claim_id, &evidence.event_id, &span_json)?
                        .ok_or_else(|| {
                            BrainError::Internal("attached evidence row is missing".to_string())
                        })?;
                    return Ok(WriteOutcome::existing(existing));
                }
                return Err(BrainError::Conflict(format!(
                    "evidence ({}, {}) already exists with polarity {}",
                    evidence.event_id, span_json, polarity
                )));
            }
            // A forgotten row can regain support only while its slot is free.
            // Adding a citation must not resurrect a second current value.
            if evidence.polarity == crate::EvidencePolarity::Supports
                && claim.recorded_to.is_none()
                && claim.valid_to.is_none()
                && !visible_support_tx(tx, claim_id, i64::MAX)?
                && fetch_open_slot_claim_tx(tx, &claim.subject_id, &claim.slot_key, i64::MAX)?
                    .is_some()
            {
                return Err(BrainError::Conflict("This fact has been replaced.".into()));
            }
            insert_claim_evidence_tx(tx, claim_id, receipt.seq, &evidence)?;
            context.touch(&claim.subject_id);
            if let Some(object_id) = &claim.object_entity_id {
                context.touch(object_id);
            }
            let stored = fetch_evidence_tx(tx, claim_id, &evidence.event_id, &span_json)?
                .ok_or_else(|| {
                    BrainError::Internal("inserted evidence row is missing".to_string())
                })?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// Every claim generation of one subject, oldest recording first,
    /// optionally filtered by provenance. Rows closed by a supersede stay
    /// here; current rows have `recorded_to` set to null.
    pub fn claims_for_subject(
        &self,
        subject_id: &str,
        provenance: Option<Provenance>,
    ) -> Result<Vec<Claim>, BrainError> {
        self.with_tx(|tx, _| {
            let subject_id = crate::entities::resolve_redirect_tx(tx, subject_id)?;
            let mut statement = tx.prepare(&format!(
                "WITH roles AS (
                    SELECT id, lead(valid_from) OVER timeline AS next_start,
                           lead(recorded_from) OVER timeline AS next_seq
                    FROM supported_claims WHERE subject_id IN {MEMBERS}
                      AND predicate = 'role' AND valid_to IS NULL
                    WINDOW timeline AS (ORDER BY valid_from, recorded_from, id)
                 )
                 SELECT {CLAIM_COLUMNS}, r.next_start, r.next_seq FROM page_claims
                 LEFT JOIN roles r USING(id)
                 WHERE original_subject IN {MEMBERS} AND (?2 IS NULL OR provenance = ?2)
                 ORDER BY recorded_from, valid_from, id"
            ))?;
            let rows = statement.query_map(
                params![subject_id, provenance.map(|p| p.as_str())],
                |row| {
                    let mut claim = claim_from_row(row)?;
                    if let Some(end) = row.get::<_, Option<i64>>("next_start")? {
                        if end > claim.valid_from {
                            claim.valid_to = Some(end);
                        } else {
                            claim.recorded_to = row.get("next_seq")?;
                        }
                    }
                    Ok(claim)
                },
            )?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// The doc's as-of claim read for one subject: valid at `valid_as_of`,
    /// known at commit `known_seq`, with at least one supporting evidence row
    /// recorded by `known_seq` and not revoked.
    pub fn claims_as_of(
        &self,
        subject_id: &str,
        valid_as_of: i64,
        known_seq: i64,
    ) -> Result<Vec<Claim>, BrainError> {
        self.with_tx(|tx, _| {
            let members = crate::person_views::membership(
                "recorded_from <= ?3 AND (recorded_to IS NULL OR recorded_to > ?3)",
            );
            let mut stmt = tx.prepare(&format!(
                "{members}, target(page) AS (
                    SELECT coalesce((SELECT page FROM members WHERE id = ?1), ?1)
                 )
                 SELECT claims.*, (SELECT page FROM target) AS subject,
                        coalesce(o.page, claims.object_entity_id) AS object
                 FROM claims LEFT JOIN members o ON o.id = claims.object_entity_id
                 WHERE claims.subject_id IN (SELECT page FROM target UNION ALL
                     SELECT id FROM members WHERE page = (SELECT page FROM target))
                   AND valid_from <= ?2 AND (valid_to IS NULL OR ?2 < valid_to)
                   AND recorded_from <= ?3 AND (recorded_to IS NULL OR ?3 < recorded_to)
                   AND {VISIBLE_CLAIM_SUPPORT}
                 ORDER BY predicate, valid_from, recorded_from, claims.id"
            ))?;
            let mut claims = stmt
                .query_map(params![subject_id, valid_as_of, known_seq], |r| {
                    let mut claim = claim_from_row(r)?;
                    claim.subject_id = r.get("subject")?;
                    claim.object_entity_id = r.get("object")?;
                    Ok(claim)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let newest = claims
                .iter()
                .rfind(|c| c.predicate == ClaimPredicate::Role)
                .map(|c| c.id.clone());
            claims
                .retain(|c| c.predicate != ClaimPredicate::Role || Some(&c.id) == newest.as_ref());
            Ok(claims)
        })
    }

    /// One claim by id, including superseded and evidence-revoked rows.
    pub fn get_claim(&self, claim_id: &str) -> Result<Claim, BrainError> {
        self.with_tx(|tx, _| {
            tx.query_row(
                "SELECT * FROM page_claims WHERE id = ?1",
                [claim_id],
                claim_from_row,
            )
            .optional()?
            .ok_or_else(|| BrainError::NotFound(format!("claim {claim_id}")))
        })
    }

    /// All evidence rows of one claim, including contradicting ones.
    pub fn claim_evidence(&self, claim_id: &str) -> Result<Vec<ClaimEvidence>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(
                    "SELECT claim_id, event_id, source_span, polarity, recorded_seq, \
                     extractor_version FROM claim_evidence
                     WHERE claim_id = ?1 ORDER BY recorded_seq, event_id",
                )
                .map_err(BrainError::from)?
                .query_map(params![claim_id], evidence_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            Ok(rows)
        })
    }

    /// Whether the claim currently has at least one surviving supporting
    /// evidence row — the visibility rule the dossier, search, and as-of
    /// reads apply.
    pub fn claim_is_visible(&self, claim_id: &str, known_seq: i64) -> Result<bool, BrainError> {
        self.with_tx(|tx, _| visible_support_tx(tx, claim_id, known_seq))
    }

    /// The current head commit sequence, the `known_seq` of the present.
    pub fn current_seq(&self) -> Result<i64, BrainError> {
        self.with_tx(|tx, _| {
            let seq: i64 = tx
                .query_row("SELECT COALESCE(max(seq), 0) FROM commits", [], |row| {
                    row.get(0)
                })
                .map_err(BrainError::from)?;
            Ok(seq)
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

fn fetch_evidence_tx(
    tx: &Transaction<'_>,
    claim_id: &str,
    event_id: &str,
    span_json: &str,
) -> Result<Option<ClaimEvidence>, BrainError> {
    tx.query_row(
        "SELECT claim_id, event_id, source_span, polarity, recorded_seq, extractor_version \
         FROM claim_evidence WHERE claim_id = ?1 AND event_id = ?2 AND source_span = ?3",
        params![claim_id, event_id, span_json],
        evidence_from_row,
    )
    .optional()
    .map_err(BrainError::from)
}

fn canonical_object(
    tx: &rusqlite::Transaction<'_>,
    object: &mut Option<String>,
) -> Result<(), BrainError> {
    if let Some(id) = object {
        *id = crate::entities::resolve_redirect_tx(tx, id)?;
    }
    Ok(())
}
