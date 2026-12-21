//! A read-only view of the pinned engine's SQLite projection while T3 starts.
use super::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::path::Path as FsPath;

const SAVED_READ: Failure = Failure("could not read saved chat");

pub(super) fn open(state: &FsPath) -> Result<Option<Connection>> {
    let path = state.join("engine/userdata/statev2.sqlite");
    if !path.try_exists()? {
        return Ok(None);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| Failure("could not open saved chat"))?;
    db.busy_timeout(Duration::from_millis(150))
        .map_err(|_| Failure("could not open saved chat"))?;
    Ok(Some(db))
}

pub(super) fn has_table(db: &Connection, name: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )
    .map_err(|_| SAVED_READ)
}

fn rows(db: &Connection, query: &str, params: impl rusqlite::Params) -> Result<Vec<Value>> {
    let mut statement = db.prepare(query).map_err(|_| SAVED_READ)?;
    let mut rows = statement.query(params).map_err(|_| SAVED_READ)?;
    let mut values = Vec::new();
    while let Some(row) = rows.next().map_err(|_| SAVED_READ)? {
        let payload: String = row.get(0).map_err(|_| SAVED_READ)?;
        values.push(serde_json::from_str(&payload).map_err(|_| SAVED_READ)?);
    }
    Ok(values)
}

pub(super) async fn list(s: &Service) -> Result<Vec<Value>> {
    let state = s.state.clone();
    let hidden = s.memory.memory_thread();
    tokio::task::spawn_blocking(move || {
        match std::fs::read(state.join("thread-list.json")) {
            Ok(bytes) => {
                let mut rows: Vec<Value> = serde_json::from_slice(&bytes)
                    .map_err(|_| Failure("invalid thread list cache"))?;
                rows.retain(|row| row["id"].as_str() != hidden.as_deref());
                return Ok(rows);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let Some(mut db) = open(&state)? else {
            return Ok(Vec::new());
        };
        let snapshot = db
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| SAVED_READ)?;
        // A profile from before the sidebar cache still has its thread metadata.
        // During first launch the engine may have created the file before migrating it.
        if !has_table(&snapshot, "orchestration_v2_projection_threads")? {
            return Ok(Vec::new());
        }
        let threads = rows(
            &snapshot,
            "SELECT payload_json FROM orchestration_v2_projection_threads
             WHERE deleted_at IS NULL AND archived_at IS NULL AND thread_id IS NOT ?1
             ORDER BY updated_at DESC, thread_id",
            [hidden.as_deref()],
        )?;
        let projects = if has_table(&snapshot, "projection_projects")? {
            rows(
                &snapshot,
                "SELECT json_object('id', project_id, 'title', title)
                 FROM projection_projects WHERE deleted_at IS NULL",
                [],
            )?
        } else {
            Vec::new()
        };
        shell_rows(
            &json!({"threads": threads, "projects": projects}),
            hidden.as_deref(),
        )
    })
    .await
    .map_err(|_| SAVED_READ)?
}

pub(super) async fn detail(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    if briefing::is_reserved(&id) {
        return Ok(Json(briefing::detail_view(&s.briefing)?));
    }
    s.require_visible(&id)?;
    if !valid_thread_id(&id) {
        return Err(Failure("unknown chat thread"));
    }
    let s = s.clone();
    tokio::task::spawn_blocking(move || {
        let phone = chat_sync::phone_messages(&s.state, &id)?;
        if !phone.is_empty() && !chat_sync::has_engine_thread(&s.state, &id)? {
            let mut view = chat_sync::sidebar(&s.state)?
                .into_iter()
                .find(|row| row["id"] == id)
                .ok_or(Failure("unknown chat thread"))?;
            view["messages"] = json!(phone);
            return Ok(Json(view));
        }
        let mut view = transcript(&s.state, &id)?;
        merge_phone_messages(&mut view, phone)?;
        Ok(Json(view))
    })
    .await
    .map_err(|_| SAVED_READ)?
}

fn transcript(state: &FsPath, id: &str) -> Result<Value> {
    let mut db = open(state)?.ok_or(Failure("no saved chat"))?;
    let snapshot = db
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|_| SAVED_READ)?;
    if !has_table(&snapshot, "orchestration_v2_projection_threads")? {
        return Err(Failure("unknown chat thread"));
    }
    let payload: String = snapshot
        .query_row(
            "SELECT payload_json FROM orchestration_v2_projection_threads
         WHERE thread_id=?1 AND deleted_at IS NULL",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| SAVED_READ)?
        .ok_or(Failure("unknown chat thread"))?;
    let saved: Value = serde_json::from_str(&payload).map_err(|_| SAVED_READ)?;
    projects::require_worktree(state, id, &saved)?;
    // As in the live detail view, use this thread's messages. The engine keeps
    // inherited fork history separately in visibleTurnItems.
    let messages = rows(
        &snapshot,
        "SELECT payload_json FROM orchestration_v2_projection_messages
         WHERE thread_id=?1 AND role IN ('user','assistant')
         ORDER BY created_at, message_id",
        [id],
    )?;
    let runs = rows(
        &snapshot,
        "SELECT payload_json FROM orchestration_v2_projection_runs
         WHERE thread_id=?1 ORDER BY ordinal, run_id",
        [id],
    )?;
    Ok(thread(&saved, &json!({"messages": messages, "runs": runs})))
}
