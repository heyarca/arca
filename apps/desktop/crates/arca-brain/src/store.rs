//! The Brain SQLite store. One connection behind a mutex, foreign keys on,
//! schema versioned with `user_version`, and every mutation written in a
//! single transaction together with its commit receipt and search index
//! rows. After a transaction commits, the affected entity ids are published
//! on the in-process change feed. Blocking by design; async callers wrap it
//! in `tokio::task::spawn_blocking` the same way the Harness service does.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::BrainError;
use crate::model::{ChangeEvent, Commit, Entity};
use crate::schema::{
    LEGACY_IMPORT_EVENT_ID, MIGRATION_V2, MIGRATION_V3, MIGRATION_V4, OLDEST_MIGRATABLE_VERSION,
    SCHEMA, SCHEMA_VERSION,
};

/// The Brain data store for one collection.
pub struct BrainStore {
    conn: Mutex<Connection>,
    subscribers: Mutex<Vec<Sender<ChangeEvent>>>,
    /// Last commit timestamp handed out. Monotonic so `recorded_at` keeps
    /// increasing even when the host clock jumps backwards.
    recorded_clock: AtomicI64,
}

/// Accumulates what one write transaction changed. The change event is
/// published only after the transaction commits, and only when at least one
/// entity was affected; replayed commands record nothing.
#[derive(Default)]
pub(crate) struct TxContext {
    seq: Option<i64>,
    device_id: Option<String>,
    command_id: Option<String>,
    entity_ids: Vec<String>,
}

impl TxContext {
    pub(crate) fn record_commit(&mut self, receipt: &CommitRecord, commit: &Commit) {
        if receipt.replayed {
            return;
        }
        self.seq = Some(receipt.seq);
        self.device_id = Some(commit.device_id.clone());
        self.command_id = Some(commit.command_id.clone());
    }

    pub(crate) fn touch(&mut self, entity_id: &str) {
        if !self.entity_ids.iter().any(|id| id == entity_id) {
            self.entity_ids.push(entity_id.to_string());
        }
    }

