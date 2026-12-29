//! Connection-local projections. Only redirected ids need a mapping. Keep the
//! original columns available for indexed lookups before projecting the page.
use rusqlite::Connection;

use crate::error::BrainError;

// Start with the last edge of each chain, then walk backwards. This visits
// only redirects, including for historical reads. Missing ids map to themselves.
pub(crate) fn membership(active: &str) -> String {
    format!(
        "WITH RECURSIVE active AS MATERIALIZED (
        SELECT from_id, to_id FROM entity_redirects WHERE {active}
    ), members(id, page) AS (
        SELECT from_id, to_id FROM active WHERE to_id NOT IN (SELECT from_id FROM active)
        UNION ALL
        SELECT a.from_id, m.page FROM active a JOIN members m ON a.to_id = m.id
    )"
    )
}

// The parameter must already be canonical in this transaction.
pub(crate) const MEMBERS: &str = "(SELECT ?1 UNION ALL SELECT id FROM redirects WHERE page = ?1)";

pub(crate) const SUPPORTED: &str = "EXISTS (
    SELECT 1 FROM claim_evidence ce WHERE ce.claim_id = claims.id AND ce.polarity = 'supports'
      AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = ce.event_id))";

pub(crate) fn install(conn: &Connection) -> Result<(), BrainError> {
    let current = membership("recorded_to IS NULL");
    conn.execute_batch(&format!(
        "CREATE TEMP VIEW redirects AS {current} SELECT * FROM members;
         CREATE TEMP VIEW pages AS
            SELECT e.id, coalesce(m.page,e.id) AS page FROM entities e LEFT JOIN redirects m ON m.id=e.id;
         CREATE TEMP VIEW page_aliases AS
            SELECT a.id, coalesce(m.page,a.entity_id) AS entity_id, a.kind, a.namespace, a.lookup_key, a.verified,
                   a.valid_from, a.valid_to, a.source_event_id, a.entity_id AS original_entity
            FROM entity_aliases a LEFT JOIN redirects m ON m.id = a.entity_id
            WHERE NOT EXISTS (SELECT 1 FROM event_revocations WHERE event_id = a.source_event_id);
         CREATE TEMP VIEW page_events AS
            SELECT DISTINCT e.event_id, coalesce(m.page,e.entity_id) AS entity_id, e.role
            FROM event_entities e LEFT JOIN redirects m ON m.id = e.entity_id;
         CREATE TEMP VIEW page_promises AS
            SELECT p.id, p.commitment_key, coalesce(a.page,p.promisor_id) AS promisor_id,
                   coalesce(b.page,p.beneficiary_id) AS beneficiary_id, p.action,
                   p.source_event_id, p.source_span, p.seq, p.status, p.due_at,
                   p.due_local_date, p.due_timezone, p.snooze_until, p.evidence_event_id,
                   p.promisor_id AS original_promisor, p.beneficiary_id AS original_beneficiary
            FROM current_promises p LEFT JOIN redirects a ON a.id = p.promisor_id
                                    LEFT JOIN redirects b ON b.id = p.beneficiary_id;
         CREATE TEMP VIEW page_signals AS
            SELECT coalesce(v.page,s.viewer_id) AS viewer_id, coalesce(person.page,s.person_id) AS person_id,
                   s.kind, s.event_id, s.occurred_at, s.reply_to_event_id, s.reply_ms, s.weight,
                   s.viewer_id AS original_viewer, s.person_id AS original_person
            FROM relationship_signals s LEFT JOIN redirects v ON v.id = s.viewer_id
                                        LEFT JOIN redirects person ON person.id = s.person_id
            WHERE coalesce(v.page,s.viewer_id) <> coalesce(person.page,s.person_id) AND NOT EXISTS (
                SELECT 1 FROM event_revocations r WHERE r.event_id = s.event_id);
         CREATE TEMP VIEW page_claims AS
            SELECT c.id, c.slot_key, coalesce(subject.page,c.subject_id) AS subject_id, c.predicate,
                   coalesce(o.page,c.object_entity_id) AS object_entity_id,
                   c.value_json, c.valid_from, c.valid_to, c.recorded_from, c.recorded_to,
                   c.superseded_by, c.confidence, c.provenance, c.source_event_id,
                   c.subject_id AS original_subject, c.object_entity_id AS original_object
            FROM claims c LEFT JOIN redirects subject ON subject.id = c.subject_id
                          LEFT JOIN redirects o ON o.id = c.object_entity_id;
         CREATE TEMP VIEW supported_claims AS
            SELECT * FROM claims WHERE recorded_to IS NULL AND {SUPPORTED};
         CREATE TEMP VIEW visible_claims AS
            SELECT * FROM page_claims AS claims WHERE recorded_to IS NULL AND {SUPPORTED}
                AND (predicate <> 'role' OR (valid_to IS NULL AND id = (
                    SELECT r.id FROM supported_claims r
                    WHERE r.subject_id IN (SELECT claims.subject_id UNION ALL
                        SELECT id FROM redirects WHERE page = claims.subject_id)
                    AND r.predicate = 'role' AND r.valid_to IS NULL
                    ORDER BY r.valid_from DESC, r.recorded_from DESC, r.id DESC LIMIT 1)));"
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

// Read inside the same snapshot as the query. Another connection may have
// joined or split pages since the preceding call.
pub(crate) fn has_joins(tx: &rusqlite::Transaction<'_>) -> Result<bool, BrainError> {
    Ok(tx
        .prepare_cached("SELECT 1 FROM entity_redirects WHERE recorded_to IS NULL")?
        .exists([])?)
}

pub(crate) fn promise_table(joined: bool) -> &'static str {
    if joined {
        "page_promises"
    } else {
        "current_promises"
    }
}

#[cfg(test)]
mod plans {
    use crate::{BrainStore, Commit, EntityKind};
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::{Arc, Mutex};

    // Trace the actual API statements so changing a production query also
    // changes what EXPLAIN sees. EXPLAIN names aliases, not just base tables.
    fn check(read: impl Fn(&BrainStore, &str)) {
        plans(false, read);
    }

    fn plans(whole_store: bool, read: impl Fn(&BrainStore, &str)) {
        let store = BrainStore::open_in_memory().unwrap();
        let id = store
            .create_entity(
                &Commit::new("test", "person", "hash"),
                EntityKind::Person,
                "Dana",
            )
            .unwrap()
            .value
            .id;
        let other = store
            .create_entity(
                &Commit::new("test", "other", "hash"),
                EntityKind::Person,
                "Dana Shin",
            )
            .unwrap()
            .value
            .id;
        store.save_note("test", "Dana", 1).unwrap();
        let event = store.index_note("test", "hash").unwrap().unwrap();
        for joined in [false, true] {
            if joined {
                store
                    .merge_entities(&Commit::new("test", "join", "hash"), &other, &id, &event)
                    .unwrap();
            }
            let queries = Arc::new(Mutex::new(Vec::new()));
            let trace = queries.clone();
            store
                .lock_conn()
                .unwrap()
                .trace_v2(
                    TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(move |event: TraceEvent<'_>| {
                        if let TraceEvent::Stmt(stmt, sql) = event
                            && (sql.trim_start().starts_with("SELECT")
                                || sql.trim_start().starts_with("WITH"))
                        {
                            trace.lock().unwrap().push(stmt.expanded_sql().unwrap());
                        }
                    }),
                )
                .unwrap();
            read(&store, &id);
            let sql = std::mem::take(&mut *queries.lock().unwrap());
            assert!(!sql.is_empty());
            let conn = store.lock_conn().unwrap();
            for query in sql {
                let mut stmt = conn
                    .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
                    .unwrap();
                let plan = stmt
                    .query_map([], |r| r.get::<_, String>(3))
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap();
                if whole_store {
                    // Reading every person or promise is intentional. The redirect
                    // walk must not restart in a correlated lookup for each row.
                    assert!(
                        plan.iter()
                            .filter(|s| s.as_str() == "MATERIALIZE mapping")
                            .count()
                            <= 1,
                        "{query}\n{plan:?}"
                    );
                    if query.contains("AS last_at") {
                        assert_eq!(
                            plan.iter()
                                .filter(|s| s.as_str() == "MATERIALIZE members")
                                .count(),
                            usize::from(joined),
                            "{query}\n{plan:?}"
                        );
                    }
                    assert!(
                        !plan.iter().any(|s| s.starts_with("SCAN ce ")
                            || s == "SCAN ce"
                            || s.starts_with("SCAN claim_evidence")),
                        "{query}\n{plan:?}"
                    );
                    continue;
                }
                for line in &plan {
                    if let Some(scan) = line
                        .strip_prefix("SCAN ")
                        .and_then(|s| s.split_whitespace().next())
                    {
                        assert!(
                            !matches!(
                                scan,
                                "claims"
                                    | "claim_evidence"
                                    | "promises"
                                    | "relationship_signals"
                                    | "event_entities"
                                    | "c"
                                    | "ce"
                                    | "ee"
                                    | "p"
                                    | "s"
                            ),
                            "{query}\n{plan:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn whole_store_reads_bound_membership_and_evidence_lookups() {
        plans(true, |s, _| {
            s.memory_index().unwrap();
            s.list_people().unwrap();
            s.list_promises(None).unwrap();
        });
    }

    #[test]
    fn dossier_uses_person_indexes() {
        check(|s, id| {
            s.get_dossier(id).unwrap();
        });
    }
    #[test]
    fn history_uses_person_indexes() {
        check(|s, id| {
            s.claims_for_subject(id, None).unwrap();
            s.claims_as_of(id, 1, 1).unwrap();
        });
    }
    #[test]
    fn promises_use_person_indexes() {
        check(|s, id| {
            s.list_promises(Some(id)).unwrap();
        });
    }
    #[test]
    fn linked_entities_and_episodes_use_person_indexes() {
        check(|s, id| {
            s.linked_entities(id).unwrap();
            s.entity_episodes(id, 10).unwrap();
        });
    }
    #[test]
    fn relationship_reads_use_person_indexes() {
        check(|s, id| {
            s.contact_heat_as_of("viewer", id, 0).unwrap();
            s.relationship_temperature_as_of("viewer", id, 0).unwrap();
        });
    }
    #[test]
    fn text_search_looks_up_matching_claims_by_id() {
        check(|s, _| {
            s.search("Dana").unwrap();
            s.search_documents("Dana").unwrap();
        });
    }
}
