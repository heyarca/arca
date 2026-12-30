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
use crate::person_views::MEMBERS;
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

#[derive(Debug)]
pub struct ActivityLinks {
    pub entities: std::collections::HashMap<String, Vec<String>>,
    pub claims: std::collections::HashMap<String, Vec<String>>,
}

impl BrainStore {
    /// Every entity not merged away, newest interaction first, plus open and
    /// snoozed promises and the visible decisions (newest first).
    pub fn memory_index(&self) -> Result<MemoryIndex, BrainError> {
        self.with_tx(|tx, _| {
            let joined = crate::person_views::has_joins(tx)?;
            let promises_view = crate::person_views::promise_table(joined);
            let member_filter = if !joined {
                "= entities.id"
            } else {
                "IN (SELECT entities.id UNION ALL SELECT id FROM mapping WHERE page = entities.id)"
            };
            let mut statement = tx.prepare(&format!(
                "WITH mapping AS MATERIALIZED (SELECT * FROM redirects)
                 SELECT {ENTITY_COLUMNS},
                   (SELECT max(e.occurred_at) FROM event_entities ee JOIN events e ON e.id = ee.event_id
                    WHERE ee.entity_id {member_filter}
                      AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = e.id)) AS last_at,
                   (SELECT claims.object_entity_id FROM supported_claims AS claims WHERE claims.subject_id {member_filter}
                      AND claims.predicate = 'works_at' AND claims.valid_to IS NULL
                    ORDER BY claims.valid_from DESC, claims.recorded_from DESC, claims.id DESC LIMIT 1) AS org_id,
                   (SELECT json_extract(claims.value_json, '$') FROM supported_claims AS claims WHERE claims.subject_id {member_filter}
                      AND claims.predicate = 'role' AND claims.valid_to IS NULL
                    ORDER BY claims.valid_from DESC, claims.recorded_from DESC, claims.id DESC LIMIT 1) AS role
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
                    "SELECT {PROMISE_COLUMNS} FROM {promises_view} WHERE status IN ('open','snoozed')
                     ORDER BY (due_at IS NULL), due_at, due_local_date, seq, id"
                ))?
                .query_map([], promise_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            let claims: Vec<(Claim,String)> = tx
                .prepare(&format!(
                    "SELECT {CLAIM_COLUMNS}, original_subject FROM visible_claims WHERE predicate = 'decision'
                     ORDER BY valid_from DESC, recorded_from DESC, id"
                ))?
                .query_map([], |r| Ok((claim_from_row(r)?, r.get("original_subject")?)))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut decisions = Vec::with_capacity(claims.len());
            for (claim, original) in claims {
                let replaced_by = match claim.valid_to {
                    None => None,
                    Some(end) => tx
                        .query_row(
                            "SELECT id FROM visible_claims WHERE original_subject = ?1 AND slot_key = ?2
                               AND recorded_to IS NULL AND valid_from = ?3 AND id <> ?4 LIMIT 1",
                            params![original, claim.slot_key, end, claim.id],
                            |row| row.get(0),
                        )
                        .optional()?,
                };
                decisions.push(Decision { claim, replaced_by });
            }
            let claim_count: i64 = tx.query_row(
                "SELECT (SELECT count(*) FROM supported_claims WHERE predicate <> 'role')
                    + (SELECT count(DISTINCT coalesce(r.page, c.subject_id)) FROM supported_claims c
                       LEFT JOIN redirects r ON r.id = c.subject_id
                       WHERE c.predicate = 'role' AND c.valid_to IS NULL)",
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
            let entity_id = crate::entities::resolve_redirect_tx(tx, entity_id)?;
            let rows = tx
                .prepare(&format!(
                    "SELECT {ENTITY_COLUMNS} FROM entities WHERE id <> ?1 AND id IN (
                       SELECT object_entity_id FROM visible_claims AS claims WHERE original_subject IN {MEMBERS}
                         AND object_entity_id IS NOT NULL AND valid_to IS NULL
                       UNION
                       SELECT subject_id FROM visible_claims AS claims WHERE original_object IN {MEMBERS}
                         AND valid_to IS NULL)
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
                       SELECT entity_id FROM page_events WHERE event_id = ?1)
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
            let entity_id = crate::entities::resolve_redirect_tx(tx, entity_id)?;
            let rows = tx
                .prepare(&format!(
                    "SELECT {EVENT_COLUMNS} FROM events WHERE id IN (
                       SELECT event_id FROM event_entities WHERE entity_id IN {MEMBERS}
                       UNION SELECT coalesce(json_extract(proof.source_ref, '$.recordingEventId'), ce.event_id)
                         FROM claim_evidence ce
                         JOIN claims c ON c.id = ce.claim_id
                         JOIN events proof ON proof.id = ce.event_id
                         WHERE (c.subject_id IN {MEMBERS} OR c.object_entity_id IN {MEMBERS}) AND ce.polarity = 'supports'
                           AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = ce.event_id)
                       UNION SELECT source_event_id FROM promises
                         WHERE promisor_id IN {MEMBERS} OR beneficiary_id IN {MEMBERS})
                       AND json_extract(source_ref, '$.recordingEventId') IS NULL
                       AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = events.id)
                     ORDER BY occurred_at DESC, id LIMIT ?2"
                ))?
                .query_map(params![entity_id, limit], event_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Entity and claim links for all events on one Biography page in two indexed reads.
    pub fn activity_links(&self, events: &[&str]) -> Result<ActivityLinks, BrainError> {
        let ids = serde_json::to_string(events)?;
        self.with_tx(|tx, _| {
            let links = |sql| -> Result<std::collections::HashMap<String, Vec<String>>, BrainError> {
                let mut stmt = tx.prepare(sql)?;
                let mut map = std::collections::HashMap::new();
                for pair in stmt.query_map([&ids], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?)))? {
                    let (event, item) = pair?;
                    map.entry(event).or_insert_with(Vec::new).push(item);
                }
                Ok(map)
            };
            Ok(ActivityLinks {
                entities: links("SELECT DISTINCT event_id,entity_id FROM page_events WHERE event_id IN (SELECT value FROM json_each(?1))")?,
                // Note revisions are evidence for the parent recording's activity. CROSS JOIN keeps
                // this order: from the few requested events, never through every recording.
                claims: links("SELECT event_id,claim_id FROM claim_evidence WHERE event_id IN (SELECT value FROM json_each(?1))
                    UNION ALL
                    SELECT parent.id, ce.claim_id FROM json_each(?1) requested
                    CROSS JOIN events parent ON parent.id = requested.value
                    CROSS JOIN events proof ON proof.thread_key = parent.thread_key AND proof.channel = 'recording'
                      AND proof.segment_key = 'note-decisions'
                      AND json_extract(proof.source_ref, '$.recordingEventId') = parent.id
                    CROSS JOIN claim_evidence ce ON ce.event_id = proof.id
                    WHERE NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = proof.id)")?,
            })
        })
    }

