//! The vector recall half of the search stack. The `search_vec` table
//! exists only after the sqlite-vec extension is loaded, exactly as the
//! memory engine prescribes ("the vector table is created after sqlite-vec
//! is loaded"); without the extension the store keeps answering from FTS5
//! and the graph, which is the doc's degraded mode. The nearest-neighbor
//! query drops candidates whose source event was revoked instead of serving
//! the raw top-k. Embeddings travel as little-endian float32 blobs, the
//! sqlite-vec wire format.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::BrainError;
use crate::model::{EMBEDDING_DIMENSION, SimilarDocHit};
use crate::store::BrainStore;

const VEC_TABLE: &str = "search_vec";

/// One unsafe boundary the crate-level policy must permit: rusqlite marks
/// extension loading unsafe because it hands out a raw sqlite3 pointer. Both
/// calls run on this store's own connection with a caller-supplied path and
/// no aliased state.
fn load_sqlite_extension(conn: &Connection, extension_path: &Path) -> bool {
    #[allow(unsafe_code)]
    unsafe {
        if conn.load_extension_enable().is_err() {
            return false;
        }
        if conn.load_extension(extension_path, None::<&str>).is_err() {
            return false;
        }
    }
    true
}

fn embedding_blob(embedding: &[f32]) -> Vec<u8> {
    embedding
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

impl BrainStore {
    /// Load the sqlite-vec extension from `extension_path` and create the
    /// vector index (`search_vec`, cosine distance, 384 dimensions) if it is
    /// not present yet. Returns `false` — the doc's degraded, FTS-only mode
    /// — when the extension cannot be loaded; store writes never fail
    /// because of this.
    pub fn enable_vector_search(&self, extension_path: &Path) -> Result<bool, BrainError> {
        let conn = self.lock_conn()?;
        if !load_sqlite_extension(&conn, extension_path) {
            return Ok(false);
        }
        conn.execute_batch(&format!(
            "CREATE VIRTUAL TABLE IF NOT EXISTS {VEC_TABLE} USING \\
             vec0(doc_id INTEGER PRIMARY KEY, embedding FLOAT[{EMBEDDING_DIMENSION}] \\
             distance_metric=cosine);"
        ))
        .map_err(BrainError::from)?;
        self.vector_enabled_on(&conn)
    }

    /// Whether the vector index exists (sqlite-vec loaded at least once).
    pub fn vector_search_enabled(&self) -> Result<bool, BrainError> {
        let conn = self.lock_conn()?;
        self.vector_enabled_on(&conn)
    }

    fn vector_enabled_on(&self, conn: &Connection) -> Result<bool, BrainError> {
        let present: Option<String> = conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![VEC_TABLE],
                |row| row.get(0),
            )
            .optional()
            .map_err(BrainError::from)?;
        Ok(present.is_some())
    }

    /// Store (or replace) the embedding of one search document. The call is
    /// an upsert keyed by the document id, so re-embedding after a model
    /// change overwrites in place. Requires the vector index.
    pub fn set_document_embedding(&self, doc_id: i64, embedding: &[f32]) -> Result<(), BrainError> {
        if embedding.len() != EMBEDDING_DIMENSION {
            return Err(BrainError::Invalid(format!(
                "embedding must have {EMBEDDING_DIMENSION} dimensions, got {}",
                embedding.len()
            )));
        }
        let conn = self.lock_conn()?;
        if !self.vector_enabled_on(&conn)? {
            return Err(BrainError::Invalid(
                "vector search is not enabled; load sqlite-vec first".to_string(),
            ));
        }
        let tx = conn.unchecked_transaction().map_err(BrainError::from)?;
        tx.execute("DELETE FROM search_vec WHERE doc_id = ?1", params![doc_id])
            .map_err(BrainError::from)?;
        tx.execute(
            "INSERT INTO search_vec (doc_id, embedding) VALUES (?1, ?2)",
            params![doc_id, embedding_blob(embedding)],
        )
        .map_err(BrainError::from)?;
        tx.commit().map_err(BrainError::from)?;
        Ok(())
    }

    /// Nearest neighbors of `embedding` among indexed documents. Revoked
    /// sources are filtered out before hits are returned; the remaining
    /// count can therefore be smaller than `limit`.
    pub fn search_similar(
        &self,
        embedding: &[f32],
        limit: i64,
    ) -> Result<Vec<SimilarDocHit>, BrainError> {
        if embedding.len() != EMBEDDING_DIMENSION {
            return Err(BrainError::Invalid(format!(
                "embedding must have {EMBEDDING_DIMENSION} dimensions, got {}",
                embedding.len()
            )));
        }
        if limit <= 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        if !self.vector_enabled_on(&conn)? {
            return Err(BrainError::Invalid(
                "vector search is not enabled; load sqlite-vec first".to_string(),
            ));
        }
        let mut statement = conn
            .prepare(
                "SELECT v.doc_id, docs.event_id, docs.span_key, v.distance \\
                 FROM (SELECT doc_id, distance FROM search_vec \\
                       WHERE embedding MATCH ?1 AND k = ?2) v
                 JOIN search_docs docs ON docs.id = v.doc_id
                 WHERE NOT EXISTS (
                   SELECT 1 FROM event_revocations er WHERE er.event_id = docs.event_id
                 )",
            )
            .map_err(BrainError::from)?;
        let rows = statement
            .query_map(params![embedding_blob(embedding), limit], |row| {
                Ok(SimilarDocHit {
                    doc_id: row.get(0)?,
                    event_id: row.get(1)?,
                    span_key: row.get(2)?,
                    distance: row.get(3)?,
                })
            })
            .map_err(BrainError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(BrainError::from)?;
        Ok(rows)
    }
}
