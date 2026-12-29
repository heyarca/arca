use rusqlite::{OptionalExtension, Transaction, params};

use crate::entities::{fetch_entity_tx, resolve_redirect_tx};
use crate::error::BrainError;
use crate::model::{Commit, Entity, EntityKind, NewEvent, WriteOutcome};
use crate::store::{BrainStore, TxContext};

// This independent, additive schema keeps the store readable by version 4 clients.
pub(crate) const SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS person_merge_moves_v1 (
  seq INTEGER PRIMARY KEY REFERENCES commits(seq),
  moves TEXT NOT NULL CHECK(json_valid(moves))
) STRICT;
";

// A link has a composite key. Track independent observations after a move so
// undo can keep the survivor’s link when a later write reused that key.
pub(crate) const LINK_SCHEMA_V1: &str = "
CREATE TABLE IF NOT EXISTS person_merge_link_observations_v1 (
  entity_id TEXT NOT NULL REFERENCES entities(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  role TEXT NOT NULL,
  seq INTEGER NOT NULL REFERENCES commits(seq),
  PRIMARY KEY(entity_id, event_id, role)
) STRICT;
";

const COLUMNS: [(&str, &str, &str); 7] = [
    ("entity_aliases", "entity_id", "id"),
    ("claims", "subject_id", "id"),
    ("claims", "object_entity_id", "id"),
    ("promises", "promisor_id", "id"),
    ("promises", "beneficiary_id", "id"),
    ("relationship_signals", "viewer_id", "rowid"),
    ("relationship_signals", "person_id", "rowid"),
];

fn record_moves(tx: &Transaction<'_>, seq: i64, from: &str, to: &str) -> Result<(), BrainError> {
    let mut moves = Vec::new();
    for (table, column, key) in COLUMNS {
        let ids: String = tx.query_row(
            &format!("SELECT json_group_array({key}) FROM {table} WHERE {column} = ?1"),
            [from],
            |row| row.get(0),
        )?;
        moves.push(serde_json::from_str::<serde_json::Value>(&ids)?);
        tx.execute(
            &format!("UPDATE {table} SET {column} = ?1 WHERE {column} = ?2"),
            params![to, from],
        )?;
    }
    let links: String = tx.query_row(
        "SELECT json_group_array(json_array(source.event_id, source.role, EXISTS(
           SELECT 1 FROM event_entities target WHERE target.event_id = source.event_id
             AND target.role = source.role AND target.entity_id = ?2)))
         FROM event_entities source WHERE source.entity_id = ?1",
        params![from, to],
        |row| row.get(0),
    )?;
    moves.push(serde_json::from_str(&links)?);
    tx.execute(
        "INSERT INTO person_merge_moves_v1 VALUES (?1, ?2)",
        params![seq, serde_json::to_string(&moves)?],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO event_entities (event_id, entity_id, role)
         SELECT event_id, ?1, role FROM event_entities WHERE entity_id = ?2",
        params![to, from],
    )?;
    tx.execute("DELETE FROM event_entities WHERE entity_id = ?1", [from])?;
    Ok(())
}

impl BrainStore {
    /// Move a person’s records in a transaction and retain the information needed to undo.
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

            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM promises WHERE
                    (promisor_id = ?1 AND beneficiary_id = ?2) OR
                    (promisor_id = ?2 AND beneficiary_id = ?1))",
                params![from_id, resolved_to], |row| row.get::<_, bool>(0),
            )? {
                return Err(BrainError::Conflict("These people have a promise between them.".into()));
            }
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM relationship_signals a WHERE
                     (a.viewer_id = ?1 AND a.person_id = ?2) OR
                     (a.viewer_id = ?2 AND a.person_id = ?1) OR
                     ((a.viewer_id = ?1 OR a.person_id = ?1) AND EXISTS (
                        SELECT 1 FROM relationship_signals b
                        WHERE b.viewer_id = CASE WHEN a.viewer_id = ?1 THEN ?2 ELSE a.viewer_id END
                          AND b.person_id = CASE WHEN a.person_id = ?1 THEN ?2 ELSE a.person_id END
                          AND b.kind = a.kind AND b.event_id = a.event_id)))",
                params![from_id, resolved_to], |row| row.get::<_, bool>(0),
            )? {
                return Err(BrainError::Conflict("These people have overlapping relationship records.".into()));
            }
            let source_event_id = source_event(tx, context)?;
            record_moves(tx, receipt.seq, from_id, &resolved_to)?;
            tx.execute(
                "INSERT INTO entity_redirects (from_id, to_id, recorded_from, recorded_to, source_event_id)
                 VALUES (?1, ?2, ?3, NULL, ?4)",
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
            if crate::person_reviews::latest_person_merge_tx(tx, &id)? != Some(seq) {
                return Err(BrainError::Conflict("This join has changed.".into()));
            }
            let (from, to, moves): (String, String, String) = tx.query_row(
                "SELECT from_id, to_id, moves FROM entity_redirects
                 JOIN person_merge_moves_v1 ON seq = recorded_from
                 WHERE recorded_from = ?1 AND recorded_to IS NULL",
                [seq], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional()?.ok_or_else(|| BrainError::NotFound("active person merge".into()))?;
            if resolve_redirect_tx(tx, &to)? != to {
                return Err(BrainError::Conflict("Undo the more recent join first.".into()));
            }
            let moves: Vec<serde_json::Value> = serde_json::from_str(&moves)?;
            for ((table, column, key), ids) in COLUMNS.into_iter().zip(&moves) {
                tx.execute(
                    &format!("UPDATE {table} SET {column} = ?1 WHERE {column} = ?2
                              AND {key} IN (SELECT value FROM json_each(?3))"),
                    params![from, to, ids.to_string()],
                )?;
            }
            for (event, role, shared) in serde_json::from_value::<Vec<(String, String, i64)>>(moves[COLUMNS.len()].clone())? {
                tx.execute(
                    "INSERT OR IGNORE INTO event_entities SELECT event_id, ?1, role FROM event_entities
                     WHERE event_id = ?2 AND entity_id = ?3 AND role = ?4",
                    params![from, event, to, role],
                )?;
                if shared == 0 && !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM person_merge_link_observations_v1
                     WHERE entity_id = ?1 AND event_id = ?2 AND role = ?3 AND seq > ?4)",
                    params![to, event, role, seq], |r| r.get::<_, bool>(0),
                )? {
                    tx.execute(
                        "DELETE FROM event_entities WHERE event_id = ?1 AND entity_id = ?2 AND role = ?3",
                        params![event, to, role],
                    )?;
                }
            }
            tx.execute("UPDATE entity_redirects SET recorded_to = ?1 WHERE recorded_from = ?2", params![receipt.seq, seq])?;
            context.touch(&from);
            context.touch(&to);
            Ok(())
        })
    }
}