    /// Page through visible events in descending time order. Resolve each day in
    /// its historical time zone, including DST and midnight transitions.
    pub fn activity_days(
        &self,
        offset_minutes: i64,
        timezone: Option<&str>,
        before: Option<&str>,
        limit: i64,
    ) -> Result<Vec<(String, Vec<Event>)>, BrainError> {
        use jiff::{
            Timestamp,
            civil::Date,
            tz::{Offset, TimeZone},
        };
        let invalid = |err: jiff::Error| BrainError::Invalid(err.to_string());
        let zone = match timezone {
            Some(name) => TimeZone::get(name).map_err(invalid)?,
            None => {
                let seconds = offset_minutes
                    .checked_mul(60)
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or_else(|| BrainError::Invalid("invalid UTC offset".into()))?;
                TimeZone::fixed(Offset::from_seconds(seconds).map_err(invalid)?)
            }
        };
        let until = before
            .map(|date| -> Result<_, BrainError> {
                Ok(date
                    .parse::<Date>()
                    .map_err(invalid)?
                    .at(0, 0, 0, 0)
                    .to_zoned(zone.clone())
                    .map_err(invalid)?
                    .timestamp()
                    .as_millisecond())
            })
            .transpose()?
            .unwrap_or(i64::MAX);
        self.with_tx(|tx, _| {
            let mut stmt = tx.prepare(&format!(
                "SELECT {EVENT_COLUMNS} FROM events WHERE occurred_at < ?1 AND channel <> 'legacy'
                 AND segment_key <> 'note-decisions'
                 AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id=events.id)
                 ORDER BY occurred_at DESC, id"
            ))?;
            let mut days: Vec<(String, Vec<Event>)> = Vec::new();
            for row in stmt.query_map([until], event_from_row)? {
                let event = row?;
                let day = Timestamp::from_millisecond(event.occurred_at)
                    .map_err(invalid)?
                    .to_zoned(zone.clone())
                    .date()
                    .to_string();
                if days.last().is_none_or(|(current, _)| current != &day) {
                    if days.len() as i64 >= limit {
                        break;
                    }
                    days.push((day, vec![]));
                }
                if let Some((_, events)) = days.last_mut() {
                    events.push(event);
                }
            }
            Ok(days)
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
                    "SELECT {CLAIM_COLUMNS} FROM visible_claims AS claims WHERE predicate = ?1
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
        self.search_claims_only(query, &[])
    }

    /// [`search_claims`](Self::search_claims) of these predicates only, before the limit.
    pub fn search_claims_only(
        &self,
        query: &str,
        predicates: &[crate::ClaimPredicate],
    ) -> Result<Vec<Claim>, BrainError> {
        let kinds = crate::search::predicate_filter(predicates);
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
                    "SELECT {CLAIM_COLUMNS} FROM visible_claims AS claims
                     WHERE value_json LIKE ?1 ESCAPE '\\' AND {kinds}
                     ORDER BY valid_from DESC, id LIMIT ?2"
                ))?
                .query_map(params![pattern, crate::SEARCH_LIMIT as i64], claim_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }
}
