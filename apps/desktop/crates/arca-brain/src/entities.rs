//! Entities, aliases, and merges. A merge never deletes the merged-away id:
//! it leaves an open redirect row, moves the connected rows onto the
//! surviving entity, and drops the merged display name from search.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::MERGE_MAX_REDIRECT_DEPTH;
use crate::error::BrainError;
use crate::model::{Alias, Commit, Entity, EntityKind, NewAlias, WriteOutcome, derived_id};
use crate::store::{BrainStore, bad_stored};

pub(crate) const ENTITY_COLUMNS: &str = "id, kind, display_name, created_seq";
const ALIAS_COLUMNS: &str = "id, entity_id, kind, namespace, lookup_key, verified, valid_from, \
     valid_to, source_event_id";

pub(crate) fn entity_from_row(row: &rusqlite::Row<'_>) -> Result<Entity, rusqlite::Error> {
    let kind_text: String = row.get("kind")?;
    Ok(Entity {
        id: row.get("id")?,
        kind: EntityKind::from_db(&kind_text).map_err(|error| bad_stored(1, error))?,
        display_name: row.get("display_name")?,
        created_seq: row.get("created_seq")?,
    })
}

pub(crate) fn fetch_entity_tx(
    tx: &Transaction<'_>,
    entity_id: &str,
) -> Result<Option<Entity>, BrainError> {
    let statement = format!("SELECT {ENTITY_COLUMNS} FROM entities WHERE id = ?1");
    tx.query_row(&statement, params![entity_id], entity_from_row)
        .optional()
        .map_err(BrainError::from)
}

fn alias_from_row(row: &rusqlite::Row<'_>) -> Result<Alias, rusqlite::Error> {
    let kind_text: String = row.get("kind")?;
    Ok(Alias {
        id: row.get("id")?,
        entity_id: row.get("entity_id")?,
        kind: crate::model::AliasKind::from_db(&kind_text).map_err(|error| bad_stored(2, error))?,
        namespace: row.get("namespace")?,
        lookup_key: row.get("lookup_key")?,
        verified: row.get::<_, i64>("verified")? != 0,
        valid_from: row.get("valid_from")?,
        valid_to: row.get("valid_to")?,
        source_event_id: row.get("source_event_id")?,
    })
}

