//! Thread-bound timers from the pinned engine. Reading this small projection
//! keeps sidebar refreshes from waking a sleeping engine.
use super::*;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::Path as FsPath;

fn next_runs(path: &FsPath) -> rusqlite::Result<HashMap<String, String>> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut query = db.prepare(
        "SELECT thread_id, MIN(next_run_at) FROM scheduled_tasks
        WHERE enabled=1 AND next_run_at IS NOT NULL AND thread_id IS NOT NULL GROUP BY thread_id",
    )?;
    query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}
pub(super) fn decorate(state: &FsPath, rows: &mut [Value]) {
    if rows.is_empty() {
        return;
    }
    if let Ok(times) = next_runs(&state.join("engine/userdata/statev2.sqlite")) {
        for row in rows {
            if let Some(next) = row["id"].as_str().and_then(|id| times.get(id)) {
                row["nextScheduledAt"] = json!(next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decorates_only_enabled_threads_with_the_earliest_run() {
        let dir = tempfile::tempdir().unwrap();
        let db_dir = dir.path().join("engine/userdata");
        std::fs::create_dir_all(&db_dir).unwrap();
        let db = Connection::open(db_dir.join("statev2.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE scheduled_tasks(thread_id TEXT, enabled INTEGER, next_run_at TEXT);            INSERT INTO scheduled_tasks VALUES ('a',1,'2027-01-02'),('a',1,'2027-01-01'),            ('a',0,'2026-01-01'),('b',0,'2027-01-01');").unwrap();
        let mut rows = vec![json!({"id":"a"}), json!({"id":"b"})];
        decorate(dir.path(), &mut rows);
        assert_eq!(rows[0]["nextScheduledAt"], "2027-01-01");
        assert!(rows[1].get("nextScheduledAt").is_none());
    }
}
