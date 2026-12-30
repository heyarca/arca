//! Full-text search over entity display names and current claim values.
//! Trigram FTS5 handles queries of three characters or more; shorter
//! queries fall back to prefix matching over display names and aliases, the
//! way the memory engine reads one and two character Korean names.

use std::collections::HashSet;

use rusqlite::{OptionalExtension, ToSql, params, params_from_iter};

use crate::claims::{CLAIM_COLUMNS, claim_from_row};
use crate::entities::{ENTITY_COLUMNS, entity_from_row};
use crate::error::BrainError;
use crate::events::fetch_event_tx;
use crate::model::{
    Claim, ClaimPredicate, Entity, FTS_MIN_QUERY_CHARS, NewSearchDoc, SEARCH_LIMIT, SearchDoc,
    SearchDocHit, SearchResults, SimilarDocHit, WriteOutcome, rrf_fuse,
};
use crate::store::BrainStore;
use crate::store::now_ms;

const ENGLISH_STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "be", "does", "for", "from", "how", "i", "in", "is", "it", "me", "of",
    "on", "or", "the", "to", "was", "what", "when", "where", "who", "why", "will", "with", "you",
];

// Auxiliary verbs, pronouns, and connectives add noise to document questions.
const DOCUMENT_QUESTION_STOPWORDS: &[&str] = &[
    "about", "also", "at", "been", "being", "can", "could", "did", "do", "during", "had", "has",
    "have", "her", "hers", "him", "his", "its", "my", "our", "she", "should", "than", "that",
    "their", "them", "then", "there", "these", "they", "this", "those", "through", "were", "which",
    "would", "your",
];

const DOCUMENT_RERANK_LIMIT: i64 = 100;

const KOREAN_PARTICLES: &[&str] = &[
    "으로", "에서", "까지", "부터", "은", "는", "이", "가", "을", "를", "에", "의", "와", "과",
    "도", "로",
];

/// Split natural-language input into independently searchable terms. The
/// trigram index needs three characters to match, while keeping two-character
/// Korean chunks here preserves the tokenizer contract for future indexes.
pub(crate) fn query_terms(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric() && !is_hangul(c))
        .filter_map(|word| {
            let word = word.trim();
            if word.is_empty() {
                return None;
            }
            let lower = word.to_lowercase();
            if lower.is_ascii() && ENGLISH_STOPWORDS.contains(&lower.as_str()) {
                return None;
            }
            let mut normalized = word.to_string();
            if word.chars().any(is_hangul) {
                for particle in KOREAN_PARTICLES {
                    if normalized.ends_with(particle)
                        && normalized.chars().count() > particle.chars().count() + 1
                    {
                        let end = normalized.len() - particle.len();
                        normalized.truncate(end);
                        break;
                    }
                }
            }
            (normalized.chars().count() >= 2).then_some(normalized)
        })
        .collect()
}

fn is_hangul(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11ff | 0x3130..=0x318f | 0xa960..=0xa97f | 0xac00..=0xd7af | 0xd7b0..=0xd7ff)
}

