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
