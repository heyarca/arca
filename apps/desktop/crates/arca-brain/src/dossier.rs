//! The living dossier: one entity with its current facts, open promises in
//! both directions, recent signals, and recent interactions, read in one
//! transaction so every section reflects the same store state. A fact is
//! included only while it has at least one surviving supporting evidence
//! row — the same visibility rule the as-of read applies.

use std::collections::BTreeSet;

use rusqlite::params;

use crate::claims::{CLAIM_COLUMNS, claim_from_row};
use crate::entities::fetch_entity_tx;
use crate::error::BrainError;
use crate::events::{EVENT_COLUMNS, event_from_row};
use crate::model::{
    Claim, DAY_MS, DOSSIER_RECENT_EVENT_LIMIT, DOSSIER_SIGNAL_WINDOW_DAYS, Dossier, EntityEvent,
    EventRole, Promise, Signal,
};
use crate::person_views::MEMBERS;
use crate::promises::{PROMISE_COLUMNS, promise_from_row};
use crate::signals::{SIGNAL_COLUMNS, signal_from_row};
use crate::store::BrainStore;

impl BrainStore {
    /// Build the dossier at the current time.
    pub fn get_dossier(&self, entity_id: &str) -> Result<Dossier, BrainError> {
        let now = crate::store::now_ms();
        self.get_dossier_as_of(entity_id, now)
    }

    /// Build the dossier with the signal and recency windows anchored at
    /// `now_ms`. All sections are read inside one transaction, in section
    /// order: entity, current facts, open promises as beneficiary, open
    /// promises as promisor, recent signals, recent events.
    pub fn get_dossier_as_of(&self, entity_id: &str, now_ms: i64) -> Result<Dossier, BrainError> {
        let window_start = now_ms.saturating_sub(DOSSIER_SIGNAL_WINDOW_DAYS * DAY_MS);
        self.with_tx(|tx, _| {
            let canonical = crate::entities::resolve_redirect_tx(tx, entity_id)?;
            let entity_id = canonical.as_str();
            let entity = fetch_entity_tx(tx, entity_id)?
                .ok_or_else(|| BrainError::NotFound(format!("entity {entity_id}")))?;

            let facts: Vec<Claim> = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS} FROM visible_claims
                     WHERE original_subject IN {MEMBERS} AND valid_to IS NULL
                     ORDER BY slot_key, predicate, valid_from DESC, id"
                ))
                .map_err(BrainError::from)?
                .query_map(params![entity_id], claim_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;

            let open_promises_as_beneficiary: Vec<Promise> = tx
                .prepare(&format!(
                    "SELECT {PROMISE_COLUMNS} FROM page_promises
                     WHERE original_beneficiary IN {MEMBERS} AND status = 'open'
                     ORDER BY (due_at IS NULL), due_at, seq, id"
                ))
                .map_err(BrainError::from)?
                .query_map(params![entity_id], promise_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;

            let open_promises_as_promisor: Vec<Promise> = tx
                .prepare(&format!(
                    "SELECT {PROMISE_COLUMNS} FROM page_promises
                     WHERE original_promisor IN {MEMBERS} AND status = 'open'
                     ORDER BY (due_at IS NULL), due_at, seq, id"
                ))
                .map_err(BrainError::from)?
                .query_map(params![entity_id], promise_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;

            let recent_signals: Vec<Signal> = tx
                .prepare(&format!(
                    "SELECT {SIGNAL_COLUMNS} FROM {} ORDER BY occurred_at DESC, event_id",
                    crate::person_views::signals(&format!(
                        "original_person IN {MEMBERS} AND occurred_at BETWEEN ?2 AND ?3"
                    ))
                ))
                .map_err(BrainError::from)?
                .query_map(params![entity_id, window_start, now_ms], signal_from_row)
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;

            let mut statement = tx
                .prepare(&format!(
                    "SELECT {EVENT_COLUMNS}, \
                     (SELECT GROUP_CONCAT(DISTINCT ee.role) FROM event_entities ee \
                      WHERE ee.event_id = events.id AND ee.entity_id IN {MEMBERS}) AS roles
                     FROM events
                     WHERE events.id IN (
                       SELECT event_id FROM event_entities WHERE entity_id IN {MEMBERS}
                     )
                       AND NOT EXISTS (
                         SELECT 1 FROM event_revocations er WHERE er.event_id = events.id
                       )
                     ORDER BY events.occurred_at DESC, events.id
                     LIMIT ?2"
                ))
                .map_err(BrainError::from)?;
            let mut rows = statement.query(params![entity_id, DOSSIER_RECENT_EVENT_LIMIT])?;
            let mut recent_events = Vec::new();
            while let Some(row) = rows.next().map_err(BrainError::from)? {
                let event = event_from_row(row)?;
                let roles_text: String = row.get("roles")?;
                let mut roles: BTreeSet<EventRole> = BTreeSet::new();
                for role_text in roles_text.split(',') {
                    let role = EventRole::from_db(role_text)
                        .map_err(|error| crate::store::bad_stored(0, error))?;
                    roles.insert(role);
                }
                recent_events.push(EntityEvent {
                    event,
                    roles: roles.into_iter().collect(),
                });
            }

            Ok(Dossier {
                entity,
                facts,
                open_promises_as_beneficiary,
                open_promises_as_promisor,
                recent_signals,
                recent_events,
            })
        })
    }
}
