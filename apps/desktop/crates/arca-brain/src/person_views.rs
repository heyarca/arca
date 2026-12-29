//! Connection-local projections. The durable rows always belong to their
//! original page. Even another client writing to an old id is visible here.
use rusqlite::Connection;

use crate::error::BrainError;

// Start at each surviving page, then visit its members in reverse redirect order.
// The same relation drives both today's views and historical reads.
pub(crate) fn membership(active: &str) -> String {
    format!(
        "WITH RECURSIVE active AS (
        SELECT from_id, to_id FROM entity_redirects WHERE {active}
    ), members(id, page) AS (
        SELECT id, id FROM entities WHERE id NOT IN (SELECT from_id FROM active)
        UNION ALL
        SELECT a.from_id, m.page FROM active a JOIN members m ON a.to_id = m.id
    )"
    )
}

pub(crate) fn install(conn: &Connection) -> Result<(), BrainError> {
    let current = membership("recorded_to IS NULL");
    conn.execute_batch(&format!(
        "CREATE TEMP VIEW pages AS {current} SELECT * FROM members;
         CREATE TEMP VIEW page_aliases AS
            SELECT a.id, m.page AS entity_id, a.kind, a.namespace, a.lookup_key, a.verified,
                   a.valid_from, a.valid_to, a.source_event_id
            FROM entity_aliases a JOIN pages m ON m.id = a.entity_id
            WHERE NOT EXISTS (SELECT 1 FROM event_revocations WHERE event_id = a.source_event_id);
         CREATE TEMP VIEW page_events AS
            SELECT DISTINCT e.event_id, m.page AS entity_id, e.role
            FROM event_entities e JOIN pages m ON m.id = e.entity_id;
         CREATE TEMP VIEW page_promises AS
            SELECT p.id, p.commitment_key, a.page AS promisor_id, b.page AS beneficiary_id,
                   p.action, p.source_event_id, p.source_span, p.seq, p.status, p.due_at,
                   p.due_local_date, p.due_timezone, p.snooze_until, p.evidence_event_id
            FROM current_promises p JOIN pages a ON a.id = p.promisor_id
                                    JOIN pages b ON b.id = p.beneficiary_id;
         CREATE TEMP VIEW page_signals AS
            SELECT v.page AS viewer_id, p.page AS person_id, s.kind, s.event_id,
                   s.occurred_at, s.reply_to_event_id, s.reply_ms, s.weight,
                   s.viewer_id AS original_viewer, s.person_id AS original_person
            FROM relationship_signals s JOIN pages v ON v.id = s.viewer_id
                                        JOIN pages p ON p.id = s.person_id
            WHERE v.page <> p.page AND NOT EXISTS (
                SELECT 1 FROM event_revocations r WHERE r.event_id = s.event_id);
         CREATE TEMP VIEW supported AS
            SELECT DISTINCT ce.claim_id FROM claim_evidence ce
            WHERE ce.polarity = 'supports' AND NOT EXISTS (
                SELECT 1 FROM event_revocations er WHERE er.event_id = ce.event_id);
         CREATE TEMP VIEW page_claims AS
            SELECT c.id, c.slot_key, s.page AS subject_id, c.predicate, o.page AS object_entity_id,
                   c.value_json, c.valid_from, c.valid_to, c.recorded_from, c.recorded_to,
                   c.superseded_by, c.confidence, c.provenance, c.source_event_id,
                   c.subject_id AS original_subject
            FROM claims c JOIN pages s ON s.id = c.subject_id
                          LEFT JOIN pages o ON o.id = c.object_entity_id;
         CREATE TEMP VIEW earlier_roles AS
            SELECT * FROM (
                SELECT id, lead(valid_from) OVER timeline AS next_start,
                       lead(recorded_from) OVER timeline AS next_seq
                FROM page_claims WHERE predicate = 'role' AND valid_to IS NULL
                    AND recorded_to IS NULL AND id IN supported
                WINDOW timeline AS (PARTITION BY subject_id ORDER BY valid_from, recorded_from, id)
            ) WHERE next_start IS NOT NULL;
         CREATE TEMP VIEW visible_claims AS
            SELECT * FROM page_claims WHERE recorded_to IS NULL AND id IN supported
                AND (predicate <> 'role' OR (valid_to IS NULL AND id NOT IN (SELECT id FROM earlier_roles)));"
    ))?;
    Ok(())
}

// Scope the indexed signal reads before ranking collisions. Both ids and
// timestamps in the filter refer to the original observation.
pub(crate) fn signals(filter: &str) -> String {
    format!(
        "(SELECT * FROM (
        SELECT *, row_number() OVER (
            PARTITION BY viewer_id, person_id, kind, event_id
            ORDER BY original_person <> person_id, original_viewer <> viewer_id,
                     original_person, original_viewer
        ) AS position FROM page_signals WHERE {filter}
    ) WHERE position = 1)"
    )
}
