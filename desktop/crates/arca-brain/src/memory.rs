//! Reads behind the desktop Memory screen: one index of every browsable
//! entity with its most recent interaction and company line, the open
//! promise ledger, and the decisions as the engine currently knows them
//! (replaced ones included, pointing at their replacement).

use rusqlite::{OptionalExtension, params};

use crate::claims::{CLAIM_COLUMNS, claim_from_row};
use crate::entities::{ENTITY_COLUMNS, entity_from_row};
use crate::error::BrainError;
use crate::events::{EVENT_COLUMNS, event_from_row};
use crate::model::{Claim, Entity, Event, Promise};
use crate::promises::{PROMISE_COLUMNS, promise_from_row};
use crate::store::BrainStore;

/// One browsable entity: when it last appeared in an event, and for a
/// person the org it works at (open `works_at` edge) and its role.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MemoryEntry {
    pub entity: Entity,
    pub last_interaction_at: Option<i64>,
    pub org: Option<Entity>,
    pub role: Option<String>,
}

/// A decision claim under current knowledge. `replaced_by` names the claim
/// that took over its slot when its validity was closed by a later decision.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Decision {
    pub claim: Claim,
    pub replaced_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MemoryIndex {
    pub entries: Vec<MemoryEntry>,
    pub promises: Vec<Promise>,
    pub decisions: Vec<Decision>,
    /// Visible current claims (facts, edges, notes, preferences, decisions).
    pub claim_count: i64,
}

/// Current-knowledge claims with a surviving supporting evidence row.
const VISIBLE: &str = "claims.recorded_to IS NULL AND EXISTS ( \
     SELECT 1 FROM claim_evidence ce WHERE ce.claim_id = claims.id AND ce.polarity = 'supports' \
       AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = ce.event_id))";

