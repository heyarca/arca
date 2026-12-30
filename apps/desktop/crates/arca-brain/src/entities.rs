//! People keep their own rows. Reads group them by the open redirects.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::error::BrainError;
use crate::model::{Alias, Commit, Entity, EntityKind, NewAlias, WriteOutcome, derived_id};
use crate::person_views::MEMBERS;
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
        "SELECT {ALIAS_COLUMNS} FROM page_aliases WHERE original_entity IN {MEMBERS} \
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
    // Most ids have no redirect. Preserve callers' handling of unknown ids.
    if !tx
        .prepare_cached(
            "SELECT 1 FROM entity_redirects WHERE from_id = ?1 AND recorded_to IS NULL",
        )?
        .exists([start])?
    {
        return Ok(start.to_owned());
    }
    tx.query_row("SELECT page FROM redirects WHERE id = ?1", [start], |row| {
        row.get(0)
    })
    .optional()?
    .ok_or_else(|| BrainError::Internal(format!("invalid redirect chain from entity {start}")))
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
                let mut alias = fetch_alias_tx(tx, &id)?
                    .ok_or_else(|| BrainError::Internal("recorded alias is missing".into()))?;
                alias.entity_id = resolve_redirect_tx(tx, &alias.entity_id)?;
                return Ok(WriteOutcome::existing(alias));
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
                    Some(holder) if resolve_redirect_tx(tx, &holder)? == entity_id => {
                        let existing = fetch_alias_by_identity_tx(
                            tx,
                            &holder,
                            alias.kind.as_str(),
                            &alias.namespace,
                            &alias.lookup_key,
                        )?
                        .ok_or_else(|| {
                            BrainError::Internal(format!(
                                "verified alias already bound to {entity_id} but its row is missing"
                            ))
                        })?;
                        return remember(Alias {
                            entity_id: entity_id.to_owned(),
                            ..existing
                        });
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

/// A meeting row keeps its identity through edits and page joins.
#[derive(Clone, Copy)]
pub struct MeetingPerson<'a> {
    pub saved: Option<&'a str>,
    pub row: &'a str,
    pub event: &'a str,
    pub at: i64,
}

#[derive(PartialEq, Eq)]
pub enum PersonLookup {
    Known(String),
    Ambiguous,
    Absent,
}

enum PersonMatch {
    Found(Entity),
    Ambiguous,
    Unknown,
}

impl BrainStore {
    /// An observed email must match an active alias on the current person page.
    pub fn person_by_confirmed_email(
        &self,
        name: &str,
        email: &str,
        owner_id: &str,
    ) -> Result<Option<String>, BrainError> {
        let email = email.trim().to_lowercase();
        if email.is_empty() {
            return Ok(None);
        }
        self.with_tx(|tx, _| {
            Ok(
                match find_person(
                    tx,
                    name,
                    &person_name_key(name),
                    Some(&email),
                    (owner_id, false),
                    None,
                )? {
                    PersonMatch::Found(person) => Some(person.id),
                    _ => None,
                },
            )
        })
    }

    /// Resolve a name without creating a page.
    pub fn person_by_name(
        &self,
        name: &str,
        owner: (&str, bool),
    ) -> Result<PersonLookup, BrainError> {
        let key = person_name_key(name);
        self.with_tx(|tx, _| {
            Ok(match find_person(tx, name, &key, None, owner, None)? {
                PersonMatch::Found(person) => PersonLookup::Known(person.id),
                PersonMatch::Ambiguous => PersonLookup::Ambiguous,
                PersonMatch::Unknown => PersonLookup::Absent,
            })
        })
    }

