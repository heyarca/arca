//! Episodic events: the append-only envelope every channel writes into, plus
//! revocations that hide a source from derived reads.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::error::BrainError;
use crate::model::derived_id;
use crate::model::{Event, EventChannel, EventRole, EventTrust, NewEvent, WriteOutcome};
use crate::store::{BrainStore, bad_stored};

const AFFECTED_BY_REVOCATION: &str = "WITH affected_claims AS (
    SELECT subject_id, object_entity_id FROM claims
    WHERE source_event_id = ?1 OR id IN (
        SELECT claim_id FROM claim_evidence WHERE event_id = ?1)
)
SELECT entity_id FROM event_entities WHERE event_id = ?1
UNION SELECT entity_id FROM entity_aliases WHERE source_event_id = ?1
UNION SELECT viewer_id FROM relationship_signals WHERE event_id = ?1
UNION SELECT person_id FROM relationship_signals WHERE event_id = ?1
UNION SELECT subject_id FROM affected_claims
UNION SELECT object_entity_id FROM affected_claims WHERE object_entity_id IS NOT NULL";

pub(crate) const EVENT_COLUMNS: &str = "id, channel, source_account, source_object, source_revision, \
     segment_key, thread_key, occurred_at, recorded_seq, trust, source_ref, content_hash";

pub(crate) fn event_from_row(row: &rusqlite::Row<'_>) -> Result<Event, rusqlite::Error> {
    let channel_text: String = row.get("channel")?;
    let trust_text: String = row.get("trust")?;
    let source_ref_text: String = row.get("source_ref")?;
    Ok(Event {
        id: row.get("id")?,
        channel: EventChannel::from_db(&channel_text).map_err(|error| bad_stored(1, error))?,
        source_account: row.get("source_account")?,
        source_object: row.get("source_object")?,
        source_revision: row.get("source_revision")?,
        segment_key: row.get("segment_key")?,
        thread_key: row.get("thread_key")?,
        occurred_at: row.get("occurred_at")?,
        recorded_seq: row.get("recorded_seq")?,
        trust: EventTrust::from_db(&trust_text).map_err(|error| bad_stored(9, error))?,
        source_ref: serde_json::from_str(&source_ref_text)
            .map_err(|error| bad_stored(10, error))?,
        content_hash: row.get("content_hash")?,
    })
}

pub(crate) fn fetch_event_tx(
    tx: &Transaction<'_>,
    event_id: &str,
) -> Result<Option<Event>, BrainError> {
    let statement = format!("SELECT {EVENT_COLUMNS} FROM events WHERE id = ?1");
    tx.query_row(&statement, params![event_id], event_from_row)
        .optional()
        .map_err(BrainError::from)
}

fn fetch_event_by_natural_key_tx(
    tx: &Transaction<'_>,
    input: &NewEvent,
) -> Result<Option<Event>, BrainError> {
    tx.query_row(
        "SELECT id, channel, source_account, source_object, source_revision, segment_key, \
         thread_key, occurred_at, recorded_seq, trust, source_ref, content_hash
         FROM events
         WHERE channel = ?1 AND source_account = ?2 AND source_object = ?3
           AND source_revision = ?4 AND segment_key = ?5",
        params![
            input.channel.as_str(),
            input.source_account,
            input.source_object,
            input.source_revision,
            input.segment_key
        ],
        event_from_row,
    )
    .optional()
    .map_err(BrainError::from)
}

fn validate_event_input(input: &NewEvent) -> Result<(), BrainError> {
    for (label, text) in [
        ("source_account", &input.source_account),
        ("source_object", &input.source_object),
        ("source_revision", &input.source_revision),
        ("segment_key", &input.segment_key),
        ("content_hash", &input.content_hash),
    ] {
        if text.trim().is_empty() {
            return Err(BrainError::Invalid(format!(
                "event {label} must not be empty"
            )));
        }
    }
    if let Some(thread_key) = &input.thread_key
        && thread_key.trim().is_empty()
    {
        return Err(BrainError::Invalid(
            "event thread_key must not be empty when set".to_string(),
        ));
    }
    Ok(())
}