/// Quote one term so user text is never read as FTS5 query syntax.
fn fts_phrase(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

fn fts_query(query: &str) -> Option<String> {
    let terms = query_terms(query)
        .into_iter()
        .filter(|term| term.chars().count() >= FTS_MIN_QUERY_CHARS)
        .map(|term| fts_phrase(&term))
        .collect::<Vec<_>>();
    (!terms.is_empty()).then(|| terms.join(" OR "))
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

fn like_contains(query: &str) -> String {
    format!(
        "%{}%",
        query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

impl BrainStore {
    /// Search with the optional local vector index. Passing `None` keeps the
    /// shipped BM25 path, so dense recall is opt-in until a configured local
    /// embedder supplies a 384-dimensional vector. When enabled, BM25 and
    /// vector rankings are fused with the shared RRF implementation.
    pub fn search_documents_hybrid(
        &self,
        query: &str,
        embedding: Option<&[f32]>,
    ) -> Result<Vec<SearchDocHit>, BrainError> {
        let bm25 = self.search_documents(query)?;
        let Some(embedding) = embedding else {
            return Ok(bm25);
        };
        let dense = self.search_similar(embedding, SEARCH_LIMIT as i64)?;
        if dense.is_empty() {
            return Ok(bm25);
        }
        let bm25_ids = bm25.iter().map(|hit| hit.id).collect::<Vec<_>>();
        let dense_ids = dense.iter().map(|hit| hit.doc_id).collect::<Vec<_>>();
        let fused = rrf_fuse(&[bm25_ids, dense_ids]);
        let mut by_id = bm25
            .into_iter()
            .map(|hit| (hit.id, hit))
            .collect::<std::collections::HashMap<_, _>>();
        for hit in self.search_docs_by_ids(&dense)? {
            by_id.entry(hit.id).or_insert(hit);
        }
        Ok(fused
            .into_iter()
            .filter_map(|(id, _)| by_id.remove(&id))
            .take(SEARCH_LIMIT)
            .collect())
    }

    fn search_docs_by_ids(&self, hits: &[SimilarDocHit]) -> Result<Vec<SearchDocHit>, BrainError> {
        if hits.is_empty() {
            return Ok(Vec::new());
        }
        self.with_tx(|tx, _| {
            let placeholders = (1..=hits.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, event_id, span_key, normalized_text FROM search_docs
                 WHERE id IN ({placeholders})
                   AND NOT EXISTS (
                     SELECT 1 FROM event_revocations er WHERE er.event_id = search_docs.event_id
                   )"
            );
            let ids = hits.iter().map(|hit| hit.doc_id).collect::<Vec<_>>();
            let rows = tx
                .prepare(&sql)
                .map_err(BrainError::from)?
                .query_map(rusqlite::params_from_iter(ids), |row| {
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

    /// Index one normalized text span of an event. `search_docs` and
    /// `search_fts` are written in the same transaction, and the FTS rowid
    /// is the document id, per the doc's index pairing. Re-delivering the
    /// same `(event, span_key)` returns the stored document.
    pub fn add_search_doc(
        &self,
        commit: &crate::model::Commit,
        input: NewSearchDoc,
    ) -> Result<WriteOutcome<SearchDoc>, BrainError> {
        self.with_tx(|tx, context| self.add_search_doc_tx(tx, context, commit, input))
    }

    pub(crate) fn add_search_doc_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        context: &mut crate::store::TxContext,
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
    }

    /// Read one indexed span by its source, excluding revoked documents.
    pub fn search_document_text(
        &self,
        event_id: &str,
        span_key: &str,
    ) -> Result<Option<String>, BrainError> {
        self.with_tx(|tx, _| {
            Ok(tx
                .query_row(
                    "SELECT normalized_text FROM search_docs WHERE event_id = ?1 AND span_key = ?2
                 AND NOT EXISTS (SELECT 1 FROM event_revocations WHERE event_id = ?1)",
                    params![event_id, span_key],
                    |row| row.get(0),
                )
                .optional()?)
        })
    }

    /// Full-text search over indexed event spans, ranked by term coverage
    /// and BM25. Revoked source events are excluded. Short Hangul terms
    /// also count toward coverage, including in the substring fallback.
    pub fn search_documents(&self, query: &str) -> Result<Vec<SearchDocHit>, BrainError> {
        let terms = query_terms(query.trim());
        if terms.is_empty()
            || (terms
                .iter()
                .all(|term| term.chars().count() < FTS_MIN_QUERY_CHARS)
                && !terms.iter().any(|term| term.chars().any(is_hangul)))
        {
            return Ok(Vec::new());
        }
        self.with_tx(|tx, _| {
            let mut terms_for_fts: Vec<_> = terms
                .iter()
                .filter(|term| term.chars().count() >= FTS_MIN_QUERY_CHARS)
                .map(|term| term.to_lowercase())
                .collect();
            if terms.len() > 1 {
                let content_terms: Vec<_> = terms_for_fts
                    .iter()
                    .filter(|term| !DOCUMENT_QUESTION_STOPWORDS.contains(&term.as_str()))
                    .cloned()
                    .collect();
                if !content_terms.is_empty() {
                    terms_for_fts = content_terms;
                }
            }
            let fts_terms: Vec<_> = terms_for_fts.iter().map(|term| fts_phrase(term)).collect();
            let distinct_terms: HashSet<_> = terms_for_fts
                .into_iter()
                .chain(
                    terms
                        .iter()
                        .filter(|term| {
                            term.chars().count() < FTS_MIN_QUERY_CHARS
                                && term.chars().any(is_hangul)
                        })
                        .map(|term| term.to_lowercase()),
                )
                .collect();
            let rerank = distinct_terms.len() > 1;
            // Bound the work of coverage ranking before cutting to SEARCH_LIMIT.
            let candidate_limit = if rerank {
                DOCUMENT_RERANK_LIMIT
            } else {
                SEARCH_LIMIT as i64
            };
            let (sql, values): (String, Vec<Box<dyn ToSql>>) = if !fts_terms.is_empty() {
                (
                    "SELECT docs.id, docs.event_id, docs.span_key, docs.normalized_text \
                     FROM search_fts
                     JOIN search_docs docs ON docs.id = search_fts.rowid
                     WHERE search_fts MATCH ?1
                       AND NOT EXISTS (
                         SELECT 1 FROM event_revocations er WHERE er.event_id = docs.event_id
                       )
                     ORDER BY bm25(search_fts), docs.id
                     LIMIT ?2"
                        .to_string(),
                    vec![Box::new(fts_terms.join(" OR ")), Box::new(candidate_limit)],
                )
            } else {
                let conditions = terms
                    .iter()
                    .enumerate()
                    .map(|(index, _)| {
                        format!("docs.normalized_text LIKE ?{} ESCAPE '\\'", index + 2)
                    })
                    .collect::<Vec<_>>()
                    .join(" OR ");
                let mut values: Vec<Box<dyn ToSql>> = vec![Box::new(candidate_limit)];
                values.extend(
                    terms
                        .iter()
                        .map(|term| Box::new(like_contains(term)) as Box<dyn ToSql>),
                );
                (
                    format!(
                        "SELECT docs.id, docs.event_id, docs.span_key, docs.normalized_text \
                         FROM search_docs docs
                         WHERE ({conditions})
                           AND NOT EXISTS (
                             SELECT 1 FROM event_revocations er WHERE er.event_id = docs.event_id
                           )
                         ORDER BY docs.id
                         LIMIT ?1"
                    ),
                    values,
                )
            };
            let mut statement = tx.prepare(&sql).map_err(BrainError::from)?;
            let mut rows = statement
                .query_map(
                    params_from_iter(values.iter().map(|value| value.as_ref())),
                    |row| {
                        Ok(SearchDocHit {
                            id: row.get(0)?,
                            event_id: row.get(1)?,
                            span_key: row.get(2)?,
                            normalized_text: row.get(3)?,
                        })
                    },
                )
                .map_err(BrainError::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(BrainError::from)?;
            if rerank {
                // Stable sorting keeps BM25 or original document order for ties.
                rows.sort_by_cached_key(|doc| {
                    let text = doc.normalized_text.to_lowercase();
                    std::cmp::Reverse(
                        distinct_terms
                            .iter()
                            .filter(|term| text.contains(term.as_str()))
                            .count(),
                    )
                });
                rows.truncate(SEARCH_LIMIT);
            }
            Ok(rows)
        })
    }

    /// Search entity names and current claim values. Claims sourced from
    /// revoked events, superseded claims, and entities merged away are not
    /// returned.
    pub fn search(&self, query: &str) -> Result<SearchResults, BrainError> {
        self.search_only(query, &[])
    }

    /// [`search`](Self::search) with claims of these predicates only, before the limit, so that
    /// many matches of another kind cannot push them out. No predicate means every one.
    pub fn search_only(
        &self,
        query: &str,
        predicates: &[ClaimPredicate],
    ) -> Result<SearchResults, BrainError> {
        let kinds = predicate_filter(predicates);
        let query = query.trim();
        if query.is_empty() {
            return Ok(SearchResults {
                entities: Vec::new(),
                claims: Vec::new(),
            });
        }
        self.with_tx(|tx, _| {
            if let Some(fts_query) = fts_query(query) {
                let entities: Vec<Entity> = tx
                    .prepare(&format!(
                        "SELECT {ENTITY_COLUMNS} FROM entity_fts
                         JOIN entities ON entities.id = entity_fts.entity_id
                         WHERE entity_fts MATCH ?1
                         ORDER BY bm25(entity_fts), entities.display_name, entities.id"
                    ))
                    .map_err(BrainError::from)?
                    .query_map(params![fts_query.clone()], entity_from_row)
                    .map_err(BrainError::from)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(BrainError::from)?;
                let claims: Vec<Claim> = tx
                    .prepare(&format!(
                        "SELECT {CLAIM_COLUMNS} FROM claim_fts
                         CROSS JOIN visible_claims AS claims ON claims.id = claim_fts.claim_id
                         WHERE claim_fts MATCH ?1 AND {kinds}
                         ORDER BY bm25(claim_fts), claims.id
                         LIMIT ?2"
                    ))
                    .map_err(BrainError::from)?
                    .query_map(params![fts_query, SEARCH_LIMIT as i64], claim_from_row)
                    .map_err(BrainError::from)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(BrainError::from)?;
                Ok(SearchResults {
                    entities: canonical_hits(tx, entities)?,
                    claims,
                })
            } else {
                let pattern = like_prefix(query);
                let now = now_ms();
                let entities: Vec<Entity> = tx
                    .prepare(
                        "SELECT DISTINCT entities.id AS id, entities.kind AS kind, \
                         entities.display_name AS display_name, entities.created_seq AS created_seq
                         FROM entities
                         LEFT JOIN page_aliases AS entity_aliases
                           ON entity_aliases.entity_id = entities.id
                          AND entity_aliases.lookup_key LIKE ?1 ESCAPE '\\'
                          AND (entity_aliases.valid_to IS NULL OR entity_aliases.valid_to > ?2)
                         WHERE (entities.display_name LIKE ?1 ESCAPE '\\'
                                OR entity_aliases.entity_id IS NOT NULL)
                         ORDER BY entities.display_name, entities.id",
                    )
                    .map_err(BrainError::from)?
                    .query_map(params![pattern, now], entity_from_row)
                    .map_err(BrainError::from)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(BrainError::from)?;
                let terms = query_terms(query);
                let claims = if terms.iter().any(|term| term.chars().any(is_hangul)) {
                    let conditions = terms
                        .iter()
                        .enumerate()
                        .map(|(index, _)| format!("value_json LIKE ?{} ESCAPE '\\'", index + 1))
                        .collect::<Vec<_>>()
                        .join(" OR ");
                    let mut values: Vec<Box<dyn rusqlite::ToSql>> = terms
                        .iter()
                        .map(|term| Box::new(like_contains(term)) as Box<dyn rusqlite::ToSql>)
                        .collect();
                    values.push(Box::new(SEARCH_LIMIT as i64));
                    let sql = format!(
                        "SELECT {CLAIM_COLUMNS} FROM visible_claims AS claims
                         WHERE ({conditions}) AND {kinds}
                         ORDER BY claims.valid_from DESC, claims.id LIMIT ?{}",
                        terms.len() + 1
                    );
                    tx.prepare(&sql)
                        .map_err(BrainError::from)?
                        .query_map(
                            rusqlite::params_from_iter(values.iter().map(|v| v.as_ref())),
                            claim_from_row,
                        )
                        .map_err(BrainError::from)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(BrainError::from)?
                } else {
                    Vec::new()
                };
                Ok(SearchResults {
                    entities: canonical_hits(tx, entities)?,
                    claims,
                })
            }
        })
    }
}

/// Predicates are a closed list of our own words, so they can stand in the statement.
pub(crate) fn predicate_filter(predicates: &[ClaimPredicate]) -> String {
    if predicates.is_empty() {
        return "1".into();
    }
    let words: Vec<_> = predicates
        .iter()
        .map(|p| format!("'{}'", p.as_str()))
        .collect();
    format!("claims.predicate IN ({})", words.join(","))
}

fn canonical_hits(
    tx: &rusqlite::Transaction<'_>,
    entities: Vec<Entity>,
) -> Result<Vec<Entity>, BrainError> {
    let mut seen = std::collections::HashSet::new();
    let mut hits = Vec::new();
    for entity in entities {
        let id = crate::entities::resolve_redirect_tx(tx, &entity.id)?;
        if seen.insert(id.clone()) {
            if id == entity.id {
                hits.push(entity);
            } else if let Some(target) = crate::entities::fetch_entity_tx(tx, &id)? {
                hits.push(target);
            }
            if hits.len() == SEARCH_LIMIT {
                break;
            }
        }
    }
    Ok(hits)
}