pub(crate) fn list_aliases_tx(
    tx: &Transaction<'_>,
    entity_id: &str,
) -> Result<Vec<Alias>, BrainError> {
    let statement = format!(
        "SELECT {ALIAS_COLUMNS} FROM entity_aliases WHERE entity_id = ?1 \
         ORDER BY kind, namespace, lookup_key, id"
    );
    let aliases = tx
        .prepare(&statement)
        .map_err(BrainError::from)?
        .query_map(params![entity_id], alias_from_row)
        .map_err(BrainError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(BrainError::from)?;
    Ok(aliases)
}

/// Follow open redirects to the terminal entity id.
pub(crate) fn resolve_redirect_tx(tx: &Transaction<'_>, start: &str) -> Result<String, BrainError> {
    let mut current = start.to_string();
    for _ in 0..MERGE_MAX_REDIRECT_DEPTH {
        let target: Option<String> = tx
            .query_row(
                "SELECT to_id FROM entity_redirects WHERE from_id = ?1 AND recorded_to IS NULL",
                params![current],
                |row| row.get(0),
            )
            .optional()
            .map_err(BrainError::from)?;
        match target {
            None => return Ok(current),
            Some(next) if next == current => {
                return Err(BrainError::Internal(format!(
                    "redirect cycle at entity {current}"
                )));
            }
            Some(next) => current = next,
        }
    }
    Err(BrainError::Internal(format!(
        "redirect chain from entity {start} exceeds {MERGE_MAX_REDIRECT_DEPTH} steps"
    )))
}

/// Keep the entity display name searchable through the FTS index.
pub(crate) fn insert_entity_fts_tx(
    tx: &Transaction<'_>,
    entity_id: &str,
    display_name: &str,
) -> Result<(), BrainError> {
    tx.execute(
        "INSERT INTO entity_fts (body, entity_id) VALUES (?1, ?2)",
        params![display_name, entity_id],
    )
    .map_err(BrainError::from)?;
    Ok(())
}

fn remove_entity_fts_tx(tx: &Transaction<'_>, entity_id: &str) -> Result<(), BrainError> {
    let row: Option<i64> = tx
        .query_row(
            "SELECT rowid FROM entity_fts WHERE entity_id = ?1",
            params![entity_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(BrainError::from)?;
    if let Some(fts_rowid) = row {
        tx.execute(
            "DELETE FROM entity_fts WHERE rowid = ?1",
            params![fts_rowid],
        )
        .map_err(BrainError::from)?;
    }
    Ok(())
}

fn validate_alias_input(alias: &NewAlias) -> Result<(), BrainError> {
    if alias.namespace.trim().is_empty() {
        return Err(BrainError::Invalid(
            "alias namespace must not be empty".to_string(),
        ));
    }
    if alias.lookup_key.trim().is_empty() {
        return Err(BrainError::Invalid(
            "alias lookup_key must not be empty".to_string(),
        ));
    }
    if alias.verified && !alias.kind.can_be_verified() {
        return Err(BrainError::Invalid(format!(
            "alias kind {} cannot be verified; only email, phone, and handle can",
            alias.kind.as_str()
        )));
    }
    if let Some(valid_to) = alias.valid_to
        && valid_to <= alias.valid_from
    {
        return Err(BrainError::Invalid(
            "alias validity must end after it starts".to_string(),
        ));
    }
    Ok(())
}

impl BrainStore {
    /// Create an entity. Replaying the same commit returns the entity the
    /// first execution created.
    pub fn create_entity(
        &self,
        commit: &Commit,
        kind: EntityKind,
        display_name: &str,
    ) -> Result<WriteOutcome<Entity>, BrainError> {
        let display_name = display_name.trim().to_string();
        if display_name.is_empty() {
            return Err(BrainError::Invalid(
                "display_name must not be empty".to_string(),
            ));
        }
        let entity_id = derived_id(
            "entity",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        self.with_tx(|tx, context| {
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match fetch_entity_tx(tx, &entity_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its entity is missing",
                        commit.command_id
                    ))),
                };
            }
            tx.execute(
                "INSERT INTO entities (id, kind, display_name, created_seq) VALUES (?1, ?2, ?3, ?4)",
                params![entity_id, kind.as_str(), display_name, receipt.seq],
            )
            .map_err(BrainError::from)?;
            insert_entity_fts_tx(tx, &entity_id, &display_name)?;
            context.touch(&entity_id);
            Ok(WriteOutcome::fresh(Entity {
                id: entity_id,
                kind,
                display_name,
                created_seq: receipt.seq,
            }))
        })
    }

    /// Bind an alias to an entity over a validity interval, citing the event
    /// it was observed in. A verified identity may only be actively bound to
    /// one entity; rebinding the same identity to another entity is a
    /// conflict.
    pub fn add_alias(
        &self,
        commit: &Commit,
        entity_id: &str,
        alias: NewAlias,
        source_event_id: &str,
    ) -> Result<WriteOutcome<Alias>, BrainError> {
        validate_alias_input(&alias)?;
        let alias_id = derived_id(
            "alias",
            &format!(
                "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
                entity_id,
                alias.kind.as_str(),
                alias.namespace,
                alias.lookup_key,
                source_event_id
            ),
        );
        self.with_tx(|tx, context| {
            if fetch_entity_tx(tx, entity_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {entity_id}")));
            }
            if crate::events::fetch_event_tx(tx, source_event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {source_event_id}")));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return match fetch_alias_tx(tx, &alias_id)? {
                    Some(existing) => Ok(WriteOutcome::existing(existing)),
                    None => Err(BrainError::Internal(format!(
                        "commit {} replayed but its alias is missing",
                        commit.command_id
                    ))),
                };
            }
            if let Some(existing) = fetch_alias_tx(tx, &alias_id)? {
                return Ok(WriteOutcome::existing(existing));
            }
            if alias.verified && alias.valid_to.is_none() {
                let holder: Option<String> = tx
                    .query_row(
                        "SELECT entity_id FROM entity_aliases
                         WHERE kind = ?1 AND namespace = ?2 AND lookup_key = ?3
                           AND verified = 1 AND valid_to IS NULL LIMIT 1",
                        params![alias.kind.as_str(), alias.namespace, alias.lookup_key],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(BrainError::from)?;
                match holder {
                    Some(holder) if holder == entity_id => {
                        let existing = fetch_alias_by_identity_tx(
                            tx,
                            entity_id,
                            alias.kind.as_str(),
                            &alias.namespace,
                            &alias.lookup_key,
                        )?
                        .ok_or_else(|| {
                            BrainError::Internal(format!(
                                "verified alias already bound to {entity_id} but its row is missing"
                            ))
                        })?;
                        return Ok(WriteOutcome::existing(existing));
                    }
                    Some(holder) => {
                        return Err(BrainError::Conflict(format!(
                            "verified {} identity {} is already bound to entity {}",
                            alias.kind.as_str(),
                            alias.lookup_key,
                            holder
                        )));
                    }
                    None => {}
                }
            }
            tx.execute(
                &format!(
                    "INSERT INTO entity_aliases ({ALIAS_COLUMNS}) VALUES \
                     (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
                ),
                params![
                    alias_id,
                    entity_id,
                    alias.kind.as_str(),
                    alias.namespace,
                    alias.lookup_key,
                    i64::from(alias.verified),
                    alias.valid_from,
                    alias.valid_to,
                    source_event_id
                ],
            )
            .map_err(BrainError::from)?;
            context.touch(entity_id);
            let stored = fetch_alias_tx(tx, &alias_id)?
                .ok_or_else(|| BrainError::Internal("inserted alias is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// All aliases bound to one entity.
    pub fn list_aliases(&self, entity_id: &str) -> Result<Vec<Alias>, BrainError> {
        self.with_tx(|tx, _| list_aliases_tx(tx, entity_id))
    }

    /// Merge one entity into another. The merged id keeps an open redirect
    /// row, and its aliases, event links, claims, signals, and promises move
    /// to the surviving entity. A pending promise between the two sides
    /// becomes meaningless after the merge and is canceled; give/take
    /// signals between the two sides are removed because neither column
    /// combination remains valid.
    pub fn merge_entities(
        &self,
        commit: &Commit,
        from_id: &str,
        to_id: &str,
        source_event_id: &str,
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
            if crate::events::fetch_event_tx(tx, source_event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {source_event_id}")));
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
            if fetch_entity_tx(tx, &resolved_to)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {resolved_to}")));
            }

            // A promise between the two sides collapses after the move, and
            // the ledger has no retraction status: the merged pair is
            // re-derived without it, so the promise and its history go away
            // with the merge commit recorded in the redirect.
            tx.execute(
                "DELETE FROM promise_history WHERE promise_id IN (
                   SELECT id FROM promises
                   WHERE (promisor_id = ?1 AND beneficiary_id = ?2)
                      OR (promisor_id = ?2 AND beneficiary_id = ?1)
                 )",
                params![from_id, resolved_to],
            )
            .map_err(BrainError::from)?;
            tx.execute(
                "DELETE FROM promises
                 WHERE (promisor_id = ?1 AND beneficiary_id = ?2)
                    OR (promisor_id = ?2 AND beneficiary_id = ?1)",
                params![from_id, resolved_to],
            )
            .map_err(BrainError::from)?;
            // Contact between the two sides has no valid direction after the move.
            tx.execute(
                "DELETE FROM relationship_signals
                 WHERE (viewer_id = ?1 AND person_id = ?2) OR (viewer_id = ?2 AND person_id = ?1)",
                params![from_id, resolved_to],
            )
            .map_err(BrainError::from)?;

            for alias in list_aliases_tx(tx, from_id)? {
                if alias.verified && alias.valid_to.is_none() {
                    let duplicate = tx
                        .query_row(
                            "SELECT 1 FROM entity_aliases
                             WHERE entity_id = ?1 AND kind = ?2 AND namespace = ?3
                               AND lookup_key = ?4 AND verified = 1 AND valid_to IS NULL LIMIT 1",
                            params![resolved_to, alias.kind.as_str(), alias.namespace, alias.lookup_key],
                            |row| row.get::<_, i64>(0),
                        )
                        .optional()
                        .map_err(BrainError::from)?;
                    if duplicate.is_some() {
                        tx.execute("DELETE FROM entity_aliases WHERE id = ?1", params![alias.id])
                            .map_err(BrainError::from)?;
                        continue;
                    }
                }
                tx.execute(
                    "UPDATE entity_aliases SET entity_id = ?1 WHERE id = ?2",
                    params![resolved_to, alias.id],
                )
                .map_err(BrainError::from)?;
            }

            tx.execute(
                "INSERT OR IGNORE INTO event_entities (event_id, entity_id, role)
                 SELECT event_id, ?1, role FROM event_entities WHERE entity_id = ?2",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;
            tx.execute(
                "DELETE FROM event_entities WHERE entity_id = ?1",
                params![from_id],
            )
            .map_err(BrainError::from)?;

            tx.execute(
                "UPDATE claims SET subject_id = ?1 WHERE subject_id = ?2",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;
            tx.execute(
                "UPDATE claims SET object_entity_id = ?1 WHERE object_entity_id = ?2",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;

            tx.execute(
                "UPDATE relationship_signals SET person_id = ?1 WHERE person_id = ?2",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;
            tx.execute(
                "UPDATE relationship_signals SET viewer_id = ?1 WHERE viewer_id = ?2",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;

            tx.execute(
                "UPDATE promises SET beneficiary_id = ?1 WHERE beneficiary_id = ?2 AND promisor_id <> ?1",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;
            tx.execute(
                "UPDATE promises SET promisor_id = ?1 WHERE promisor_id = ?2 AND beneficiary_id <> ?1",
                params![resolved_to, from_id],
            )
            .map_err(BrainError::from)?;

            tx.execute(
                "INSERT INTO entity_redirects (from_id, to_id, recorded_from, recorded_to, source_event_id)
                 VALUES (?1, ?2, ?3, NULL, ?4)",
                params![from_id, resolved_to, receipt.seq, source_event_id],
            )
            .map_err(BrainError::from)?;
            remove_entity_fts_tx(tx, from_id)?;
            context.touch(from_id);
            context.touch(&resolved_to);

            let target = fetch_entity_tx(tx, &resolved_to)?
                .ok_or_else(|| BrainError::Internal("merge target is missing".to_string()))?;
            Ok(WriteOutcome::fresh(target))
        })
    }

    /// Resolve saved participant IDs that predate a merge.
    pub fn canonical_id(&self, id: &str) -> Result<String, BrainError> {
        self.with_tx(|tx, _| resolve_redirect_tx(tx, id))
    }

    /// Every person entity that has not been merged away.
    pub fn list_people(&self) -> Result<Vec<Entity>, BrainError> {
        self.with_tx(|tx, _| {
            let entities = tx
                .prepare(&format!(
                    "SELECT {ENTITY_COLUMNS} FROM entities
                     WHERE kind = 'person'
                       AND NOT EXISTS (
                         SELECT 1 FROM entity_redirects r
                         WHERE r.from_id = entities.id AND r.recorded_to IS NULL
                       )
                     ORDER BY display_name, id"
                ))
                .map_err(BrainError::from)?
                .query_map([], entity_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            Ok(entities)
        })
    }
}

fn fetch_alias_tx(tx: &Transaction<'_>, alias_id: &str) -> Result<Option<Alias>, BrainError> {
    let statement = format!("SELECT {ALIAS_COLUMNS} FROM entity_aliases WHERE id = ?1");
    tx.query_row(&statement, params![alias_id], alias_from_row)
        .optional()
        .map_err(BrainError::from)
}

fn fetch_alias_by_identity_tx(
    tx: &Transaction<'_>,
    entity_id: &str,
    kind: &str,
    namespace: &str,
    lookup_key: &str,
) -> Result<Option<Alias>, BrainError> {
    tx.query_row(
        "SELECT id, entity_id, kind, namespace, lookup_key, verified, valid_from, valid_to, \
         source_event_id FROM entity_aliases
         WHERE entity_id = ?1 AND kind = ?2 AND namespace = ?3 AND lookup_key = ?4
           AND verified = 1 AND valid_to IS NULL LIMIT 1",
        params![entity_id, kind, namespace, lookup_key],
        alias_from_row,
    )
    .optional()
    .map_err(BrainError::from)
}