impl BrainStore {
    /// Record one episodic event. Idempotent twice over: the same commit
    /// replay returns the event the first execution created, and the same
    /// source identity `(channel, source_account, source_object,
    /// source_revision, segment_key)` re-delivered under a new commit returns
    /// the existing row instead of duplicating it.
    pub fn record_event(
        &self,
        commit: &crate::model::Commit,
        input: NewEvent,
    ) -> Result<WriteOutcome<Event>, BrainError> {
        self.with_tx(|tx, context| self.record_event_tx(tx, context, commit, input))
    }

    pub(crate) fn record_event_tx(
        &self,
        tx: &Transaction<'_>,
        context: &mut crate::store::TxContext,
        commit: &crate::model::Commit,
        input: NewEvent,
    ) -> Result<WriteOutcome<Event>, BrainError> {
        validate_event_input(&input)?;
        let event_id = derived_id(
            "event",
            &format!("{}\u{1f}{}", commit.device_id, commit.command_id),
        );
        let source_ref_text = serde_json::to_string(&input.source_ref)?;
        let receipt = self.record_commit_tx(tx, context, commit)?;
        if receipt.replayed {
            return match fetch_event_tx(tx, &event_id)? {
                Some(existing) => Ok(WriteOutcome::existing(existing)),
                None => Err(BrainError::Internal(format!(
                    "commit {} replayed but its event is missing",
                    commit.command_id
                ))),
            };
        }
        if let Some(existing) = fetch_event_by_natural_key_tx(tx, &input)? {
            return Ok(WriteOutcome::existing(existing));
        }
        tx.execute(
            &format!(
                "INSERT INTO events ({EVENT_COLUMNS}) VALUES \
                     (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)"
            ),
            params![
                event_id,
                input.channel.as_str(),
                input.source_account,
                input.source_object,
                input.source_revision,
                input.segment_key,
                input.thread_key,
                input.occurred_at,
                receipt.seq,
                input.trust.as_str(),
                source_ref_text,
                input.content_hash
            ],
        )
        .map_err(BrainError::from)?;
        let stored = fetch_event_tx(tx, &event_id)?
            .ok_or_else(|| BrainError::Internal("inserted event is missing".to_string()))?;
        Ok(WriteOutcome::fresh(stored))
    }

