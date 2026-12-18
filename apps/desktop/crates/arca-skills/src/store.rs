//! SQLite persistence for companion progress. One connection behind a
//! mutex, one versioned `progress` row. All methods are blocking and are
//! reached through the service directly — single-row reads and writes are
//! cheap enough that the host needs no spawn_blocking hop.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{SkillsError, db};
use crate::progress::ProgressState;

/// The row id: progress is device-local, one companion per store.
const PROGRESS_ROW: &str = "companion";

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS progress (
    id            TEXT PRIMARY KEY,
    event_counts  TEXT NOT NULL,
    xp_total      INTEGER NOT NULL DEFAULT 0,
    coins         INTEGER NOT NULL DEFAULT 0,
    owned_skins   TEXT NOT NULL,
    wearing_skin  TEXT NOT NULL,
    last_award_at TEXT
);
";

pub(crate) struct SkillsStore {
    conn: Mutex<Connection>,
}

impl SkillsStore {
    /// Opens or creates the store at `path` — the SQLite file path. The
    /// parent directory is created when missing, so a first run on a fresh
    /// app data directory works.
    pub(crate) fn open(path: &Path) -> Result<Self, SkillsError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| SkillsError::Store)?;
        }
        let conn = Connection::open(path).map_err(db)?;
        Self::initialize(conn, true)
    }

    /// A private in-memory store for tests and previews.
    pub(crate) fn open_in_memory() -> Result<Self, SkillsError> {
        let conn = Connection::open_in_memory().map_err(db)?;
        Self::initialize(conn, false)
    }

    fn initialize(conn: Connection, file_backed: bool) -> Result<Self, SkillsError> {
        conn.busy_timeout(Duration::from_secs(5)).map_err(db)?;
        if file_backed {
            // Write-ahead logging keeps readers off the writer's lock; the
            // in-memory store has no concurrent readers to worry about.
            conn.pragma_update(None, "journal_mode", "WAL")
                .map_err(db)?;
        }
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(db)?;
        if version < SCHEMA_VERSION {
            conn.execute_batch(SCHEMA).map_err(db)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(db)?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// The persisted progress, or a fresh state when the row is absent. The
    /// owned list is padded with the worn skin, like the Swift load does.
    pub(crate) fn load(&self) -> Result<ProgressState, SkillsError> {
        let conn = self.lock();
        let row = conn
            .query_row(
                "SELECT event_counts, xp_total, coins, owned_skins, wearing_skin, last_award_at
                 FROM progress WHERE id = ?1",
                params![PROGRESS_ROW],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(db)?;
        let Some((
            event_counts_json,
            xp_total,
            coins,
            owned_skins_json,
            wearing_skin,
            last_award_at,
        )) = row
        else {
            return Ok(ProgressState::new());
        };
        let event_counts =
            serde_json::from_str(&event_counts_json).map_err(|_| SkillsError::Corrupt)?;
        let owned_skins =
            serde_json::from_str(&owned_skins_json).map_err(|_| SkillsError::Corrupt)?;
        let mut state = ProgressState {
            xp_total,
            coins,
            owned_skins,
            wearing_skin,
            event_counts,
            last_award_at,
        };
        state.pad_owned_with_wearing();
        Ok(state)
    }

    pub(crate) fn save(&self, state: &ProgressState) -> Result<(), SkillsError> {
        let event_counts =
            serde_json::to_string(&state.event_counts).map_err(|_| SkillsError::Corrupt)?;
        let owned_skins =
            serde_json::to_string(&state.owned_skins).map_err(|_| SkillsError::Corrupt)?;
        let mut conn = self.lock();
        let tx = conn.transaction().map_err(db)?;
        tx.execute(
            "INSERT INTO progress (id, event_counts, xp_total, coins, owned_skins, wearing_skin, last_award_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                event_counts = excluded.event_counts,
                xp_total = excluded.xp_total,
                coins = excluded.coins,
                owned_skins = excluded.owned_skins,
                wearing_skin = excluded.wearing_skin,
                last_award_at = excluded.last_award_at",
            params![
                PROGRESS_ROW,
                event_counts,
                state.xp_total,
                state.coins,
                owned_skins,
                state.wearing_skin,
                state.last_award_at,
            ],
        )
        .map_err(db)?;
        tx.commit().map_err(db)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        match self.conn.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_row_reads_as_fresh_state() {
        let store = SkillsStore::open_in_memory().unwrap();
        let state = store.load().unwrap();
        assert_eq!(state, ProgressState::new());
    }

    #[test]
    fn save_then_load_round_trips() {
        let store = SkillsStore::open_in_memory().unwrap();
        let mut state = ProgressState::new();
        state.award(
            crate::progress::SkillEvent::DayReport,
            "2026-11-30T09:00:00Z",
        );
        state.owned_skins.push("tide".into());
        store.save(&state).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded, state);
    }

    #[test]
    fn worn_skin_becomes_owned_on_load() {
        let store = SkillsStore::open_in_memory().unwrap();
        let mut state = ProgressState::new();
        state.wearing_skin = "moss".into();
        state.owned_skins.clear();
        store.save(&state).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.owned_skins, vec!["moss".to_owned()]);
    }
}