    /// Check matching pages, allowing the caller to recognize how a bare roster page was made.
    pub fn other_person_matches_name(
        &self,
        owner: &str,
        matches_name: impl Fn(&str) -> bool,
        transcript_origin: impl Fn(&str, &str, &str, &str, &str) -> bool,
    ) -> Result<bool, BrainError> {
        self.with_tx(|tx, _| {
            let at = crate::store::now_ms();
            let mut aliases = tx.prepare(
                "SELECT a.lookup_key FROM page_aliases a JOIN entities e ON e.id = a.entity_id
                 WHERE e.kind = 'person' AND e.id <> ?1 AND a.kind = 'name'
                 AND a.valid_from <= ?2 AND (a.valid_to IS NULL OR a.valid_to > ?2)",
            )?;
            for name in aliases.query_map(params![owner, at], |r| r.get::<_, String>(0))? {
                if matches_name(&name?) {
                    return Ok(true);
                }
            }

            let mut people = tx.prepare(
                "SELECT p.page, e.display_name, c.device_id, c.command_id, e.id
                 FROM entities e JOIN pages p ON p.id = e.id JOIN commits c ON c.seq = e.created_seq
                 WHERE e.kind = 'person' AND p.page <> ?1",
            )?;
            let mut evidence = tx.prepare(
                "SELECT 1 FROM page_aliases WHERE entity_id = ?1 AND kind <> 'name'
                    AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)
                 UNION ALL SELECT 1 FROM page_promises WHERE promisor_id = ?1 OR beneficiary_id = ?1
                 UNION ALL SELECT 1 FROM page_events pe JOIN events e ON e.id = pe.event_id
                    WHERE pe.entity_id = ?1 AND (e.channel <> 'recording' OR pe.role <> 'mentioned')
                      AND NOT EXISTS (SELECT 1 FROM event_revocations v WHERE v.event_id = e.id)
                 LIMIT 1",
            )?;
            let mut recordings = tx.prepare(
                "SELECT e.id, e.source_object FROM page_events pe JOIN events e ON e.id = pe.event_id
                 WHERE pe.entity_id = ?1 AND e.channel = 'recording' AND e.source_account = 'local'",
            )?;
            let mut rows = people.query([owner])?;
            while let Some(row) = rows.next()? {
                let page: String = row.get(0)?;
                let name: String = row.get(1)?;
                if !matches_name(&name) {
                    continue;
                }
                if row.get::<_, String>(4)? != page || evidence.exists(params![page, at])? {
                    return Ok(true);
                }
                let device: String = row.get(2)?;
                let command: String = row.get(3)?;
                let mut links = recordings.query([&page])?;
                let mut transcript = false;
                while let Some(link) = links.next()? {
                    let event: String = link.get(0)?;
                    let meeting: String = link.get(1)?;
                    if transcript_origin(&name, &device, &command, &event, &meeting) {
                        transcript = true;
                        break;
                    }
                }
                if !transcript {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// Look up a phone assignment without creating a contact for an action label.
    pub fn person_is_owner(
        &self,
        name: &str,
        owner: (&str, bool),
    ) -> Result<Option<bool>, BrainError> {
        let key = person_name_key(name);
        self.with_tx(|tx, _| {
            Ok(match find_person(tx, name, &key, None, owner, None)? {
                PersonMatch::Found(person) => Some(person.id == owner.0),
                PersonMatch::Ambiguous => Some(false),
                PersonMatch::Unknown => None,
            })
        })
    }

    /// Resolve both meeting and chat observations through the same identity directory.
    /// Only an existing email binding can match an observation with an email.
    /// When namesakes exist, name-only observations use a name-only page.
    pub fn resolve_person(
        &self,
        commit: &Commit,
        name: &str,
        email: Option<&str>,
        owner: (&str, bool),
        observation: Option<MeetingPerson<'_>>,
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
            let entity = if let PersonMatch::Found(entity) = find_person(tx, name, &key, email.as_deref(), owner, observation.and_then(|o| o.saved))? {
                entity
            } else {
                let id = derived_id("entity", &format!("{}\u{1f}{}", commit.device_id, commit.command_id));
                create_entity_tx(self, tx, context, commit, EntityKind::Person, name.trim(), id)?.value
            };
            if let (Some(email), Some(MeetingPerson {row, event: source, at: observed_at, saved})) = (&email, observation) {
                if crate::events::event_revoked_tx(tx, source)? {
                    return Ok(entity);
                }
                // A saved roster id establishes the person, never ownership of a new address.
                if saved.is_some_and(|id| !id.is_empty()) &&
                    (!crate::compatible_person_names(name, &entity.display_name) ||
                     tx.prepare_cached("SELECT 1 FROM page_aliases WHERE kind='email'
                        AND lower(lookup_key)=?1 AND entity_id<>?2 AND valid_from<=?3
                        AND (valid_to IS NULL OR valid_to>?3)")?
                        .exists(params![email,entity.id,crate::store::now_ms()])?) {
                    return Ok(entity);
                }
                // Retrying this exact row is not a new observation on the
                // survivor. A new row, even at the same address, is independent.
                let alias_id = meeting_alias(row, email, source);
                let changed = tx.execute(
                    "INSERT INTO entity_aliases (id, entity_id, kind, namespace, lookup_key, verified, valid_from, valid_to, source_event_id)
                     VALUES (?1, ?2, 'email', 'meeting', ?3, 0, ?4, NULL, ?5)
                     ON CONFLICT(id) DO UPDATE SET valid_to = NULL WHERE valid_to IS NOT NULL",
                    params![alias_id, entity.id, email, observed_at, source],
                )?;
                // Alias-only writes also advance Memory's sequence and notify subscribers.
                if changed != 0 {
                    let alias_commit = alias_change(tx, &alias_id)?;
                    self.record_commit_tx(tx, context, &alias_commit)?;
                    context.touch(&entity.id);
                }
            }
            Ok(entity)
        })
    }

    /// Withdraw only evidence supplied by this recording. An identical address
    /// in another meeting remains independent, including after a join.
    pub fn retain_meeting_emails(
        &self,
        source: &str,
        roster: &[(&str, &str)],
    ) -> Result<(), BrainError> {
        self.with_tx(|tx, context| {
            let mut stmt = tx.prepare(
                "SELECT a.id, a.entity_id, a.lookup_key, a.source_event_id FROM entity_aliases a
                 JOIN events e ON e.id = a.source_event_id JOIN events current ON current.id = ?1
                 WHERE e.channel = current.channel AND e.source_account = current.source_account
                 AND e.source_object = current.source_object AND a.namespace = 'meeting'
                 AND a.kind = 'email' AND a.valid_to IS NULL",
            )?;
            let existing = stmt
                .query_map([source], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for (id, entity, email, event) in existing {
                if roster.iter().any(|(row, address)| {
                    address.trim().eq_ignore_ascii_case(&email)
                        && meeting_alias(row, &email, &event) == id
                }) {
                    continue;
                }
                self.record_commit_tx(tx, context, &alias_change(tx, &id)?)?;
                tx.execute(
                    "UPDATE entity_aliases SET valid_to = max(valid_from+1, ?2) WHERE id = ?1",
                    params![id, crate::store::now_ms()],
                )?;
                context.touch(&entity);
            }
            Ok(())
        })
    }
}

fn alias_change(tx: &Transaction<'_>, id: &str) -> Result<Commit, BrainError> {
    let head: i64 = tx.query_row("SELECT coalesce(max(seq), 0) FROM commits", [], |r| {
        r.get(0)
    })?;
    Ok(Commit::new("person-email", format!("{id}/{head}"), id))
}

fn meeting_alias(row: &str, email: &str, source: &str) -> String {
    derived_id(
        "alias",
        &format!("meeting-email\u{1f}{row}\u{1f}{email}\u{1f}{source}"),
    )
}

fn find_person(
    tx: &Transaction<'_>,
    name: &str,
    key: &str,
    email: Option<&str>,
    owner: (&str, bool),
    saved: Option<&str>,
) -> Result<PersonMatch, BrainError> {
    if let Some(saved) = saved.filter(|id| !id.is_empty()) {
        let id = resolve_redirect_tx(tx, saved)?;
        if let Some(entity) = fetch_entity_tx(tx, &id)?
            && entity.kind == EntityKind::Person
        {
            return Ok(PersonMatch::Found(entity));
        }
    }
    if owner.1 && email.is_none() {
        return Ok(fetch_entity_tx(tx, owner.0)?.map_or(PersonMatch::Unknown, PersonMatch::Found));
    }
    let mut names = tx.prepare(
        "SELECT m.page, e.display_name FROM entities e JOIN pages m ON m.id = e.id
         WHERE e.kind = 'person' AND e.id <> ?1
         UNION SELECT entity_id, lookup_key FROM page_aliases WHERE kind = 'name'
            AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)",
    )?;
    let mut ids = std::collections::BTreeSet::new();
    for row in names.query_map(params![owner.0, crate::store::now_ms()], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (id, other) = row?;
        let compatible = if email.is_some() {
            crate::person_reviews::compatible_person_names(name, &other)
        } else {
            person_name_key(&other) == key
        };
        if compatible {
            ids.insert(id);
        }
    }
    if owner.1 {
        ids.insert(owner.0.to_owned());
    }
    let mut matches = Vec::new();
    let mut plain = Vec::new();
    for id in ids {
        let Some(page) = fetch_entity_tx(tx, &id)?.filter(|e| e.kind == EntityKind::Person) else {
            continue;
        };
        let addresses = active_emails(tx, &id)?;
        if let Some(email) = email {
            if addresses.iter().any(|address| address == email) {
                matches.push(page);
            }
        } else {
            if id != owner.0 && addresses.is_empty() && person_name_key(&page.display_name) == key {
                plain.push(page.clone());
            }
            matches.push(page);
        }
    }
    if matches.is_empty() {
        return Ok(PersonMatch::Unknown);
    }
    if matches.len() == 1 {
        return Ok(PersonMatch::Found(matches.remove(0)));
    }
    // A confirmed alias cannot win against a namesake. Keep ambiguous
    // observations apart, reusing the oldest identical legacy spelling.
    let identical = plain
        .windows(2)
        .all(|p| p[0].display_name == p[1].display_name);
    Ok(plain
        .into_iter()
        .filter(|p| identical || p.display_name.trim() == name.trim())
        .min_by_key(|p| p.created_seq)
        .map_or(PersonMatch::Ambiguous, PersonMatch::Found))
}

pub(crate) fn active_emails(tx: &Transaction<'_>, entity: &str) -> Result<Vec<String>, BrainError> {
    let mut stmt = tx.prepare_cached(&format!(
        "SELECT lower(lookup_key) FROM page_aliases a WHERE original_entity IN {MEMBERS}
         AND kind = 'email' AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to > ?2)"
    ))?;
    Ok(stmt
        .query_map(params![entity, crate::store::now_ms()], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}
