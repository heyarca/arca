//! Entities, aliases, and merges. A merge never deletes the merged-away id:
//! it leaves an open redirect row, moves the connected rows onto the
//! surviving entity.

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
            create_entity_tx(self, tx, context, commit, kind, &display_name, entity_id)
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
        let alias_id_for = |id: &str| {
            derived_id(
                "alias",
                &format!(
                    "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
                    id,
                    alias.kind.as_str(),
                    alias.namespace,
                    alias.lookup_key,
                    source_event_id
                ),
            )
        };
        self.with_tx(|tx, context| {
            let canonical = resolve_redirect_tx(tx, entity_id)?;
            let alias_id = alias_id_for(&canonical);
            let original_alias_id = alias_id_for(entity_id);
            let entity_id = canonical.as_str();
            if fetch_entity_tx(tx, entity_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {entity_id}")));
            }
            if crate::events::fetch_event_tx(tx, source_event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {source_event_id}")));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed
                && let Some(id) = tx
                    .query_row(
                        "SELECT alias_id FROM person_alias_receipts_v1 WHERE seq = ?1",
                        [receipt.seq],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?
            {
                return fetch_alias_tx(tx, &id)?
                    .map(WriteOutcome::existing)
                    .ok_or_else(|| BrainError::Internal("recorded alias is missing".into()));
            }
            let remember = |existing: Alias| -> Result<WriteOutcome<Alias>, BrainError> {
                if !receipt.replayed {
                    tx.execute(
                        "INSERT INTO person_alias_receipts_v1 VALUES (?1, ?2)",
                        params![receipt.seq, existing.id],
                    )?;
                }
                Ok(WriteOutcome::existing(existing))
            };
            if let Some(existing) = fetch_alias_tx(tx, &alias_id)? {
                return remember(existing);
            }
            if original_alias_id != alias_id
                && let Some(existing) = fetch_alias_tx(tx, &original_alias_id)?
                && existing.entity_id == entity_id
            {
                return remember(existing);
            }
            if receipt.replayed {
                return Err(BrainError::Internal(format!(
                    "commit {} replayed but its alias is missing",
                    commit.command_id
                )));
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
                        return remember(existing);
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
            tx.execute(
                "INSERT INTO person_alias_receipts_v1 VALUES (?1, ?2)",
                params![receipt.seq, alias_id],
            )?;
            context.touch(entity_id);
            let stored = fetch_alias_tx(tx, &alias_id)?
                .ok_or_else(|| BrainError::Internal("inserted alias is missing".to_string()))?;
            Ok(WriteOutcome::fresh(stored))
        })
    }

    /// All aliases bound to one entity.
    pub fn list_aliases(&self, entity_id: &str) -> Result<Vec<Alias>, BrainError> {
        self.with_tx(|tx, _| list_aliases_tx(tx, &resolve_redirect_tx(tx, entity_id)?))
    }

    /// Follow open redirects to the surviving id.
    pub fn canonical_id(&self, id: &str) -> Result<String, BrainError> {
        self.with_tx(|tx, _| resolve_redirect_tx(tx, id))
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

fn create_entity_tx(
    store: &BrainStore,
    tx: &Transaction<'_>,
    context: &mut crate::store::TxContext,
    commit: &Commit,
    kind: EntityKind,
    display_name: &str,
    entity_id: String,
) -> Result<WriteOutcome<Entity>, BrainError> {
    let receipt = store.record_commit_tx(tx, context, commit)?;
    if receipt.replayed {
        return match fetch_entity_tx(tx, &resolve_redirect_tx(tx, &entity_id)?)? {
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
    insert_entity_fts_tx(tx, &entity_id, display_name)?;
    context.touch(&entity_id);
    Ok(WriteOutcome::fresh(Entity {
        id: entity_id,
        kind,
        display_name: display_name.to_owned(),
        created_seq: receipt.seq,
    }))
}

pub fn person_name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl BrainStore {
    /// A uniquely bound active email, following current person redirects.
    pub fn person_id_by_email(&self, email: &str) -> Result<Option<String>, BrainError> {
        let email = email.trim().to_lowercase();
        if email.is_empty() {
            return Ok(None);
        }
        self.with_tx(|tx, _| {
            let ids = active_email_ids(tx, &email)?;
            let [id] = ids.as_slice() else {
                return Ok(None);
            };
            Ok(fetch_entity_tx(tx, id)?
                .filter(|entity| entity.kind == EntityKind::Person)
                .map(|entity| entity.id))
        })
    }

    /// Resolve both meeting and chat observations through the same identity directory.
    /// An email distinguishes namesakes. An ambiguous name gets its own name-only page.
    pub fn resolve_person(
        &self,
        commit: &Commit,
        name: &str,
        email: Option<&str>,
        owner: (&str, bool),
        observation: Option<(&str, &str, i64)>,
    ) -> Result<Entity, BrainError> {
        let key = person_name_key(name);
        let email = email
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
        if key.is_empty() {
            return Err(BrainError::Invalid("A person needs a name.".into()));
        }
        self.with_tx(|tx, context| {
            let entity = if let Some(entity) = find_person(tx, name, &key, email.as_deref(), owner, observation.map(|o| o.0))? {
                entity
            } else {
                let id = derived_id("entity", &format!("{}\u{1f}{}", commit.device_id, commit.command_id));
                create_entity_tx(self, tx, context, commit, EntityKind::Person, name.trim(), id)?.value
            };
            if let (Some(email), Some((_, source, observed_at))) = (&email, observation) {
                let alias_id = derived_id("alias", &format!("meeting-email\u{1f}{email}\u{1f}{source}"));
                let changed = tx.execute(
                    "INSERT INTO entity_aliases (id, entity_id, kind, namespace, lookup_key, verified, valid_from, valid_to, source_event_id)
                     VALUES (?1, ?2, 'email', 'meeting', ?3, 0, ?4, NULL, ?5) ON CONFLICT(id) DO NOTHING",
                    params![alias_id, entity.id, email, observed_at, source],
                )?;
                // Alias-only writes also advance Memory's sequence and notify subscribers.
                if changed != 0 {
                    let alias_commit = Commit::new("person-email", &alias_id, &alias_id);
                    self.record_commit_tx(tx, context, &alias_commit)?;
                    context.touch(&entity.id);
                }
            }
            Ok(entity)
        })
    }
}

fn find_person(
    tx: &Transaction<'_>,
    name: &str,
    key: &str,
    email: Option<&str>,
    owner: (&str, bool),
    saved: Option<&str>,
) -> Result<Option<Entity>, BrainError> {
    if let Some(email) = email {
        let ids = active_email_ids(tx, email)?;
        if let [id] = ids.as_slice()
            && let Some(entity) = fetch_entity_tx(tx, id)?
            && entity.kind == EntityKind::Person
        {
            return Ok(Some(entity));
        }
    }
    if owner.1 && email.is_none() {
        return fetch_entity_tx(tx, owner.0);
    }
    if let Some(saved) = saved.filter(|id| !id.is_empty()) {
        let id = resolve_redirect_tx(tx, saved)?;
        if let Some(entity) = fetch_entity_tx(tx, &id)?
            && entity.kind == EntityKind::Person
            && (email.is_none() || compatible_email(tx, &id, email)?)
        {
            return Ok(Some(entity));
        }
    }
    let mut statement = tx.prepare(
        "SELECT id, kind, display_name, created_seq FROM entities WHERE kind = 'person' ORDER BY created_seq",
    )?;
    let mut matches = std::collections::BTreeMap::new();
    for row in statement.query_map([], entity_from_row)? {
        let row = row?;
        if person_name_key(&row.display_name) == key {
            let id = resolve_redirect_tx(tx, &row.id)?;
            if row.id != owner.0 {
                matches.insert(id, row);
            }
        }
    }
    let mut aliases = tx.prepare(
        "SELECT entity_id, lookup_key FROM entity_aliases a WHERE kind = 'name'
         AND valid_from <= ?1 AND (valid_to IS NULL OR valid_to > ?1)
         AND NOT EXISTS (SELECT 1 FROM event_revocations r WHERE r.event_id = a.source_event_id)",
    )?;
    for alias in aliases.query_map([crate::store::now_ms()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (id, name) = alias?;
        if person_name_key(&name) == key {
            let canonical = resolve_redirect_tx(tx, &id)?;
            if let Some(entity) = fetch_entity_tx(tx, &canonical)?
                && entity.kind == EntityKind::Person
            {
                matches.insert(canonical, entity);
            }
        }
    }
    let exact: Vec<_> = matches
        .iter()
        .filter(|(_, row)| row.display_name.trim() == name.trim())
        .collect();
    let selected = match (matches.len(), exact.as_slice()) {
        (1, _) => matches.first_key_value().map(|(id, _)| id),
        (_, [(id, _)]) if email.is_none() => Some(*id),
        _ => None,
    };
    if let Some(id) = selected
        && (email.is_none() || compatible_email(tx, id, email)?)
    {
        // Case can disambiguate legacy name-only entries, never email-bound namesakes.
        let mut has_email = false;
        if matches.len() > 1 {
            for candidate in matches.keys() {
                has_email |= !compatible_email(tx, candidate, None)?;
            }
        }
        if !has_email {
            return fetch_entity_tx(tx, id);
        }
    }
    Ok(None)
}

fn active_email_ids(tx: &Transaction<'_>, email: &str) -> Result<Vec<String>, BrainError> {
    let raw = tx
        .prepare(
            "SELECT DISTINCT entity_id FROM entity_aliases a
         WHERE kind = 'email' AND lower(lookup_key) = ?1 AND valid_from <= ?2
           AND (valid_to IS NULL OR valid_to > ?2)
           AND NOT EXISTS (SELECT 1 FROM event_revocations r WHERE r.event_id = a.source_event_id)",
        )?
        .query_map(params![email, crate::store::now_ms()], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut ids = raw
        .iter()
        .map(|id| resolve_redirect_tx(tx, id))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn compatible_email(
    tx: &Transaction<'_>,
    entity: &str,
    email: Option<&str>,
) -> Result<bool, BrainError> {
    let aliases = active_emails(tx, entity)?;
    Ok(aliases.is_empty() || email.is_some_and(|email| aliases.iter().any(|a| a == email)))
}

pub(crate) fn active_emails(tx: &Transaction<'_>, entity: &str) -> Result<Vec<String>, BrainError> {
    let mut stmt = tx.prepare(
        "SELECT lower(lookup_key) FROM entity_aliases a WHERE entity_id = ?1
         AND kind = 'email' AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)
         AND NOT EXISTS (SELECT 1 FROM event_revocations r WHERE r.event_id = a.source_event_id)",
    )?;
    Ok(stmt
        .query_map(params![entity, crate::store::now_ms()], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}
