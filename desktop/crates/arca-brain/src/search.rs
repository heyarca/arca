//! Full-text search over entity display names and current claim values.
//! Trigram FTS5 handles queries of three characters or more; shorter
//! queries fall back to prefix matching over display names and aliases, the
//! way the memory engine reads one and two character Korean names.

use rusqlite::params;

use crate::claims::{CLAIM_COLUMNS, claim_from_row};
use crate::entities::{ENTITY_COLUMNS, entity_from_row};
use crate::error::BrainError;
use crate::model::{Claim, Entity, FTS_MIN_QUERY_CHARS, SEARCH_LIMIT, SearchResults};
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
        self.with_tx(|tx| {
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