    fn into_event(self) -> Option<ChangeEvent> {
        if self.entity_ids.is_empty() {
            return None;
        }
        Some(ChangeEvent {
            seq: self.seq,
            device_id: self.device_id,
            command_id: self.command_id,
            entity_ids: self.entity_ids,
        })
    }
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

fn column_exists(tx: &Connection, table: &str, column: &str) -> Result<bool, BrainError> {
    let mut statement = tx
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(BrainError::from)?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(BrainError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(BrainError::from)?;
    Ok(names.iter().any(|name| name == column))
}

impl BrainStore {
    /// Open an in-memory store. Every schema table lives in one SQLite
    /// database that disappears when the store is dropped.
    pub fn open_in_memory() -> Result<BrainStore, BrainError> {
        let conn = Connection::open_in_memory()?;
        Self::initialize(conn)
    }

    /// Open (or create) a file-backed store in WAL mode. Databases created by
    /// an earlier schema version migrate forward in one transaction each.
    pub fn open(path: &Path) -> Result<BrainStore, BrainError> {
        let conn = Connection::open(path)?;
        // The chat memory and the meeting writer share one file; wait out the
        // other writer's transaction instead of failing with SQLITE_BUSY.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(BrainError::from)?;
        Self::initialize(conn)
    }

    /// Desktop entities and promises belong to one collection. Bind a legacy
    /// account-directory database on first use and reject a different owner.
    pub fn open_for_owner(path: &Path, owner: &str) -> Result<BrainStore, BrainError> {
        let store = Self::open(path)?;
        store.with_tx(|tx, _| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS desktop_owner (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1), owner TEXT NOT NULL
            ) STRICT",
            )?;
            tx.execute(
                // Older highlight receipts used the collection's synthetic "Me"
                // entity. Reaction receipts carry the signed-in account id.
                "INSERT OR IGNORE INTO desktop_owner
                 SELECT 1, ?1 WHERE NOT EXISTS (SELECT 1 FROM desktop_owner)
                 AND NOT EXISTS (SELECT 1 FROM gesture_receipts
                     WHERE action LIKE 'reaction:%' AND user_id <> ?1)",
                [owner],
            )?;
            let matches: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM desktop_owner WHERE owner = ?1)",
                [owner],
                |r| r.get(0),
            )?;
            if !matches {
                return Err(BrainError::Conflict(
                    "desktop collection owner mismatch".into(),
                ));
            }
            Ok(())
        })?;
        Ok(store)
    }

    fn initialize(conn: Connection) -> Result<BrainStore, BrainError> {
        let mut conn = conn;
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
            OLDEST_MIGRATABLE_VERSION..SCHEMA_VERSION => {
                if version < 2 {
                    let migration = MIGRATION_V2
                        .replace("{NOW_MS}", &now_ms().to_string())
                        .replace("{LEGACY_EVENT}", LEGACY_IMPORT_EVENT_ID);
                    let tx = conn.transaction()?;
                    tx.execute_batch(&migration)?;
                    if !column_exists(&tx, "claims", "provenance")? {
                        return Err(BrainError::Internal(
                            "migration ran but claims.provenance is missing".to_string(),
                        ));
                    }
                    tx.execute_batch("PRAGMA user_version = 2;")?;
                    tx.commit()?;
                }
                // The table rebuilds need foreign keys off for their duration
                // (the pragma is a no-op inside a transaction), then check
                // every reference before the version stamp commits.
                conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
                let migrated = (|| {
                    let tx = conn.transaction()?;
                    if version < 3 {
                        tx.execute_batch(MIGRATION_V3)?;
                    }
                    if version < 4 {
                        tx.execute_batch(MIGRATION_V4)?;
                    }
                    let broken: Option<String> = tx
                        .query_row("PRAGMA foreign_key_check", [], |row| row.get(0))
                        .optional()
                        .map_err(BrainError::from)?;
                    if let Some(table) = broken {
                        return Err(BrainError::Internal(format!(
                            "schema migration left a broken reference in {table}"
                        )));
                    }
                    tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
                    tx.commit()?;
                    Ok::<(), BrainError>(())
                })();
                conn.execute_batch("PRAGMA foreign_keys = ON;")?;
                migrated?;
            }
            other => {
                return Err(BrainError::Internal(format!(
                    "unsupported brain schema version {other}"
                )));
            }
        }
        // Tables added after schema v3 that need no migration: created when missing.
        conn.execute_batch(crate::notes::NOTES_TABLE)?;
        conn.execute_batch(crate::person_merges::SCHEMA_V1)?;
        // Older clients move observations to the survivor. Their redirects must
        // remain irreversible, including ones they add after opening this store.
        if !column_exists(&conn, "entity_redirects", "reversible")? {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if !column_exists(&tx, "entity_redirects", "reversible")? {
                tx.execute_batch(
                    "ALTER TABLE entity_redirects ADD COLUMN reversible INTEGER NOT NULL DEFAULT 0",
                )?;
            }
            tx.commit()?;
        }
        crate::person_views::install(&conn)?;
        Ok(BrainStore {
            conn: Mutex::new(conn),
            subscribers: Mutex::new(Vec::new()),
            recorded_clock: AtomicI64::new(0),
        })
    }

    /// Subscribe to the change feed. Every subscriber receives, in commit
    /// order, one [`ChangeEvent`] per write transaction that affected at
    /// least one entity. The feed is in-process and unbounded: drain the
    /// receiver; dropping it stops delivery.
    pub fn subscribe(&self) -> ChangeSubscription {
        let (sender, receiver) = channel();
        match self.subscribers.lock() {
            Ok(mut subscribers) => subscribers.push(sender),
            Err(_) => {
                // A poisoned subscriber list only means one prior publish
                // panicked mid-send, which cannot happen: sends are
                // non-blocking and errors are pruned, not unwrapped.
            }
        }
        ChangeSubscription { receiver }
    }

    /// Publish one change to every live subscriber in commit order, dropping
    /// subscribers whose receiver was dropped. Called while the store lock is
    /// held so the publication order matches the commit order.
    pub(crate) fn publish(&self, event: ChangeEvent) {
        let mut subscribers = match self.subscribers.lock() {
            Ok(subscribers) => subscribers,
            Err(_) => return,
        };
        subscribers.retain(|sender| sender.send(event.clone()).is_ok());
    }

    /// Run one body inside a single write transaction. On success the change
    /// event the body accumulated is published to subscribers after the
    /// commit; an error from the body rolls the transaction back and
    /// publishes nothing.
    pub(crate) fn with_tx<T>(
        &self,
        body: impl FnOnce(&Transaction<'_>, &mut TxContext) -> Result<T, BrainError>,
    ) -> Result<T, BrainError> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| BrainError::Internal("brain store lock poisoned".to_string()))?;
        let tx = conn.transaction()?;
        let mut context = TxContext::default();
        let result = body(&tx, &mut context)?;
        for id in std::mem::take(&mut context.entity_ids) {
            context.touch(&crate::entities::resolve_redirect_tx(&tx, &id)?);
        }
        tx.commit()?;
        if let Some(event) = context.into_event() {
            self.publish(event);
        }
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
    /// Fresh receipts are recorded onto the transaction's change context.
    pub(crate) fn record_commit_tx(
        &self,
        tx: &Transaction<'_>,
        context: &mut TxContext,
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
        let receipt = CommitRecord {
            seq: tx.last_insert_rowid(),
            recorded_at,
            replayed: false,
        };
        context.record_commit(&receipt, commit);
        Ok(receipt)
    }

    /// Locked handle to the store connection for modules that need direct
    /// SQLite access (the vector extension loader).
    pub(crate) fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, BrainError> {
        self.conn
            .lock()
            .map_err(|_| BrainError::Internal("brain store lock poisoned".to_string()))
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

    /// Fetch one entity by id, following open redirects.
    pub fn get_entity(&self, entity_id: &str) -> Result<Entity, BrainError> {
        self.with_tx(|tx, _| {
            crate::entities::fetch_entity_tx(
                tx,
                &crate::entities::resolve_redirect_tx(tx, entity_id)?,
            )?
            .ok_or_else(|| BrainError::NotFound(format!("entity {entity_id}")))
        })
    }
}

/// A handle receiving the store's change feed.
pub struct ChangeSubscription {
    receiver: std::sync::mpsc::Receiver<ChangeEvent>,
}

impl ChangeSubscription {
    /// Next change without blocking, if one has already been published.
    pub fn try_recv(&mut self) -> Result<ChangeEvent, std::sync::mpsc::TryRecvError> {
        self.receiver.try_recv()
    }

    /// Block until the next change arrives, or return `None` once every
    /// publisher has been dropped.
    pub fn recv(&mut self) -> Option<ChangeEvent> {
        self.receiver.recv().ok()
    }
}
