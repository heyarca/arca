use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::{fetch_entity_tx, resolve_redirect_tx};
use crate::error::BrainError;
use crate::model::{Commit, Entity, EntityKind, NewEvent, WriteOutcome};
use crate::person_views::MEMBERS;
use crate::store::{BrainStore, TxContext};

// This independent, additive schema keeps the store readable by version 4 clients.
pub(crate) const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS person_alias_receipts_v1 (
  seq INTEGER PRIMARY KEY REFERENCES commits(seq),
  alias_id TEXT NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS aliases_by_event ON entity_aliases(source_event_id, entity_id);
CREATE INDEX IF NOT EXISTS signals_by_event ON relationship_signals(event_id, viewer_id, person_id);
CREATE INDEX IF NOT EXISTS claims_by_event ON claims(source_event_id);
CREATE INDEX IF NOT EXISTS signals_by_person ON relationship_signals(person_id,occurred_at);
CREATE INDEX IF NOT EXISTS aliases_by_entity ON entity_aliases(entity_id,kind);
CREATE INDEX IF NOT EXISTS active_claims_by_predicate ON claims(predicate,subject_id,id,valid_to)
  WHERE recorded_to IS NULL;
CREATE INDEX IF NOT EXISTS supporting_events ON claim_evidence(claim_id,event_id) WHERE polarity='supports';
";

pub(crate) fn promise_between(tx: &Transaction<'_>, a: &str, b: &str) -> Result<bool, BrainError> {
    Ok(tx.query_row(
        &format!("WITH a(id) AS {MEMBERS}, b(id) AS (SELECT ?2 UNION ALL SELECT id FROM redirects WHERE page = ?2)
           SELECT EXISTS(SELECT 1 FROM promises WHERE
               (promisor_id IN a AND beneficiary_id IN b) OR (promisor_id IN b AND beneficiary_id IN a))"),
        params![a, b],
        |row| row.get(0),
    )?)
}

fn touch_counterparts(
    tx: &Transaction<'_>,
    context: &mut TxContext,
    page: &str,
) -> Result<(), BrainError> {
    let mut stmt = tx.prepare(&format!(
        "WITH ids(id) AS {MEMBERS}
         SELECT beneficiary_id FROM promises WHERE promisor_id IN ids
         UNION SELECT promisor_id FROM promises WHERE beneficiary_id IN ids
         UNION SELECT viewer_id FROM page_signals WHERE original_person IN ids
         UNION SELECT person_id FROM page_signals WHERE original_viewer IN ids
         UNION SELECT subject_id FROM claims WHERE object_entity_id IN ids
         UNION SELECT object_entity_id FROM claims WHERE subject_id IN ids AND object_entity_id IS NOT NULL"
    ))?;
    for id in stmt.query_map([page], |r| r.get::<_, String>(0))? {
        context.touch(&id?);
    }
    Ok(())
}

impl BrainStore {
    /// Join two pages without altering any of their observations.
    pub fn merge_entities(
        &self,
        commit: &Commit,
        from_id: &str,
        to_id: &str,
        source_event_id: &str,
    ) -> Result<WriteOutcome<Entity>, BrainError> {
        self.merge_with_source(commit, from_id, to_id, |tx, _| {
            crate::events::fetch_event_tx(tx, source_event_id)?
                .map(|event| event.id)
                .ok_or_else(|| BrainError::NotFound(format!("event {source_event_id}")))
        })
    }

    pub fn merge_people_with_event(
        &self,
        commit: &Commit,
        from_id: &str,
        to_id: &str,
        event_commit: &Commit,
        event: NewEvent,
    ) -> Result<WriteOutcome<Entity>, BrainError> {
        self.merge_with_source(commit, from_id, to_id, |tx, context| {
            Ok(self
                .record_event_tx(tx, context, event_commit, event)?
                .value
                .id)
        })
    }

    fn merge_with_source(
        &self,
        commit: &Commit,
        from_id: &str,
        to_id: &str,
        source_event: impl FnOnce(&Transaction<'_>, &mut TxContext) -> Result<String, BrainError>,
    ) -> Result<WriteOutcome<Entity>, BrainError> {
        if from_id.trim().is_empty() || to_id.trim().is_empty() {
            return Err(BrainError::Invalid(
                "merge needs two entity ids".to_string(),
            ));
        }
        if from_id == to_id {
            return Err(BrainError::Invalid(
                "an entity cannot merge into itself".to_string(),
            ));
        }
        self.with_tx(|tx, context| {
            if fetch_entity_tx(tx, from_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {from_id}")));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            let resolved_to = resolve_redirect_tx(tx, to_id)?;
            if receipt.replayed {
                return match fetch_entity_tx(tx, &resolved_to)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but the merge target is missing",
                        commit.command_id
                    ))),
                };
            }
            if resolved_to == from_id {
                return Err(BrainError::Invalid("an entity cannot merge into itself".into()));
            }
            let existing_target: Option<String> = tx
                .query_row(
                    "SELECT to_id FROM entity_redirects WHERE from_id = ?1 AND recorded_to IS NULL",
                    params![from_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(BrainError::from)?;
            if let Some(target) = existing_target {
                if target == resolved_to {
                    let entity = fetch_entity_tx(tx, &resolved_to)?
                        .ok_or_else(|| BrainError::Internal("redirect target is missing".to_string()))?;
                    return Ok(WriteOutcome::existing(entity));
                }
                return Err(BrainError::Conflict(format!(
                    "entity {from_id} is already merged into {target}"
                )));
            }
            let source = fetch_entity_tx(tx, from_id)?.ok_or_else(|| BrainError::NotFound(format!("entity {from_id}")))?;
            let target = fetch_entity_tx(tx, &resolved_to)?.ok_or_else(|| BrainError::NotFound(format!("entity {resolved_to}")))?;
            if source.kind != EntityKind::Person || target.kind != EntityKind::Person {
                return Err(BrainError::Invalid("Only people can be joined.".into()));
            }

            if promise_between(tx, from_id, &resolved_to)? {
                return Err(BrainError::Conflict("These people have a promise between them.".into()));
            }
            let source_event_id = source_event(tx, context)?;
            context.record_commit(&receipt, commit);
            touch_counterparts(tx, context, from_id)?;
            tx.execute(
                "INSERT INTO entity_redirects (from_id, to_id, recorded_from, recorded_to, source_event_id, reversible)
                 VALUES (?1, ?2, ?3, NULL, ?4, 1)",
                params![from_id, resolved_to, receipt.seq, source_event_id],
            )
            .map_err(BrainError::from)?;

            context.touch(from_id);
            context.touch(&resolved_to);

            Ok(WriteOutcome::fresh(target))
        })
    }

    /// Undo one active join. When a survivor was subsequently joined, undo that join first.
    pub fn undo_person_merge(&self, commit: &Commit, id: &str, seq: i64) -> Result<(), BrainError> {
        self.with_tx(|tx, context| {
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(());
            }
            let id = resolve_redirect_tx(tx, id)?;
            let (from, to, closed): (String, String, Option<i64>) = tx.query_row(
                "SELECT from_id, to_id, recorded_to FROM entity_redirects WHERE recorded_from = ?1",
                [seq], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional()?.ok_or_else(|| BrainError::NotFound("person merge".into()))?;
            if closed.is_some() && id == to {
                return Ok(());
            }
            if resolve_redirect_tx(tx, &to)? != to {
                return Err(BrainError::Conflict(
                    "Undo the more recent join first.".into(),
                ));
            }
            if id != to || crate::person_reviews::latest_person_merge_tx(tx, &id)? != Some(seq) {
                return Err(BrainError::Conflict("This join has changed.".into()));
            }
            tx.execute(
                "UPDATE entity_redirects SET recorded_to = ?1 WHERE recorded_from = ?2",
                params![receipt.seq, seq],
            )?;
            touch_counterparts(tx, context, &from)?;
            context.touch(&from);
            context.touch(&to);
            Ok(())
        })
    }
}