    /// Recent import revisions for one exact source or one exact imported object.
    /// Use the source's explicit namespace, never a wildcard supplied by the caller.
    pub fn import_events(
        &self,
        channel: EventChannel,
        source_account: &str,
        source_object: Option<&str>,
        with_content_only: bool,
        limit: usize,
    ) -> Result<Vec<Event>, BrainError> {
        self.with_tx(|tx, _| {
            let sql = format!(
                "SELECT {EVENT_COLUMNS} FROM events \
                WHERE channel = ?1 AND source_account = ?2 \
                AND (?3 IS NULL OR source_object = ?3) AND (NOT ?4 OR source_ref != 'null') \
                ORDER BY recorded_seq DESC LIMIT ?5"
            );
            let mut stmt = tx.prepare(&sql)?;
            let rows = stmt.query_map(
                params![
                    channel.as_str(),
                    source_account,
                    source_object,
                    with_content_only,
                    limit as i64
                ],
                event_from_row,
            )?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Erase content and provenance details of an already revoked import while keeping the
    /// event's opaque identity so automatic import cannot restore a deleted document.
    pub fn erase_revoked_import(&self, event_id: &str) -> Result<(), BrainError> {
        self.with_tx(|tx, _| {
            let event = fetch_event_tx(tx, event_id)?
                .ok_or_else(|| BrainError::NotFound(format!("event {event_id}")))?;
            if event.source_ref == serde_json::Value::Null && event_revoked_tx(tx, event_id)? {
                return Ok(());
            }
            if event.source_ref["origin"] != "import" || !event_revoked_tx(tx, event_id)? {
                return Err(BrainError::Invalid("event is not a revoked import".into()));
            }
            // Imported Gmail snippets are not embedded; only their FTS and text rows exist.
            tx.execute("DELETE FROM search_fts WHERE rowid IN (SELECT id FROM search_docs WHERE event_id = ?1)", [event_id])?;
            tx.execute("DELETE FROM search_docs WHERE event_id = ?1", [event_id])?;
            tx.execute("UPDATE events SET source_ref = 'null', content_hash = 'removed' WHERE id = ?1", [event_id])?;
            Ok(())
        })
    }

    /// Fetch one event by id, including revoked ones.
    pub fn get_event(&self, event_id: &str) -> Result<Event, BrainError> {
        self.with_tx(|tx, _| {
            fetch_event_tx(tx, event_id)?
                .ok_or_else(|| BrainError::NotFound(format!("event {event_id}")))
        })
    }

    /// True when the event has a revocation row.
    pub fn event_is_revoked(&self, event_id: &str) -> Result<bool, BrainError> {
        self.with_tx(|tx, _| event_revoked_tx(tx, event_id))
    }

    /// Revoke an event: derived reads (dossier facts via `claim_evidence`,
    /// search, as-of claims, event lists) stop returning it and anything
    /// sourced from it. The affected entities — links of the event and
    /// subjects of claims citing it — are published on the change feed.
    /// Idempotent.
    pub fn revoke_event(
        &self,
        commit: &crate::model::Commit,
        event_id: &str,
    ) -> Result<WriteOutcome<()>, BrainError> {
        self.with_tx(|tx, context| {
            if fetch_event_tx(tx, event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {event_id}")));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(WriteOutcome::existing(()));
            }
            let already = tx
                .query_row(
                    "SELECT 1 FROM event_revocations WHERE event_id = ?1",
                    params![event_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(BrainError::from)?;
            if already.is_some() {
                return Ok(WriteOutcome::existing(()));
            }
            tx.execute(
                "INSERT INTO event_revocations (event_id, revoked_seq) VALUES (?1, ?2)",
                params![event_id, receipt.seq],
            )
            .map_err(BrainError::from)?;
            let mut affected = tx.prepare(AFFECTED_BY_REVOCATION)?;
            for entity in affected.query_map([event_id], |row| row.get::<_, String>(0))? {
                context.touch(&entity?);
            }
            Ok(WriteOutcome::fresh(()))
        })
    }
}

impl BrainStore {
    /// Link an event to an entity with the role the entity played. The same
    /// `(event, entity, role)` triple links once.
    pub fn link_event_entity(
        &self,
        commit: &crate::model::Commit,
        event_id: &str,
        entity_id: &str,
        role: EventRole,
    ) -> Result<WriteOutcome<()>, BrainError> {
        self.with_tx(|tx, context| {
            if fetch_event_tx(tx, event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {event_id}")));
            }
            let canonical = crate::entities::resolve_redirect_tx(tx, entity_id)?;
            let entity_id = canonical.as_str();
            if crate::entities::fetch_entity_tx(tx, entity_id)?.is_none() {
                return Err(BrainError::NotFound(format!("entity {entity_id}")));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Ok(WriteOutcome::existing(()));
            }
            let linked = tx
                .query_row(
                    "SELECT 1 FROM event_entities WHERE event_id = ?1 AND entity_id = ?2 AND role = ?3",
                    params![event_id, entity_id, role.as_str()],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(BrainError::from)?;
            if linked.is_some() {
                return Ok(WriteOutcome::existing(()));
            }
            tx.execute(
                "INSERT INTO event_entities (event_id, entity_id, role) VALUES (?1, ?2, ?3)",
                params![event_id, entity_id, role.as_str()],
            )
            .map_err(BrainError::from)?;
            context.touch(entity_id);
            Ok(WriteOutcome::fresh(()))
        })
    }
}

pub(crate) fn event_revoked_tx(tx: &Transaction<'_>, event_id: &str) -> Result<bool, BrainError> {
    let revoked = tx
        .query_row(
            "SELECT 1 FROM event_revocations WHERE event_id = ?1",
            params![event_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(BrainError::from)?;
    Ok(revoked.is_some())
}

#[test]
fn revocation_looks_up_evidence_by_event_without_table_scans() {
    let store = BrainStore::open_in_memory().unwrap();
    let conn = store.lock_conn().unwrap();
    let mut stmt = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {AFFECTED_BY_REVOCATION}"))
        .unwrap();
    let plan = stmt
        .query_map(["source"], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    for table in [
        "entity_aliases",
        "relationship_signals",
        "claims",
        "claim_evidence",
        "event_entities",
    ] {
        assert!(
            plan.iter()
                .any(|step| step.starts_with(&format!("SEARCH {table} "))),
            "{plan:?}"
        );
        assert!(
            !plan
                .iter()
                .any(|step| step.starts_with(&format!("SCAN {table} "))),
            "{plan:?}"
        );
    }
}
