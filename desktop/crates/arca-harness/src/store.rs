//! SQLite persistence for the Harness core. One connection behind a mutex, WAL mode,
//! foreign keys on, schema versioned with `user_version`. Every state change and its events
//! are written in a single transaction. All methods are blocking and are reached through
//! `tokio::task::spawn_blocking` from the service.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use arca_harness_api::{
    ApprovalAction, ApprovalId, ApprovalState, ApprovalSummary, EventsPage, HarnessError,
    IdempotencyKey, ProjectId, RUN_LIST_LIMIT, RUN_TITLE_MAX_CHARS, RunEvent, RunEventKind, RunId,
    RunListItem, RunState, RunSummary, ThreadId, UserId,
};

use crate::clock;
use crate::orchestrator::SourcePosition;
use crate::policy::AuthorizedProject;

const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS runs (
    run_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    thread_id TEXT,
    state TEXT NOT NULL,
    last_event_sequence INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    repo_path TEXT NOT NULL DEFAULT '',
    base_ref TEXT,
    stop_requested INTEGER NOT NULL DEFAULT 0,
    reconciliation_hold INTEGER NOT NULL DEFAULT 0,
    backend_instance TEXT,
    backend_thread_id TEXT,
    backend_sequence INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS intake (
    user_id TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    body_hash TEXT NOT NULL,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    t3_command_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (user_id, idempotency_key)
);

CREATE TABLE IF NOT EXISTS requests (
    user_id TEXT NOT NULL,
    scope TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    body_hash TEXT NOT NULL,
    response_json TEXT NOT NULL,
    PRIMARY KEY (user_id, scope, idempotency_key)
);

CREATE TABLE IF NOT EXISTS events (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    sequence INTEGER NOT NULL,
    at TEXT NOT NULL,
    kind_json TEXT NOT NULL,
    PRIMARY KEY (run_id, sequence)
);

CREATE TABLE IF NOT EXISTS approvals (
    approval_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    user_id TEXT NOT NULL,
    state TEXT NOT NULL,
    action_json TEXT NOT NULL,
    action_hash TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_intake_run ON intake(run_id);
"#;

fn db(error: rusqlite::Error) -> HarnessError {
    HarnessError::Internal(format!("database error: {error}"))
}

fn internal(message: impl Into<String>) -> HarnessError {
    HarnessError::Internal(message.into())
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRow {
    pub run_id: RunId,
    pub user_id: UserId,
    pub project_id: ProjectId,
    pub thread_id: Option<ThreadId>,
    pub state: RunState,
    pub last_event_sequence: u64,
    pub created_at: String,
    pub updated_at: String,
    pub repo_path: String,
    pub base_ref: Option<String>,
    pub stop_requested: bool,
    pub reconciliation_hold: bool,
    pub backend_instance: Option<String>,
    pub backend_thread_id: Option<ThreadId>,
    pub backend_sequence: u64,
}

impl RunRow {
    pub fn summary(&self) -> RunSummary {
        RunSummary {
            run_id: self.run_id.clone(),
            project_id: self.project_id.clone(),
            thread_id: self.thread_id.clone(),
            state: self.state,
            last_event_sequence: self.last_event_sequence,
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ApprovalRow {
    pub approval_id: ApprovalId,
    pub run_id: RunId,
    pub state: ApprovalState,
    pub action: ApprovalAction,
    pub action_hash: String,
    pub expires_at: String,
}

impl ApprovalRow {
    pub fn summary(&self) -> ApprovalSummary {
        ApprovalSummary {
            approval_id: self.approval_id.clone(),
            run_id: self.run_id.clone(),
            state: self.state,
            action: self.action.clone(),
            expires_at: self.expires_at.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StoreMutation {
    pub run: RunSummary,
    pub events: Vec<RunEvent>,
}

#[derive(Debug, Clone)]
pub struct DispatchInfo {
    pub t3_command_id: String,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StoredApprovalResponse {
    Summary(ApprovalSummary),
    Expired,
}

pub(crate) struct NewRun<'a> {
    pub user: &'a UserId,
    pub project_id: &'a ProjectId,
    pub repo_path: &'a str,
    pub base_ref: Option<&'a str>,
    pub text: &'a str,
    pub key: &'a IdempotencyKey,
    pub body_hash: &'a str,
    pub run_id: &'a RunId,
    pub t3_command_id: &'a str,
    pub now: &'a str,
}

pub(crate) enum RunOutcome {
    /// The run does not exist.
    Missing,
    /// A replayed source position; nothing changed.
    Duplicate,
    Applied(StoreMutation),
}

pub(crate) enum CreateRunOutcome {
    Created(StoreMutation),
    Existing(RunSummary),
    Conflict,
}

pub(crate) enum MessageOutcome {
    Stored(RunSummary),
    Conflict,
    Appended {
        mutation: StoreMutation,
        thread_id: ThreadId,
    },
}

pub(crate) enum StopLookup {
    Stored(RunSummary),
    Conflict,
    Completed(RunSummary),
    AlreadyStopping(RunSummary),
    NeedsStop {
        state: RunState,
        thread_id: ThreadId,
    },
}

pub(crate) enum ApprovalLookup {
    Stored(StoredApprovalResponse),
    Conflict,
    Consumed,
    Expired,
    Fresh,
}

pub(crate) struct ApprovalResolution {
    pub approval: ApprovalSummary,
    pub mutation: StoreMutation,
}

pub(crate) struct BeginExecution {
    pub approval: ApprovalSummary,
    pub action_digest: String,
    pub project: AuthorizedProject,
    pub mutation: StoreMutation,
}

fn encode_state<T: Serialize>(state: &T) -> Result<String, HarnessError> {
    serde_json::to_string(state).map_err(json_error)
}

fn json_error(error: serde_json::Error) -> HarnessError {
    HarnessError::Internal(format!("json encoding failed: {error}"))
}

fn decode_state(raw: &str) -> Result<RunState, rusqlite::Error> {
    serde_json::from_str(raw).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })
}

fn run_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunRow> {
    let state: String = row.get("state")?;
    let sequence: i64 = row.get("last_event_sequence")?;
    let backend_sequence: i64 = row.get("backend_sequence")?;
    Ok(RunRow {
        run_id: RunId(row.get("run_id")?),
        user_id: UserId(row.get("user_id")?),
        project_id: ProjectId(row.get("project_id")?),
        thread_id: row.get::<_, Option<String>>("thread_id")?.map(ThreadId),
        state: decode_state(&state)?,
        last_event_sequence: sequence.max(0) as u64,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        repo_path: row.get("repo_path")?,
        base_ref: row.get("base_ref")?,
        stop_requested: row.get::<_, i64>("stop_requested")? != 0,
        reconciliation_hold: row.get::<_, i64>("reconciliation_hold")? != 0,
        backend_instance: row.get("backend_instance")?,
        backend_thread_id: row
            .get::<_, Option<String>>("backend_thread_id")?
            .map(ThreadId),
        backend_sequence: backend_sequence.max(0) as u64,
    })
}

fn approval_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApprovalRow> {
    let state: String = row.get("state")?;
    let action_json: String = row.get("action_json")?;
    let action: ApprovalAction = serde_json::from_str(&action_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let state: ApprovalState = serde_json::from_str(&state).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(ApprovalRow {
        approval_id: ApprovalId(row.get("approval_id")?),
        run_id: RunId(row.get("run_id")?),
        state,
        action,
        action_hash: row.get("action_hash")?,
        expires_at: row.get("expires_at")?,
    })
}

struct IntakeRow {
    body_hash: String,
    run_id: String,
}

struct StoredRequest {
    body_hash: String,
    response_json: String,
}

fn read_run_tx(tx: &Transaction<'_>, run_id: &RunId) -> Result<Option<RunRow>, HarnessError> {
    tx.query_row(
        "SELECT run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                repo_path, base_ref, stop_requested, reconciliation_hold, backend_instance, backend_thread_id, backend_sequence
         FROM runs WHERE run_id = ?1",
        params![run_id.0],
        run_from_row,
    )
    .optional()
    .map_err(db)
}

fn read_approval_tx(
    tx: &Transaction<'_>,
    approval_id: &ApprovalId,
) -> Result<Option<ApprovalRow>, HarnessError> {
    tx.query_row(
        "SELECT approval_id, run_id, state, action_json, action_hash, expires_at
         FROM approvals WHERE approval_id = ?1",
        params![approval_id.0],
        approval_from_row,
    )
    .optional()
    .map_err(db)
}

fn read_intake_tx(
    tx: &Transaction<'_>,
    user: &UserId,
    key: &IdempotencyKey,
) -> Result<Option<IntakeRow>, HarnessError> {
    tx.query_row(
        "SELECT body_hash, run_id FROM intake WHERE user_id = ?1 AND idempotency_key = ?2",
        params![user.0, key.0],
        |row| {
            Ok(IntakeRow {
                body_hash: row.get(0)?,
                run_id: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(db)
}

fn read_request_tx(
    tx: &Transaction<'_>,
    user: &UserId,
    scope: &str,
    key: &IdempotencyKey,
) -> Result<Option<StoredRequest>, HarnessError> {
    tx.query_row(
        "SELECT body_hash, response_json FROM requests WHERE user_id = ?1 AND scope = ?2 AND idempotency_key = ?3",
        params![user.0, scope, key.0],
        |row| {
            Ok(StoredRequest {
                body_hash: row.get(0)?,
                response_json: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(db)
}

fn insert_request_tx(
    tx: &Transaction<'_>,
    user: &UserId,
    scope: &str,
    key: &IdempotencyKey,
    body_hash: &str,
    response_json: &str,
) -> Result<(), HarnessError> {
    tx.execute(
        "INSERT INTO requests (user_id, scope, idempotency_key, body_hash, response_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![user.0, scope, key.0, body_hash, response_json],
    )
    .map_err(db)?;
    Ok(())
}

fn append_event_tx(
    tx: &Transaction<'_>,
    run: &mut RunRow,
    kind: &RunEventKind,
    at: &str,
) -> Result<RunEvent, HarnessError> {
    let sequence = run.last_event_sequence + 1;
    let kind_json = serde_json::to_string(kind).map_err(json_error)?;
    tx.execute(
        "INSERT INTO events (run_id, sequence, at, kind_json) VALUES (?1, ?2, ?3, ?4)",
        params![run.run_id.0, sequence as i64, at, kind_json],
    )
    .map_err(db)?;
    run.last_event_sequence = sequence;
    Ok(RunEvent {
        sequence,
        run_id: run.run_id.clone(),
        at: at.to_owned(),
        kind: kind.clone(),
    })
}

fn write_run_tx(tx: &Transaction<'_>, run: &RunRow) -> Result<(), HarnessError> {
    tx.execute(
        "UPDATE runs SET state = ?2, thread_id = ?3, last_event_sequence = ?4, updated_at = ?5,
         stop_requested = ?6, reconciliation_hold = ?7, backend_instance = ?8,
         backend_thread_id = ?9, backend_sequence = ?10
         WHERE run_id = ?1",
        params![
            run.run_id.0,
            encode_state(&run.state)?,
            run.thread_id.as_ref().map(|thread| thread.0.clone()),
            run.last_event_sequence as i64,
            run.updated_at,
            run.stop_requested as i64,
            run.reconciliation_hold as i64,
            run.backend_instance,
            run.backend_thread_id
                .as_ref()
                .map(|thread| thread.0.clone()),
            run.backend_sequence as i64,
        ],
    )
    .map_err(db)?;
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, HarnessError> {
        let conn = Connection::open(path).map_err(db)?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(db)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(db)?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(db)?;
        match version {
            0 => {
                conn.execute_batch(SCHEMA).map_err(db)?;
                conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))
                    .map_err(db)?;
            }
            1 => {
                conn.execute_batch(
                    "ALTER TABLE runs ADD COLUMN repo_path TEXT NOT NULL DEFAULT '';
                     ALTER TABLE runs ADD COLUMN base_ref TEXT;
                     ALTER TABLE runs ADD COLUMN stop_requested INTEGER NOT NULL DEFAULT 0;
                     ALTER TABLE runs ADD COLUMN reconciliation_hold INTEGER NOT NULL DEFAULT 0;
                     ALTER TABLE runs ADD COLUMN backend_instance TEXT;
                     ALTER TABLE runs ADD COLUMN backend_thread_id TEXT;
                     ALTER TABLE runs ADD COLUMN backend_sequence INTEGER NOT NULL DEFAULT 0;
                     PRAGMA user_version = 2;",
                )
                .map_err(db)?;
            }
            SCHEMA_VERSION => {}
            other => {
                return Err(internal(format!(
                    "database schema version {other} is not supported"
                )));
            }
        }
        Ok(Store {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock_conn(&self) -> MutexGuard<'_, Connection> {
        match self.conn.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// `None` when the run does not exist or belongs to another user; both are NotFound to
    /// the caller.
    pub fn get_run(&self, user: &UserId, run_id: &RunId) -> Result<Option<RunRow>, HarnessError> {
        let conn = self.lock_conn();
        let run = read_run_tx_txless(&conn, run_id)?;
        Ok(run.filter(|run| &run.user_id == user))
    }

    pub fn events_page(
        &self,
        user: &UserId,
        run_id: &RunId,
        after: Option<u64>,
    ) -> Result<EventsPage, HarnessError> {
        let conn = self.lock_conn();
        let run = read_run_tx_txless(&conn, run_id)?.ok_or(HarnessError::NotFound)?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        let events = read_events_tx_txless(&conn, run_id)?;
        match after {
            None => Ok(EventsPage::Events { events }),
            Some(cursor) if cursor <= run.last_event_sequence => Ok(EventsPage::Events {
                events: events
                    .into_iter()
                    .filter(|event| event.sequence > cursor)
                    .collect(),
            }),
            Some(_) => Ok(EventsPage::Snapshot {
                run: run.summary(),
                events,
            }),
        }
    }

    pub fn list_runs(&self) -> Result<Vec<RunRow>, HarnessError> {
        let conn = self.lock_conn();
        let mut statement = conn
            .prepare(
                "SELECT run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                        repo_path, base_ref, stop_requested, reconciliation_hold, backend_instance, backend_thread_id, backend_sequence
                 FROM runs",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], run_from_row)
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        Ok(rows)
    }

    /// The caller's runs, newest by `updated_at`, at most `RUN_LIST_LIMIT`, each with the
    /// first user message as title cut to `RUN_TITLE_MAX_CHARS` characters.
    pub fn list_runs_for_user(&self, user: &UserId) -> Result<Vec<RunListItem>, HarnessError> {
        let conn = self.lock_conn();
        let mut statement = conn
            .prepare(
                "SELECT run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                        repo_path, base_ref, stop_requested, reconciliation_hold, backend_instance, backend_thread_id, backend_sequence
                 FROM runs WHERE user_id = ?1 ORDER BY updated_at DESC LIMIT ?2",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![user.0, RUN_LIST_LIMIT as i64], run_from_row)
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        let mut items = Vec::with_capacity(rows.len());
        for run in rows {
            let title = first_user_message(&conn, &run.run_id)?;
            items.push(RunListItem {
                run: run.summary(),
                title,
            });
        }
        Ok(items)
    }

    pub fn list_approvals(&self) -> Result<Vec<ApprovalRow>, HarnessError> {
        let conn = self.lock_conn();
        let mut statement = conn
            .prepare(
                "SELECT approval_id, run_id, state, action_json, action_hash, expires_at
                 FROM approvals",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], approval_from_row)
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        Ok(rows)
    }

    pub fn dispatch_info(&self, run_id: &RunId) -> Result<Option<DispatchInfo>, HarnessError> {
        let conn = self.lock_conn();
        let t3_command_id: Option<String> = conn
            .query_row(
                "SELECT t3_command_id FROM intake WHERE run_id = ?1",
                params![run_id.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        let Some(t3_command_id) = t3_command_id else {
            return Ok(None);
        };
        let kind_json: String = conn
            .query_row(
                "SELECT kind_json FROM events WHERE run_id = ?1 AND sequence = 1",
                params![run_id.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?
            .ok_or_else(|| internal("accepted run has no intake event"))?;
        let kind: RunEventKind = serde_json::from_str(&kind_json)
            .map_err(|error| internal(format!("stored event does not decode: {error}")))?;
        let RunEventKind::UserMessage { text } = kind else {
            return Err(internal("first event of a run is not a user message"));
        };
        Ok(Some(DispatchInfo {
            t3_command_id,
            text,
        }))
    }

    pub fn create_run(&self, new: NewRun<'_>) -> Result<CreateRunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        if let Some(existing) = read_intake_tx(&tx, new.user, new.key)? {
            if existing.body_hash == new.body_hash {
                let run = read_run_tx(&tx, &RunId(existing.run_id))?
                    .ok_or_else(|| internal("intake row references a missing run"))?;
                return Ok(CreateRunOutcome::Existing(run.summary()));
            }
            return Ok(CreateRunOutcome::Conflict);
        }
        let mut run = RunRow {
            run_id: new.run_id.clone(),
            user_id: new.user.clone(),
            project_id: new.project_id.clone(),
            thread_id: None,
            state: RunState::Accepted,
            last_event_sequence: 0,
            created_at: new.now.to_owned(),
            updated_at: new.now.to_owned(),
            repo_path: new.repo_path.to_owned(),
            base_ref: new.base_ref.map(str::to_owned),
            stop_requested: false,
            reconciliation_hold: false,
            backend_instance: None,
            backend_thread_id: None,
            backend_sequence: 0,
        };
        tx.execute(
            "INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                               repo_path, base_ref, stop_requested, reconciliation_hold, backend_instance, backend_thread_id, backend_sequence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                run.run_id.0,
                run.user_id.0,
                run.project_id.0,
                run.thread_id.as_ref().map(|thread| thread.0.clone()),
                encode_state(&run.state)?,
                run.last_event_sequence as i64,
                run.created_at,
                run.updated_at,
                run.repo_path,
                run.base_ref,
                run.stop_requested as i64,
                run.reconciliation_hold as i64,
                run.backend_instance,
                run.backend_thread_id.as_ref().map(|thread| thread.0.clone()),
                run.backend_sequence as i64,
            ],
        )
        .map_err(db)?;
        let event = append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::UserMessage {
                text: new.text.to_owned(),
            },
            new.now,
        )?;
        write_run_tx(&tx, &run)?;
        tx.execute(
            "INSERT INTO intake (user_id, idempotency_key, body_hash, run_id, t3_command_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![new.user.0, new.key.0, new.body_hash, new.run_id.0, new.t3_command_id, new.now],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(CreateRunOutcome::Created(StoreMutation {
            run: run.summary(),
            events: vec![event],
        }))
    }

    pub fn accept_dispatch(
        &self,
        run_id: &RunId,
        thread_id: &ThreadId,
        now: &str,
    ) -> Result<StoreMutation, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut run = read_run_tx(&tx, run_id)?.ok_or(HarnessError::NotFound)?;
        if run.state != RunState::Accepted {
            return Err(internal(format!(
                "run {} is in state {:?} when accepting a dispatch",
                run_id.0, run.state
            )));
        }
        run.thread_id = Some(thread_id.clone());
        run.state = RunState::Queued;
        run.updated_at = now.to_owned();
        let event = append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Queued,
            },
            now,
        )?;
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(StoreMutation {
            run: run.summary(),
            events: vec![event],
        })
    }

    /// One state transition plus its StateChanged event and one optional extra event (an
    /// Error report), written in a single transaction. The extra event precedes the state
    /// change so a terminal transition is always the last event of the flow. Returns
    /// `InvalidTransition` carrying the actual state when the run is not in `expected`.
    pub fn run_transition(
        &self,
        run_id: &RunId,
        expected: RunState,
        next: RunState,
        extra: Option<RunEventKind>,
        source: Option<&SourcePosition>,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        if let Some(duplicate) = duplicate_source(&run, source)? {
            return Ok(duplicate);
        }
        if run.state != expected {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: next,
            });
        }
        run.state = next;
        run.updated_at = now.to_owned();
        let mut events = Vec::with_capacity(2);
        if let Some(kind) = extra {
            events.push(append_event_tx(&tx, &mut run, &kind, now)?);
        }
        events.push(append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::StateChanged {
                from: expected,
                to: next,
            },
            now,
        )?);
        advance_source(&mut run, source);
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
    }

    /// Appends one event without changing the run state. Rejected for terminal runs.
    pub fn append_run_event(
        &self,
        run_id: &RunId,
        kind: RunEventKind,
        source: Option<&SourcePosition>,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        if let Some(duplicate) = duplicate_source(&run, source)? {
            return Ok(duplicate);
        }
        if run.state.is_terminal() {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: run.state,
            });
        }
        run.updated_at = now.to_owned();
        let event = append_event_tx(&tx, &mut run, &kind, now)?;
        advance_source(&mut run, source);
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events: vec![event],
        }))
    }
}

/// Replays of an already-watermarked source position are dropped; a position on another
/// thread than the run's mapped thread is an adapter bug.
fn duplicate_source(
    run: &RunRow,
    source: Option<&SourcePosition>,
) -> Result<Option<RunOutcome>, HarnessError> {
    let Some(source) = source else {
        return Ok(None);
    };
    if run.thread_id.as_ref() != Some(&source.thread_id) {
        return Err(internal(
            "update source thread does not match the run's mapped thread",
        ));
    }
    if run.backend_instance.as_deref() == Some(source.backend_instance.as_str())
        && run.backend_sequence >= source.sequence
    {
        return Ok(Some(RunOutcome::Duplicate));
    }
    Ok(None)
}

fn advance_source(run: &mut RunRow, source: Option<&SourcePosition>) {
    if let Some(source) = source {
        run.backend_instance = Some(source.backend_instance.clone());
        run.backend_thread_id = Some(source.thread_id.clone());
        run.backend_sequence = source.sequence;
    }
}

fn first_user_message(conn: &Connection, run_id: &RunId) -> Result<Option<String>, HarnessError> {
    let kind_json: Option<String> = conn
        .query_row(
            "SELECT kind_json FROM events WHERE run_id = ?1 AND kind_json LIKE '%userMessage%'
             ORDER BY sequence LIMIT 1",
            params![run_id.0],
            |row| row.get(0),
        )
        .optional()
        .map_err(db)?;
    let Some(kind_json) = kind_json else {
        return Ok(None);
    };
    let kind: RunEventKind = serde_json::from_str(&kind_json)
        .map_err(|error| internal(format!("stored event does not decode: {error}")))?;
    let RunEventKind::UserMessage { text } = kind else {
        return Ok(None);
    };
    Ok(Some(cut_to_char_limit(&text, RUN_TITLE_MAX_CHARS)))
}

fn cut_to_char_limit(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).collect()
}

fn read_run_tx_txless(conn: &Connection, run_id: &RunId) -> Result<Option<RunRow>, HarnessError> {
    conn.query_row(
        "SELECT run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                repo_path, base_ref, stop_requested, reconciliation_hold, backend_instance, backend_thread_id, backend_sequence
         FROM runs WHERE run_id = ?1",
        params![run_id.0],
        run_from_row,
    )
    .optional()
    .map_err(db)
}

fn read_events_tx_txless(conn: &Connection, run_id: &RunId) -> Result<Vec<RunEvent>, HarnessError> {
    let mut statement = conn
        .prepare("SELECT sequence, at, kind_json FROM events WHERE run_id = ?1 ORDER BY sequence")
        .map_err(db)?;
    let rows = statement
        .query_map(params![run_id.0], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(db)?;
    let mut events = Vec::new();
    for row in rows {
        let (sequence, at, kind_json) = row.map_err(db)?;
        let kind: RunEventKind = serde_json::from_str(&kind_json)
            .map_err(|error| internal(format!("stored event does not decode: {error}")))?;
        events.push(RunEvent {
            sequence: sequence.max(0) as u64,
            run_id: run_id.clone(),
            at,
            kind,
        });
    }
    Ok(events)
}

impl Store {
    pub fn record_message(
        &self,
        user: &UserId,
        run_id: &RunId,
        key: &IdempotencyKey,
        body_hash: &str,
        text: &str,
        now: &str,
    ) -> Result<MessageOutcome, HarnessError> {
        let scope = format!("message:{}", run_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut run = read_run_tx(&tx, run_id)?.ok_or(HarnessError::NotFound)?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if let Some(existing) = read_request_tx(&tx, user, &scope, key)? {
            if existing.body_hash != body_hash {
                return Ok(MessageOutcome::Conflict);
            }
            let summary: RunSummary = serde_json::from_str(&existing.response_json)
                .map_err(|error| internal(format!("stored response does not decode: {error}")))?;
            return Ok(MessageOutcome::Stored(summary));
        }
        if run.state.is_terminal() || run.stop_requested || run.reconciliation_hold {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: run.state,
            });
        }
        let Some(thread_id) = run.thread_id.clone() else {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: run.state,
            });
        };
        run.updated_at = now.to_owned();
        let event = append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::UserMessage {
                text: text.to_owned(),
            },
            now,
        )?;
        write_run_tx(&tx, &run)?;
        let summary = run.summary();
        let response = serde_json::to_string(&summary).map_err(json_error)?;
        insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
        tx.commit().map_err(db)?;
        Ok(MessageOutcome::Appended {
            mutation: StoreMutation {
                run: summary,
                events: vec![event],
            },
            thread_id,
        })
    }

    pub fn stop_lookup(
        &self,
        user: &UserId,
        run_id: &RunId,
        key: &IdempotencyKey,
        body_hash: &str,
        now: &str,
    ) -> Result<StopLookup, HarnessError> {
        let scope = format!("stop:{}", run_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut run = read_run_tx(&tx, run_id)?.ok_or(HarnessError::NotFound)?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if let Some(existing) = read_request_tx(&tx, user, &scope, key)? {
            if existing.body_hash != body_hash {
                return Ok(StopLookup::Conflict);
            }
            let summary: RunSummary = serde_json::from_str(&existing.response_json)
                .map_err(|error| internal(format!("stored response does not decode: {error}")))?;
            return Ok(StopLookup::Stored(summary));
        }
        let summary = run.summary();
        let response = serde_json::to_string(&summary).map_err(json_error)?;
        if run.state.is_terminal() {
            insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
            tx.commit().map_err(db)?;
            return Ok(StopLookup::Completed(summary));
        }
        if run.stop_requested {
            return Ok(StopLookup::AlreadyStopping(summary));
        }
        match run.state {
            RunState::Queued | RunState::Running | RunState::AwaitingApproval => {
                let thread_id = run
                    .thread_id
                    .clone()
                    .ok_or_else(|| internal("a dispatched run is missing its thread id"))?;
                run.stop_requested = true;
                run.updated_at = now.to_owned();
                write_run_tx(&tx, &run)?;
                insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
                tx.commit().map_err(db)?;
                Ok(StopLookup::NeedsStop {
                    state: run.state,
                    thread_id,
                })
            }
            other => Err(HarnessError::InvalidTransition {
                from: other,
                to: RunState::Stopped,
            }),
        }
    }

    pub(crate) fn run_state_of(&self, run_id: &RunId) -> Result<Option<RunRow>, HarnessError> {
        let conn = self.lock_conn();
        read_run_tx_txless(&conn, run_id)
    }

    /// The last applied orchestrator position for a run; `None` when the run is unknown or
    /// no update has been applied yet.
    pub fn source_watermark(&self, run_id: &RunId) -> Result<Option<SourcePosition>, HarnessError> {
        let conn = self.lock_conn();
        let Some(run) = read_run_tx_txless(&conn, run_id)? else {
            return Ok(None);
        };
        let (Some(backend_instance), Some(thread_id)) =
            (run.backend_instance, run.backend_thread_id)
        else {
            return Ok(None);
        };
        Ok(Some(SourcePosition {
            backend_instance,
            thread_id,
            sequence: run.backend_sequence,
        }))
    }
}

impl Store {
    pub fn request_approval(
        &self,
        run_id: &RunId,
        approval: &ApprovalSummary,
        action_json: &str,
        action_hash: &str,
        source: Option<&SourcePosition>,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        if let Some(duplicate) = duplicate_source(&run, source)? {
            return Ok(duplicate);
        }
        if run.state != RunState::Running {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: RunState::AwaitingApproval,
            });
        }
        if run.stop_requested || run.reconciliation_hold {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: RunState::AwaitingApproval,
            });
        }
        tx.execute(
            "INSERT INTO approvals (approval_id, run_id, user_id, state, action_json, action_hash, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                approval.approval_id.0,
                run_id.0,
                run.user_id.0,
                encode_state(&ApprovalState::Pending)?,
                action_json,
                action_hash,
                approval.expires_at,
            ],
        )
        .map_err(db)?;
        run.updated_at = now.to_owned();
        let mut events = Vec::with_capacity(2);
        events.push(append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::ApprovalRequested {
                approval: approval.clone(),
            },
            now,
        )?);
        run.state = RunState::AwaitingApproval;
        events.push(append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::StateChanged {
                from: RunState::Running,
                to: RunState::AwaitingApproval,
            },
            now,
        )?);
        advance_source(&mut run, source);
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
    }

    pub fn approval_lookup(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        body_hash: &str,
        now: OffsetDateTime,
    ) -> Result<ApprovalLookup, HarnessError> {
        let scope = format!("approval:{}", approval_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let approval = read_approval_tx(&tx, approval_id)?.ok_or(HarnessError::NotFound)?;
        let run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if let Some(existing) = read_request_tx(&tx, user, &scope, key)? {
            if existing.body_hash != body_hash {
                return Ok(ApprovalLookup::Conflict);
            }
            let response: StoredApprovalResponse = serde_json::from_str(&existing.response_json)
                .map_err(|error| internal(format!("stored response does not decode: {error}")))?;
            return Ok(ApprovalLookup::Stored(response));
        }
        if approval.state != ApprovalState::Pending {
            return Ok(ApprovalLookup::Consumed);
        }
        let expires_at = clock::parse_timestamp(&approval.expires_at)
            .map_err(|error| internal(format!("stored expiry does not decode: {error}")))?;
        if expires_at <= now {
            return Ok(ApprovalLookup::Expired);
        }
        if run.state.is_terminal() {
            return Ok(ApprovalLookup::Consumed);
        }
        Ok(ApprovalLookup::Fresh)
    }

    /// Moves the approval to `next` with its ApprovalResolved event. With `resume_run`, a
    /// run in `awaiting_approval` also returns to `running`; the intermediate approved and
    /// executing states keep the run waiting.
    fn resolve_approval_tx(
        tx: &Transaction<'_>,
        approval: &mut ApprovalRow,
        next: ApprovalState,
        run: &mut RunRow,
        now: &str,
        resume_run: bool,
    ) -> Result<Vec<RunEvent>, HarnessError> {
        let updated = tx
            .execute(
                "UPDATE approvals SET state = ?2 WHERE approval_id = ?1 AND state = ?3",
                params![
                    approval.approval_id.0,
                    encode_state(&next)?,
                    encode_state(&approval.state)?,
                ],
            )
            .map_err(db)?;
        if updated == 0 {
            return Err(internal("approval state changed while being resolved"));
        }
        approval.state = next;
        let mut events = Vec::with_capacity(2);
        events.push(append_event_tx(
            tx,
            run,
            &RunEventKind::ApprovalResolved {
                approval_id: approval.approval_id.clone(),
                state: next,
            },
            now,
        )?);
        run.updated_at = now.to_owned();
        if resume_run && run.state == RunState::AwaitingApproval {
            run.state = RunState::Running;
            events.push(append_event_tx(
                tx,
                run,
                &RunEventKind::StateChanged {
                    from: RunState::AwaitingApproval,
                    to: RunState::Running,
                },
                now,
            )?);
        }
        write_run_tx(tx, run)?;
        Ok(events)
    }

    pub fn expire_approval(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        body_hash: &str,
        now: &str,
    ) -> Result<Option<ApprovalResolution>, HarnessError> {
        let scope = format!("approval:{}", approval_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut approval = read_approval_tx(&tx, approval_id)?.ok_or(HarnessError::NotFound)?;
        let mut run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if approval.state != ApprovalState::Pending {
            return Ok(None);
        }
        let events = Self::resolve_approval_tx(
            &tx,
            &mut approval,
            ApprovalState::Expired,
            &mut run,
            now,
            true,
        )?;
        let response =
            serde_json::to_string(&StoredApprovalResponse::Expired).map_err(json_error)?;
        insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
        tx.commit().map_err(db)?;
        Ok(Some(ApprovalResolution {
            approval: approval.summary(),
            mutation: StoreMutation {
                run: run.summary(),
                events,
            },
        }))
    }

    pub fn reject_approval(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        body_hash: &str,
        now: &str,
    ) -> Result<Option<ApprovalResolution>, HarnessError> {
        let scope = format!("approval:{}", approval_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut approval = read_approval_tx(&tx, approval_id)?.ok_or(HarnessError::NotFound)?;
        let mut run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if approval.state != ApprovalState::Pending {
            return Ok(None);
        }
        let events = Self::resolve_approval_tx(
            &tx,
            &mut approval,
            ApprovalState::Rejected,
            &mut run,
            now,
            true,
        )?;
        let summary = approval.summary();
        let response = serde_json::to_string(&StoredApprovalResponse::Summary(summary.clone()))
            .map_err(json_error)?;
        insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
        tx.commit().map_err(db)?;
        Ok(Some(ApprovalResolution {
            approval: summary,
            mutation: StoreMutation {
                run: run.summary(),
                events,
            },
        }))
    }
}

impl Store {
    /// Marks an approval as approved and then executing; the executor runs after this
    /// commits. Returns `None` when the approval left `Pending` meanwhile.
    pub fn begin_approval_execution(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        now: &str,
    ) -> Result<Option<BeginExecution>, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut approval = read_approval_tx(&tx, approval_id)?.ok_or(HarnessError::NotFound)?;
        let mut run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if approval.state != ApprovalState::Pending || run.state.is_terminal() {
            return Ok(None);
        }
        let mut events = Vec::with_capacity(2);
        for state in [ApprovalState::Approved, ApprovalState::Executing] {
            let step_events =
                Self::resolve_approval_tx(&tx, &mut approval, state, &mut run, now, false)?;
            events.extend(step_events);
        }
        tx.commit().map_err(db)?;
        let project = AuthorizedProject {
            id: run.project_id.clone(),
            repo_path: run.repo_path.clone().into(),
            base_ref: run.base_ref.clone(),
        };
        Ok(Some(BeginExecution {
            approval: approval.summary(),
            action_digest: approval.action_hash.clone(),
            project,
            mutation: StoreMutation {
                run: run.summary(),
                events,
            },
        }))
    }

    /// Records the executor outcome and returns the approval to the run. Returns `None`
    /// when the approval is no longer `Executing` (recovery moved it meanwhile); the
    /// observed summary is stored as the response either way.
    pub fn finish_approval_execution(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        outcome: ApprovalState,
        key: &IdempotencyKey,
        body_hash: &str,
        now: &str,
    ) -> Result<Option<ApprovalResolution>, HarnessError> {
        let scope = format!("approval:{}", approval_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let mut approval = read_approval_tx(&tx, approval_id)?.ok_or(HarnessError::NotFound)?;
        let mut run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        let mut events = Vec::new();
        if approval.state == ApprovalState::Executing {
            events = Self::resolve_approval_tx(&tx, &mut approval, outcome, &mut run, now, true)?;
        }
        let summary = approval.summary();
        let response = serde_json::to_string(&StoredApprovalResponse::Summary(summary.clone()))
            .map_err(json_error)?;
        insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
        tx.commit().map_err(db)?;
        Ok(Some(ApprovalResolution {
            approval: summary,
            mutation: StoreMutation {
                run: run.summary(),
                events,
            },
        }))
    }

    /// Recovery transition for one approval (`executing -> needs reconciliation` or
    /// `pending -> expired` at reopen). Returns `None` when the approval moved on.
    pub fn recover_approval(
        &self,
        approval_id: &ApprovalId,
        from: ApprovalState,
        to: ApprovalState,
        now: &str,
    ) -> Result<Option<StoreMutation>, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let approval = read_approval_tx(&tx, approval_id)?;
        let Some(mut approval) = approval else {
            return Ok(None);
        };
        if approval.state != from {
            return Ok(None);
        }
        let mut run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        let events = Self::resolve_approval_tx(&tx, &mut approval, to, &mut run, now, true)?;
        tx.commit().map_err(db)?;
        Ok(Some(StoreMutation {
            run: run.summary(),
            events,
        }))
    }
}