impl BrainStore {
    /// Every entity not merged away, newest interaction first, plus open and
    /// snoozed promises and the visible decisions (newest first).
    pub fn memory_index(&self) -> Result<MemoryIndex, BrainError> {
        self.with_tx(|tx, _| {
            let mut statement = tx.prepare(&format!(
                "SELECT {ENTITY_COLUMNS},
                   (SELECT max(e.occurred_at) FROM event_entities ee JOIN events e ON e.id = ee.event_id
                    WHERE ee.entity_id = entities.id
                      AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = e.id)) AS last_at,
                   (SELECT claims.object_entity_id FROM claims WHERE claims.subject_id = entities.id
                      AND claims.predicate = 'works_at' AND claims.valid_to IS NULL AND {VISIBLE}
                    ORDER BY claims.valid_from DESC LIMIT 1) AS org_id,
                   (SELECT json_extract(claims.value_json, '$') FROM claims WHERE claims.subject_id = entities.id
                      AND claims.predicate = 'role' AND claims.valid_to IS NULL AND {VISIBLE}
                    ORDER BY claims.valid_from DESC LIMIT 1) AS role
                 FROM entities
                 WHERE NOT EXISTS (SELECT 1 FROM entity_redirects r
                                   WHERE r.from_id = entities.id AND r.recorded_to IS NULL)
                 ORDER BY (last_at IS NULL), last_at DESC, display_name, id"
            ))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        entity_from_row(row)?,
                        row.get::<_, Option<i64>>("last_at")?,
                        row.get::<_, Option<String>>("org_id")?,
                        row.get::<_, Option<rusqlite::types::Value>>("role")?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let mut entries = Vec::with_capacity(rows.len());
            for (entity, last_interaction_at, org_id, role) in rows {
                let org = match org_id {
                    Some(id) => crate::entities::fetch_entity_tx(tx, &id)?,
                    None => None,
                };
                let role = match role {
                    Some(rusqlite::types::Value::Text(text)) => Some(text),
                    _ => None,
                };
                entries.push(MemoryEntry {
                    entity,
                    last_interaction_at,
                    org,
                    role,
                });
            }
            let promises = tx
                .prepare(&format!(
                    "SELECT {PROMISE_COLUMNS} FROM current_promises WHERE status IN ('open','snoozed')
                     ORDER BY (due_at IS NULL), due_at, due_local_date, seq, id"
                ))?
                .query_map([], promise_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            let claims: Vec<Claim> = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS} FROM claims WHERE predicate = 'decision' AND {VISIBLE}
                     ORDER BY valid_from DESC, recorded_from DESC, id"
                ))?
                .query_map([], claim_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            let mut decisions = Vec::with_capacity(claims.len());
            for claim in claims {
                let replaced_by = match claim.valid_to {
                    None => None,
                    Some(end) => tx
                        .query_row(
                            "SELECT id FROM claims WHERE subject_id = ?1 AND slot_key = ?2
                               AND recorded_to IS NULL AND valid_from = ?3 AND id <> ?4 LIMIT 1",
                            params![claim.subject_id, claim.slot_key, end, claim.id],
                            |row| row.get(0),
                        )
                        .optional()?,
                };
                decisions.push(Decision { claim, replaced_by });
            }
            let claim_count: i64 = tx.query_row(
                &format!("SELECT count(*) FROM claims WHERE {VISIBLE}"),
                [],
                |row| row.get(0),
            )?;
            Ok(MemoryIndex {
                entries,
                promises,
                decisions,
                claim_count,
            })
        })
    }

    /// Entities joined to this one by an open edge claim, in either direction.
    pub fn linked_entities(&self, entity_id: &str) -> Result<Vec<Entity>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {ENTITY_COLUMNS} FROM entities WHERE id IN (
                       SELECT object_entity_id FROM claims WHERE subject_id = ?1
                         AND object_entity_id IS NOT NULL AND valid_to IS NULL AND {VISIBLE}
                       UNION
                       SELECT subject_id FROM claims WHERE object_entity_id = ?1
                         AND valid_to IS NULL AND {VISIBLE})
                     ORDER BY kind, display_name, id"
                ))?
                .query_map(params![entity_id], entity_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// The entities an event is linked to, in any role.
    pub fn event_entities(&self, event_id: &str) -> Result<Vec<Entity>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {ENTITY_COLUMNS} FROM entities WHERE id IN (
                       SELECT entity_id FROM event_entities WHERE event_id = ?1)
                     ORDER BY kind, display_name, id"
                ))?
                .query_map(params![event_id], entity_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Every unrevoked event tied to an entity, newest first: events it is
    /// linked to, events that are evidence for its claims, and the sources
    /// of promises it owes or is owed.
    pub fn entity_episodes(&self, entity_id: &str, limit: i64) -> Result<Vec<Event>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {EVENT_COLUMNS} FROM events WHERE id IN (
                       SELECT event_id FROM event_entities WHERE entity_id = ?1
                       UNION SELECT ce.event_id FROM claim_evidence ce
                         JOIN claims c ON c.id = ce.claim_id
                         WHERE (c.subject_id = ?1 OR c.object_entity_id = ?1) AND ce.polarity = 'supports'
                       UNION SELECT source_event_id FROM promises
                         WHERE promisor_id = ?1 OR beneficiary_id = ?1)
                       AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = events.id)
                     ORDER BY occurred_at DESC, id LIMIT ?2"
                ))?
                .query_map(params![entity_id, limit], event_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Unrevoked events grouped by local calendar day (`offset_minutes` east
    /// of UTC), newest day first, for days strictly before `before`
    /// (`YYYY-MM-DD`) when given. Each day carries its events, newest first.
    // ponytail: one fixed UTC offset for every day, so days across a DST change shift by an hour; pass a zone-aware offset per day if that matters.
    pub fn activity_days(
        &self,
        offset_minutes: i64,
        before: Option<&str>,
        limit: i64,
    ) -> Result<Vec<(String, Vec<Event>)>, BrainError> {
        self.with_tx(|tx, _| {
            let day_expr = "date((occurred_at / 1000) + ?1 * 60, 'unixepoch')";
            let days: Vec<String> = tx
                .prepare(&format!(
                    "SELECT DISTINCT {day_expr} AS day FROM events
                     WHERE NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = events.id)
                       AND channel <> 'legacy'
                       AND (?2 IS NULL OR {day_expr} < ?2)
                     ORDER BY day DESC LIMIT ?3"
                ))?
                .query_map(params![offset_minutes, before, limit], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut out = Vec::with_capacity(days.len());
            for day in days {
                let events = tx
                    .prepare(&format!(
                        "SELECT {EVENT_COLUMNS} FROM events
                         WHERE {day_expr} = ?2 AND channel <> 'legacy'
                           AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = events.id)
                         ORDER BY occurred_at DESC, id"
                    ))?
                    .query_map(params![offset_minutes, day], event_from_row)?
                    .collect::<Result<Vec<_>, _>>()?;
                out.push((day, events));
            }
            Ok(out)
        })
    }

    /// Visible current claims of one predicate, newest first.
    pub fn claims_by_predicate(
        &self,
        predicate: crate::ClaimPredicate,
    ) -> Result<Vec<Claim>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS} FROM claims WHERE predicate = ?1 AND {VISIBLE}
                     ORDER BY valid_from DESC, id"
                ))?
                .query_map(params![predicate.as_str()], claim_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// The indexed body text of an event, the text its spans point into.
    pub fn event_text(&self, event_id: &str) -> Result<Option<String>, BrainError> {
        self.with_tx(|tx, _| {
            tx.query_row(
                "SELECT normalized_text FROM search_docs WHERE event_id = ?1 AND span_key = 'body'",
                params![event_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(BrainError::from)
        })
    }

    /// Visible current claims whose stored value contains `query`. A
    /// substring scan, so one and two character Korean names match too.
    pub fn search_claims(&self, query: &str) -> Result<Vec<Claim>, BrainError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS} FROM claims
                     WHERE value_json LIKE ?1 ESCAPE '\\' AND {VISIBLE}
                     ORDER BY valid_from DESC, id LIMIT ?2"
                ))?
                .query_map(params![pattern, crate::SEARCH_LIMIT as i64], claim_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }
}
