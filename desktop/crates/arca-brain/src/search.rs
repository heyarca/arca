//! Full-text search over entity display names and current claim values.
//! Trigram FTS5 handles queries of three characters or more; shorter
//! queries fall back to prefix matching over display names and aliases, the
//! way the memory engine reads one and two character Korean names.

use rusqlite::{OptionalExtension, params};

use crate::claims::{CLAIM_COLUMNS, claim_from_row};
use crate::entities::{ENTITY_COLUMNS, entity_from_row};
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{
    Claim, Entity, FTS_MIN_QUERY_CHARS, NewSearchDoc, SEARCH_LIMIT, SearchDoc, SearchDocHit,
    SearchResults, WriteOutcome,
};
use crate::store::BrainStore;
use crate::store::now_ms;

/// Wrap the query as one FTS5 phrase so user text is never read as query
/// syntax; with the trigram tokenizer a quoted phrase is a substring match.
fn fts_phrase(query: &str) -> String {
    format!("\"{}\"", query.replace('"', "\"\""))
}

/// Escape LIKE wildcards and build a prefix pattern.
fn like_prefix(query: &str) -> String {
    format!(
        "{}%",
        query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

impl BrainStore {
    /// Index one normalized text span of an event. `search_docs` and
    /// `search_fts` are written in the same transaction, and the FTS rowid
    /// is the document id, per the doc's index pairing. Re-delivering the
    /// same `(event, span_key)` returns the stored document.
    pub fn add_search_doc(
        &self,
        commit: &crate::model::Commit,
        input: NewSearchDoc,
    ) -> Result<WriteOutcome<SearchDoc>, BrainError> {
        if input.span_key.trim().is_empty() {
            return Err(BrainError::Invalid(
                "span_key must not be empty".to_string(),
            ));
        }
        if input.normalized_text.trim().is_empty() {
            return Err(BrainError::Invalid(
                "normalized_text must not be empty".to_string(),
            ));
        }
        self.with_tx(|tx, context| {
            if fetch_event_tx(tx, &input.event_id)?.is_none() {
                return Err(BrainError::NotFound(format!("event {}", input.event_id)));
            }
            let existing: Option<SearchDoc> = tx
                .query_row(
                    "SELECT id, event_id, span_key, normalized_text FROM search_docs \
                     WHERE event_id = ?1 AND span_key = ?2",
                    params![input.event_id, input.span_key],
                    |row| {
                        Ok(SearchDoc {
                            id: row.get(0)?,
                            event_id: row.get(1)?,
                            span_key: row.get(2)?,
                            normalized_text: row.get(3)?,
                        })
                    },
                )
                .optional()
                .map_err(BrainError::from)?;
            if let Some(doc) = existing {
                return Ok(WriteOutcome::existing(doc));
            }
            let receipt = self.record_commit_tx(tx, context, commit)?;
            if receipt.replayed {
                return Err(BrainError::Internal(format!(
                    "commit {} replayed but its search document is missing",
                    commit.command_id
                )));
            }
            tx.execute(
                "INSERT INTO search_docs (event_id, span_key, normalized_text) \
                 VALUES (?1, ?2, ?3)",
                params![input.event_id, input.span_key, input.normalized_text],
            )
            .map_err(BrainError::from)?;
            let doc_id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO search_fts (rowid, normalized_text) VALUES (?1, ?2)",
                params![doc_id, input.normalized_text],
            )
            .map_err(BrainError::from)?;
            Ok(WriteOutcome::fresh(SearchDoc {
                id: doc_id,
                event_id: input.event_id,
                span_key: input.span_key,
                normalized_text: input.normalized_text,
            }))
        })
    }

    /// Full-text search over indexed event spans, ranked by bm25. Documents
    /// whose source event was revoked are dropped before results are
    /// returned, per the doc's re-check rule. Queries shorter than the
    /// trigram minimum return nothing.
    pub fn search_documents(&self, query: &str) -> Result<Vec<SearchDocHit>, BrainError> {
        let query = query.trim();
        if query.chars().count() < FTS_MIN_QUERY_CHARS {
            return Ok(Vec::new());
        }
        let phrase = fts_phrase(query);
        self.with_tx(|tx, _| {
            let mut statement = tx
                .prepare(
                    "SELECT docs.id, docs.event_id, docs.span_key, docs.normalized_text \
                     FROM search_fts
                     JOIN search_docs docs ON docs.id = search_fts.rowid
                     WHERE search_fts MATCH ?1
                       AND NOT EXISTS (
                         SELECT 1 FROM event_revocations er WHERE er.event_id = docs.event_id
                       )
                     ORDER BY bm25(search_fts), docs.id
                     LIMIT ?2",
                )
                .map_err(BrainError::from)?;
            let rows = statement
                .query_map(params![phrase, SEARCH_LIMIT as i64], |row| {
                    Ok(SearchDocHit {
                        id: row.get(0)?,
                        event_id: row.get(1)?,
                        span_key: row.get(2)?,
                        normalized_text: row.get(3)?,
                    })
                })
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            Ok(rows)
        })
    }

    /// Search entity names and current claim values. Claims sourced from
    /// revoked events, superseded claims, and entities merged away are not
    /// returned.
    pub fn search(&self, query: &str) -> Result<SearchResults, BrainError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(SearchResults {
                entities: Vec::new(),
                claims: Vec::new(),
            });
        }
        self.with_tx(|tx, _| {
            if query.chars().count() >= FTS_MIN_QUERY_CHARS {
                let phrase = fts_phrase(query);
                let entities: Vec<Entity> = tx
                    .prepare(&format!(
                        "SELECT {ENTITY_COLUMNS} FROM entity_fts
                         JOIN entities ON entities.id = entity_fts.entity_id
                         WHERE entity_fts MATCH ?1
                         ORDER BY bm25(entity_fts), entities.display_name, entities.id
                         LIMIT ?2"
                    ))
                    .map_err(BrainError::from)?
                    .query_map(params![phrase, SEARCH_LIMIT as i64], entity_from_row)
                    .map_err(BrainError::from)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(BrainError::from)?;
                let claims: Vec<Claim> = tx
                    .prepare(&format!(
                        "SELECT {CLAIM_COLUMNS} FROM claim_fts
                         JOIN claims ON claims.id = claim_fts.claim_id
                         WHERE claim_fts MATCH ?1
                           AND claims.recorded_to IS NULL
                           AND NOT EXISTS (
                             SELECT 1 FROM event_revocations er
                             WHERE er.event_id = claims.source_event_id
                           )
                         ORDER BY bm25(claim_fts), claims.id
                         LIMIT ?2"
                    ))
                    .map_err(BrainError::from)?
                    .query_map(params![phrase, SEARCH_LIMIT as i64], claim_from_row)
                    .map_err(BrainError::from)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(BrainError::from)?;
                Ok(SearchResults { entities, claims })
            } else {
                let pattern = like_prefix(query);
                let now = now_ms();
                let entities: Vec<Entity> = tx
                    .prepare(
                        "SELECT entities.id AS id, entities.kind AS kind, \
                         entities.display_name AS display_name, entities.created_seq AS created_seq
                         FROM entities
                         LEFT JOIN entity_aliases
                           ON entity_aliases.entity_id = entities.id
                          AND entity_aliases.lookup_key LIKE ?1 ESCAPE '\\'
                          AND (entity_aliases.valid_to IS NULL OR entity_aliases.valid_to > ?2)
                         WHERE (entities.display_name LIKE ?1 ESCAPE '\\'
                                OR entity_aliases.entity_id IS NOT NULL)
                           AND NOT EXISTS (
                             SELECT 1 FROM entity_redirects r
                             WHERE r.from_id = entities.id AND r.recorded_to IS NULL
                           )
                         ORDER BY entities.display_name, entities.id
                         LIMIT ?3",
                    )
                    .map_err(BrainError::from)?
                    .query_map(params![pattern, now, SEARCH_LIMIT as i64], entity_from_row)
                    .map_err(BrainError::from)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(BrainError::from)?;
                Ok(SearchResults {
                    entities,
                    claims: Vec::new(),
                })
            }
        })
    }
}
