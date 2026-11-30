//! The Brain SQLite store. One connection behind a mutex, foreign keys on,
//! schema versioned with `user_version`, and every mutation written in a
//! single transaction together with its commit receipt and FTS index rows.
//! Blocking by design; async callers wrap it in `tokio::task::spawn_blocking`
//! the same way the Harness service does.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::BrainError;
use crate::model::{Commit, Entity};
use crate::schema::{SCHEMA, SCHEMA_VERSION};

/// The Brain data store for one collection.
pub struct BrainStore {
    conn: Mutex<Connection>,
    /// Last commit timestamp handed out. Monotonic so `recorded_at` keeps
    /// increasing even when the host clock jumps backwards.
    recorded_clock: AtomicI64,
}

/// A recorded commit receipt: the ledger sequence and the recording time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CommitRecord {
    pub seq: i64,
    pub recorded_at: i64,
    pub replayed: bool,
}

/// Current UTC time in epoch milliseconds. A host clock before the epoch
/// records as 0 rather than failing every write.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|delta| delta.as_millis() as i64)
        .unwrap_or(0)
}

/// Wrap a row-decoding failure so the column and the cause stay visible.
pub(crate) fn bad_stored<E>(column_index: usize, error: E) -> rusqlite::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    rusqlite::Error::FromSqlConversionFailure(
        column_index,
        rusqlite::types::Type::Text,
        Box::new(error),
    )
}

impl BrainStore {
    /// Open an in-memory store. Every schema table lives in one SQLite
    /// database that disappears when the store is dropped.
    pub fn open_in_memory() -> Result<BrainStore, BrainError> {
        let conn = Connection::open_in_memory()?;
        Self::initialize(conn)
    }

    /// Open (or create) a file-backed store in WAL mode.
    pub fn open(path: &Path) -> Result<BrainStore, BrainError> {
        let conn = Connection::open(path)?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(BrainError::from)?;
        Self::initialize(conn)
    }

    fn initialize(conn: Connection) -> Result<BrainStore, BrainError> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(BrainError::from)?;
        match version {
            0 => {
                conn.execute_batch(SCHEMA)?;
                conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
            }
            SCHEMA_VERSION => {}
            other => {
                return Err(BrainError::Internal(format!(
                    "unsupported brain schema version {other}"
                )));
            }
        }
        Ok(BrainStore {
            conn: Mutex::new(conn),
            recorded_clock: AtomicI64::new(0),
        })
    }

    /// Run one body inside a single write transaction. An error from the body
    /// rolls the transaction back before propagating.
    pub(crate) fn with_tx<T>(
        &self,
        body: impl FnOnce(&Transaction<'_>) -> Result<T, BrainError>,
    ) -> Result<T, BrainError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| BrainError::Internal("brain store lock poisoned".to_string()))?;
        let tx = conn.transaction()?;
        let result = body(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    /// The next monotonic recording timestamp for a commit.
    fn next_recorded_at(&self) -> i64 {
        let now = now_ms();
        let mut previous = self.recorded_clock.load(Ordering::SeqCst);
        loop {
            let next = if now > previous { now } else { previous + 1 };
            match self.recorded_clock.compare_exchange(
                previous,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return next,
                Err(observed) => previous = observed,
            }
        }
    }

    /// Record the commit receipt for a mutating command, or recognize a
    /// replay. Same `(device_id, command_id)` with the same `request_hash`
    /// returns the original receipt with `replayed = true`; a different hash
    /// is a conflict because the command id was reused for another body.
    pub(crate) fn record_commit_tx(
        &self,
        tx: &Transaction<'_>,
        commit: &Commit,
    ) -> Result<CommitRecord, BrainError> {
        if commit.device_id.trim().is_empty()
            || commit.command_id.trim().is_empty()
            || commit.request_hash.trim().is_empty()
        {
            return Err(BrainError::Invalid(
                "commit requires non-empty device_id, command_id, and request_hash".to_string(),
            ));
        }
        let existing = tx
            .query_row(
                "SELECT seq, recorded_at, request_hash FROM commits
                 WHERE device_id = ?1 AND command_id = ?2",
                params![commit.device_id, commit.command_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(BrainError::from)?;
        if let Some((seq, recorded_at, request_hash)) = existing {
            if request_hash != commit.request_hash {
                return Err(BrainError::Conflict(format!(
                    "command {} on device {} was already recorded with a different body",
                    commit.command_id, commit.device_id
                )));
            }
            return Ok(CommitRecord {
                seq,
                recorded_at,
                replayed: true,
            });
        }
        let recorded_at = self.next_recorded_at();
        tx.execute(
            "INSERT INTO commits (recorded_at, device_id, command_id, request_hash)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                recorded_at,
                commit.device_id,
                commit.command_id,
                commit.request_hash
            ],
        )
        .map_err(BrainError::from)?;
        Ok(CommitRecord {
            seq: tx.last_insert_rowid(),
            recorded_at,
            replayed: false,
        })
    }

    /// The active schema version (`user_version`), for diagnostics.
    pub fn schema_version(&self) -> Result<i64, BrainError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| BrainError::Internal("brain store lock poisoned".to_string()))?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(BrainError::from)?;
        Ok(version)
    }

    /// Fetch one entity by id, following no redirects.
    pub fn get_entity(&self, entity_id: &str) -> Result<Entity, BrainError> {
        self.with_tx(|tx| {
            crate::entities::fetch_entity_tx(tx, entity_id)?
                .ok_or_else(|| BrainError::NotFound(format!("entity {entity_id}")))
        })
    }
}
