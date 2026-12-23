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
    ApprovalAction, ApprovalDecision, ApprovalId, ApprovalState, ApprovalSummary, DiffFile,
    EventsPage, HarnessError, IdempotencyKey, ProjectId, RUN_LIST_LIMIT, RUN_TITLE_MAX_CHARS,
    RunEvent, RunEventKind, RunId, RunListItem, RunState, RunSummary, ThreadId, UserId,
};

use crate::clock;
use crate::orchestrator::{
    OrchestratorSnapshot, OrchestratorSnapshotState, SourcePosition, command_id,
};
use crate::policy::AuthorizedProject;

/// Ordered schema steps. The target version is the last entry and `SCHEMA` creates that
/// shape directly; every earlier step has an idempotent migration below.
const MIGRATION_TARGETS: [i64; 10] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const SCHEMA_VERSION: i64 = MIGRATION_TARGETS[MIGRATION_TARGETS.len() - 1];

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
    hold_kind TEXT,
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

CREATE TABLE IF NOT EXISTS approval_audit (
    audit_id TEXT PRIMARY KEY,
    approval_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    state TEXT NOT NULL,
    recorded_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS turns (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    message_command_id TEXT NOT NULL,
    start_seq INTEGER,
    backend_turn_id TEXT,
    started_at TEXT,
    finished_at TEXT,
    outcome TEXT,
    finish_seq INTEGER,
    PRIMARY KEY (run_id, message_command_id)
);

CREATE INDEX idx_turns_run ON turns(run_id);

CREATE UNIQUE INDEX IF NOT EXISTS idx_turns_backend
    ON turns(run_id, backend_turn_id) WHERE backend_turn_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS admitted_messages (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    message_command_id TEXT NOT NULL,
    admitted_at TEXT NOT NULL,
    PRIMARY KEY (run_id, message_command_id)
);

CREATE TABLE IF NOT EXISTS snapshot_audit (
    audit_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    backend_instance TEXT NOT NULL,
    backend_sequence INTEGER NOT NULL,
    recorded_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_snapshot_audit_position
    ON snapshot_audit(run_id, backend_instance, backend_sequence);

CREATE UNIQUE INDEX IF NOT EXISTS idx_snapshot_audit_position
    ON snapshot_audit(run_id, backend_instance, backend_sequence);

CREATE TABLE IF NOT EXISTS admitted_messages (
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    message_command_id TEXT NOT NULL,
    admitted_at TEXT NOT NULL,
    outcome TEXT,
    PRIMARY KEY (run_id, message_command_id)
);

CREATE TABLE IF NOT EXISTS outbox (
    intent_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    outbox_seq INTEGER NOT NULL,
    domain TEXT NOT NULL,
    command_id TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TEXT,
    claimed_at TEXT,
    claim_token TEXT
);

CREATE INDEX IF NOT EXISTS idx_intake_run ON intake(run_id);
"#;

fn column_exists(tx: &Transaction<'_>, table: &str, column: &str) -> Result<bool, HarnessError> {
    let mut statement = tx
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(db)?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(names.iter().any(|name| name == column))
}

/// Accepted runs from databases older than the outbox never had a delivery record; their
/// dispatch intent is rebuilt from the persisted intake command id and first user message.
fn backfill_accepted_dispatch_intents_tx(tx: &Transaction<'_>) -> Result<(), HarnessError> {
    let accepted_state = encode_state(&RunState::Accepted)?;
    let mut statement = tx
        .prepare(
            "SELECT r.run_id, i.t3_command_id, r.user_id
             FROM runs r JOIN intake i ON i.run_id = r.run_id
             WHERE r.state = ?1
               AND NOT EXISTS (SELECT 1 FROM outbox WHERE run_id = r.run_id)",
        )
        .map_err(db)?;
    let rows = statement
        .query_map(params![accepted_state], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    drop(statement);
    for (run_id, t3_command_id, _user) in rows {
        let kind_json: String = tx
            .query_row(
                "SELECT kind_json FROM events WHERE run_id = ?1 AND sequence = 1",
                params![run_id],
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
        let now: String = tx
            .query_row(
                "SELECT updated_at FROM runs WHERE run_id = ?1",
                params![run_id],
                |row| row.get(0),
            )
            .map_err(db)?;
        let next_seq: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(outbox_seq), 0) + 1 FROM outbox WHERE run_id = ?1",
                params![run_id],
                |row| row.get(0),
            )
            .map_err(db)?;
        let payload =
            serde_json::to_string(&OutboxPayload::Dispatch { text }).map_err(json_error)?;
        tx.execute(
            "INSERT INTO outbox (intent_id, run_id, outbox_seq, domain, command_id, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                uuid::Uuid::new_v4().to_string(),
                run_id,
                next_seq,
                "dispatch",
                t3_command_id,
                payload,
                now,
            ],
        )
        .map_err(db)?;
    }
    Ok(())
}

/// Legacy in-flight runs without an authorized repository target are held for
/// reconciliation instead of running on an empty repository binding. Terminal rows are
/// never rewritten.
fn hold_legacy_runs_without_target_tx(tx: &Transaction<'_>) -> Result<(), HarnessError> {
    let terminal: Vec<String> = [RunState::Succeeded, RunState::Failed, RunState::Stopped]
        .iter()
        .map(encode_state)
        .collect::<Result<Vec<_>, _>>()?;
    let mut statement = tx
        .prepare(
            "SELECT run_id, last_event_sequence, updated_at FROM runs
             WHERE repo_path = ''
               AND reconciliation_hold = 0
               AND state NOT IN (?1, ?2, ?3)",
        )
        .map_err(db)?;
    let rows = statement
        .query_map(params![terminal[0], terminal[1], terminal[2]], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    drop(statement);
    for (run_id, last_seq, now) in rows {
        let error = RunEventKind::Error {
            code: "legacyRunNeedsAuthorization".into(),
            message: "the run predates project authorization and is held for re-authorization"
                .into(),
        };
        let error_json = serde_json::to_string(&error).map_err(json_error)?;
        let from_state: String = tx
            .query_row(
                "SELECT state FROM runs WHERE run_id = ?1",
                params![run_id],
                |row| row.get(0),
            )
            .map_err(db)?;
        tx.execute(
            "INSERT INTO events (run_id, sequence, at, kind_json) VALUES (?1, ?2, ?3, ?4)",
            params![run_id, last_seq + 1, now, error_json],
        )
        .map_err(db)?;
        let from = decode_state(&from_state)
            .map_err(|error| internal(format!("legacy run state does not decode: {error}")))?;
        let transition = RunEventKind::StateChanged {
            from,
            to: RunState::NeedsReconciliation,
        };
        let transition_json = serde_json::to_string(&transition).map_err(json_error)?;
        tx.execute(
            "INSERT INTO events (run_id, sequence, at, kind_json) VALUES (?1, ?2, ?3, ?4)",
            params![run_id, last_seq + 2, now, transition_json],
        )
        .map_err(db)?;
        // Evidence over state: a mapped thread is an in-flight row; a threadless accepted
        // intake is a dispatch waiting for authorization.
        let resume = if from == RunState::Accepted && run_has_no_thread(tx, &RunId(run_id.clone()))
        {
            "legacyDispatch"
        } else {
            "legacyReconcile"
        };
        tx.execute(
            "UPDATE runs SET state = ?2, reconciliation_hold = 1, hold_kind = ?3,
             last_event_sequence = ?4, updated_at = ?5 WHERE run_id = ?1",
            params![
                run_id,
                encode_state(&RunState::NeedsReconciliation)?,
                resume,
                last_seq + 2,
                now,
            ],
        )
        .map_err(db)?;
    }
    Ok(())
}

/// Lexical path comparison for repository binding identity: equal paths mean the same
/// repository target.
fn same_repository_path(pinned: &str, authorized: &std::path::Path) -> bool {
    Path::new(pinned) == authorized
}

fn events_push_tx(
    tx: &Transaction<'_>,
    run: &mut RunRow,
    kind: &RunEventKind,
    now: &str,
) -> Result<(), HarnessError> {
    append_event_tx(tx, run, kind, now)?;
    Ok(())
}

type SnapshotContent = (
    Option<String>,
    Option<Vec<DiffFile>>,
    Option<(u32, u32, String)>,
);

fn run_summary_minimal(run_id: &RunId, now: &str) -> RunSummary {
    RunSummary {
        run_id: run_id.clone(),
        project_id: ProjectId(String::new()),
        thread_id: None,
        state: RunState::Failed,
        last_event_sequence: 0,
        created_at: now.to_owned(),
        updated_at: now.to_owned(),
    }
}

fn run_has_no_thread(tx: &Transaction<'_>, run_id: &RunId) -> bool {
    tx.query_row(
        "SELECT thread_id IS NULL FROM runs WHERE run_id = ?1",
        params![run_id.0],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .unwrap_or(false)
}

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
    pub hold_kind: Option<String>,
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

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StoredApprovalResponse {
    Summary(ApprovalSummary),
    /// The claim reserved this key; the executor outcome finalizes it.
    Reserved(ApprovalSummary),
    Expired,
}

/// One keyed outbound intent written with the mutation that caused it and delivered by the
/// worker in per-run order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum OutboxPayload {
    Dispatch { text: String },
    Message { thread_id: ThreadId, text: String },
    Stop { thread_id: ThreadId },
    ResolveApproval { approval: ApprovalSummary },
}

impl OutboxPayload {
    fn domain(&self) -> &'static str {
        match self {
            Self::Dispatch { .. } => "dispatch",
            Self::Message { .. } => "message",
            Self::Stop { .. } => "stop",
            Self::ResolveApproval { .. } => "approval-resolution",
        }
    }
}

/// One recorded backend turn for a run's message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRecord {
    pub message_command_id: String,
    pub backend_turn_id: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct OutboxIntent {
    pub intent_id: String,
    pub run_id: RunId,
    pub command_id: String,
    pub payload: OutboxPayload,
}

/// What to record when an intent's receipt arrives (or the orchestrator rejects it).
pub(crate) enum OutboxCompletion {
    Receipt,
    DispatchReceipt {
        thread_id: ThreadId,
    },
    DispatchRejected {
        message: String,
    },
    /// A permanent rejection of a non-dispatch intent: audited, then the queue advances.
    Rejected {
        message: String,
    },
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
    pub dispatch_command_id: &'a str,
    pub now: &'a str,
}

/// The one typed outcome of a turn. The string mapping below is the ONLY place a turn
/// outcome is spelled for storage; `completed` is the legacy snapshot alias for
/// `Succeeded`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TurnOutcome {
    Succeeded,
    Failed,
    Rejected,
}

impl TurnOutcome {
    fn as_str(&self) -> &'static str {
        match self {
            TurnOutcome::Succeeded => "succeeded",
            TurnOutcome::Failed => "failed",
            TurnOutcome::Rejected => "rejected",
        }
    }

    fn from_stored(raw: &str) -> Option<Self> {
        match raw {
            "succeeded" | "completed" => Some(TurnOutcome::Succeeded),
            "failed" => Some(TurnOutcome::Failed),
            "rejected" => Some(TurnOutcome::Rejected),
            _ => None,
        }
    }
}

pub(crate) enum RunOutcome {
    /// The run does not exist.
    Missing,
    /// A replayed source position; nothing changed.
    Duplicate,
    Applied(StoreMutation),
    /// The update was refused: the run state it committed (hold or audit) is in the
    /// payload and must be broadcast once; the caller then surfaces the refusal.
    Refused(StoreMutation),
}

pub(crate) struct MessageRequest<'a> {
    pub user: &'a UserId,
    pub run_id: &'a RunId,
    pub key: &'a IdempotencyKey,
    pub body_hash: &'a str,
    pub command_id: &'a str,
    pub text: &'a str,
    pub now: &'a str,
}

pub(crate) struct ApprovalClaimRequest<'a> {
    pub user: &'a UserId,
    pub approval_id: &'a ApprovalId,
    pub key: &'a IdempotencyKey,
    pub body_hash: &'a str,
    pub decision: ApprovalDecision,
    pub resolution_command_id: &'a str,
    /// Read inside the claim's write lock, so a deadline that passes while acquisition is
    /// blocked is still observed at the moment of authorization.
    pub now_fn: Box<dyn Fn() -> OffsetDateTime + Send>,
}

pub(crate) enum CreateRunOutcome {
    Created(StoreMutation),
    Existing(RunSummary),
    Conflict,
}

pub(crate) enum MessageOutcome {
    Stored(RunSummary),
    Conflict,
    Appended(StoreMutation),
}

pub(crate) enum StopLookup {
    Stored(RunSummary),
    Conflict,
    Completed(RunSummary),
    AlreadyStopping(RunSummary),
    NeedsStop,
}

pub(crate) enum ApprovalClaimOutcome {
    Stored(StoredApprovalResponse),
    Conflict,
    Consumed,
    /// A fresh key arrived after the deadline had already passed.
    Expired,
    /// The deadline crossed while the claim ran; the expiry and its events committed here.
    ExpiredWithEvents(StoreMutation),
    /// The run bars approvals: it is stopping or held for reconciliation.
    RunClosed(RunState),
    /// A reject, fully resolved inside the claim transaction.
    Rejected {
        approval: ApprovalSummary,
        mutation: StoreMutation,
    },
    /// An approve: claim reserved, the executor runs next.
    Claimed(Box<ClaimedApproval>),
}

pub(crate) struct ClaimedApproval {
    pub approval: ApprovalSummary,
    pub action_digest: String,
    pub project: AuthorizedProject,
    pub mutation: StoreMutation,
}

pub(crate) struct ApprovalResolution {
    pub approval: ApprovalSummary,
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
        hold_kind: row.get("hold_kind")?,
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
                repo_path, base_ref, stop_requested, reconciliation_hold, hold_kind, backend_instance, backend_thread_id, backend_sequence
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

fn insert_outbox_tx(
    tx: &Transaction<'_>,
    run_id: &RunId,
    command_id: &str,
    payload: &OutboxPayload,
    now: &str,
) -> Result<(), HarnessError> {
    let next_seq: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(outbox_seq), 0) + 1 FROM outbox WHERE run_id = ?1",
            params![run_id.0],
            |row| row.get(0),
        )
        .map_err(db)?;
    tx.execute(
        "INSERT INTO outbox (intent_id, run_id, outbox_seq, domain, command_id, payload_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            uuid::Uuid::new_v4().to_string(),
            run_id.0,
            next_seq,
            payload.domain(),
            command_id,
            serde_json::to_string(payload).map_err(json_error)?,
            now,
        ],
    )
    .map_err(db)?;
    Ok(())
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
         repo_path = ?6, base_ref = ?7, stop_requested = ?8, reconciliation_hold = ?9,
         hold_kind = ?10, backend_instance = ?11, backend_thread_id = ?12,
         backend_sequence = ?13
         WHERE run_id = ?1",
        params![
            run.run_id.0,
            encode_state(&run.state)?,
            run.thread_id.as_ref().map(|thread| thread.0.clone()),
            run.last_event_sequence as i64,
            run.updated_at,
            run.repo_path,
            run.base_ref,
            run.stop_requested as i64,
            run.reconciliation_hold as i64,
            run.hold_kind,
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
        let mut conn = Connection::open(path).map_err(db)?;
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
            SCHEMA_VERSION => {}
            version if (1..SCHEMA_VERSION).contains(&version) => {
                // Ordered, idempotent steps keyed by TARGET version; each runs in one
                // transaction together with its version stamp so an interrupted upgrade
                // reruns cleanly and a predecessor at any earlier version walks every step.
                loop {
                    let tx = conn.transaction().map_err(db)?;
                    let current: i64 = tx
                        .query_row("PRAGMA user_version", [], |row| row.get(0))
                        .map_err(db)?;
                    if current >= SCHEMA_VERSION {
                        tx.commit().map_err(db)?;
                        break;
                    }
                    let target = current + 1;
                    if target >= 2 {
                        for (column, kind) in [
                            ("repo_path", "TEXT NOT NULL DEFAULT ''"),
                            ("base_ref", "TEXT"),
                            ("stop_requested", "INTEGER NOT NULL DEFAULT 0"),
                            ("reconciliation_hold", "INTEGER NOT NULL DEFAULT 0"),
                            ("hold_kind", "TEXT"),
                            ("backend_instance", "TEXT"),
                            ("backend_thread_id", "TEXT"),
                            ("backend_sequence", "INTEGER NOT NULL DEFAULT 0"),
                        ] {
                            if !column_exists(&tx, "runs", column)? {
                                tx.execute(
                                    &format!("ALTER TABLE runs ADD COLUMN {column} {kind};"),
                                    [],
                                )
                                .map_err(db)?;
                            }
                        }
                    }
                    if target >= 3 {
                        tx.execute_batch(
                            "CREATE TABLE IF NOT EXISTS outbox (
                                intent_id TEXT PRIMARY KEY,
                                run_id TEXT NOT NULL REFERENCES runs(run_id),
                                outbox_seq INTEGER NOT NULL,
                                domain TEXT NOT NULL,
                                command_id TEXT NOT NULL,
                                payload_json TEXT NOT NULL,
                                created_at TEXT NOT NULL,
                                attempts INTEGER NOT NULL DEFAULT 0,
                                next_attempt_at TEXT,
                                claimed_at TEXT
                            );",
                        )
                        .map_err(db)?;
                    }
                    if target >= 4 {
                        for column in [
                            "intent_id",
                            "attempts",
                            "next_attempt_at",
                            "claimed_at",
                            "claim_token",
                        ] {
                            if !column_exists(&tx, "outbox", column)? {
                                let kind = match column {
                                    "intent_id" | "claim_token" => "TEXT",
                                    "attempts" => "INTEGER NOT NULL DEFAULT 0",
                                    _ => "TEXT",
                                };
                                tx.execute(
                                    &format!("ALTER TABLE outbox ADD COLUMN {column} {kind};"),
                                    [],
                                )
                                .map_err(db)?;
                            }
                        }
                        // Rows from an interrupted v3 database get derived identities; the
                        // (run, seq) pair was unique there.
                        tx.execute(
                            "UPDATE outbox SET intent_id = run_id || ':' || outbox_seq
                             WHERE intent_id IS NULL OR intent_id = ''",
                            [],
                        )
                        .map_err(db)?;
                    }
                    if target >= 6 {
                        tx.execute_batch(
                            "CREATE TABLE IF NOT EXISTS approval_audit (
                                audit_id TEXT PRIMARY KEY,
                                approval_id TEXT NOT NULL,
                                run_id TEXT NOT NULL,
                                state TEXT NOT NULL,
                                recorded_at TEXT NOT NULL
                            );",
                        )
                        .map_err(db)?;
                    }
                    // The legacy data migration runs exactly once, in the transaction
                    // that stamps the version crossing into schema 4 (the predecessor
                    // release already ran it for its own databases).
                    if target == 4 {
                        backfill_accepted_dispatch_intents_tx(&tx)?;
                        hold_legacy_runs_without_target_tx(&tx)?;
                    }
                    if target == 7 {
                        tx.execute_batch(
                            "CREATE TABLE IF NOT EXISTS turns (
                                run_id TEXT NOT NULL REFERENCES runs(run_id),
                                message_command_id TEXT NOT NULL,
                                backend_turn_id TEXT NOT NULL,
                                started_at TEXT NOT NULL,
                                PRIMARY KEY (run_id, message_command_id)
                            );
                             CREATE INDEX IF NOT EXISTS idx_turns_run ON turns(run_id);",
                        )
                        .map_err(db)?;
                    }
                    if target == 10 && !column_exists(&tx, "turns", "finish_seq")? {
                        tx.execute("ALTER TABLE turns ADD COLUMN finish_seq INTEGER;", [])
                            .map_err(db)?;
                    }
                    if target == 11 {
                        // The turns table becomes the only source of turn state: nullable
                        // backend ids, explicit start/finish ordinals. Pre-tracking rows
                        // carry no ordinals (they fail closed later, by design).
                        tx.execute_batch(
                            "CREATE TABLE IF NOT EXISTS turns_v11 (
                                 run_id TEXT NOT NULL REFERENCES runs(run_id),
                                 message_command_id TEXT NOT NULL,
                                 start_seq INTEGER,
                                 backend_turn_id TEXT,
                                 started_at TEXT,
                                 finished_at TEXT,
                                 outcome TEXT,
                                 finish_seq INTEGER,
                                 PRIMARY KEY (run_id, message_command_id)
                             );
                             INSERT OR IGNORE INTO turns_v11
                                 (run_id, message_command_id, backend_turn_id, started_at,
                                  finished_at, outcome, finish_seq)
                             SELECT run_id, message_command_id, backend_turn_id, started_at,
                                    finished_at, outcome, finish_seq FROM turns;
                             DROP TABLE turns;
                             ALTER TABLE turns_v11 RENAME TO turns;
                             CREATE INDEX IF NOT EXISTS idx_turns_run ON turns(run_id);
                             CREATE UNIQUE INDEX IF NOT EXISTS idx_turns_backend
                                 ON turns(run_id, backend_turn_id)
                                 WHERE backend_turn_id IS NOT NULL;",
                        )
                        .map_err(db)?;
                        if column_exists(&tx, "runs", "held_outcome")? {
                            tx.execute("ALTER TABLE runs DROP COLUMN held_outcome;", [])
                                .map_err(db)?;
                        }
                        if column_exists(&tx, "admitted_messages", "outcome")? {
                            tx.execute("ALTER TABLE admitted_messages DROP COLUMN outcome;", [])
                                .map_err(db)?;
                        }
                    }
                    if target == 9 {
                        tx.execute_batch(
                            "CREATE UNIQUE INDEX IF NOT EXISTS idx_snapshot_audit_position
                             ON snapshot_audit(run_id, backend_instance, backend_sequence);",
                        )
                        .map_err(db)?;
                        if !column_exists(&tx, "admitted_messages", "outcome")? {
                            tx.execute(
                                "ALTER TABLE admitted_messages ADD COLUMN outcome TEXT;",
                                [],
                            )
                            .map_err(db)?;
                        }
                    }
                    if target == 8 {
                        for (table, column, kind) in [
                            ("turns", "finished_at", "TEXT"),
                            ("turns", "outcome", "TEXT"),
                        ] {
                            if !column_exists(&tx, table, column)? {
                                tx.execute(
                                    &format!("ALTER TABLE {table} ADD COLUMN {column} {kind};"),
                                    [],
                                )
                                .map_err(db)?;
                            }
                        }
                        tx.execute_batch(
                            "CREATE TABLE IF NOT EXISTS admitted_messages (
                                run_id TEXT NOT NULL REFERENCES runs(run_id),
                                message_command_id TEXT NOT NULL,
                                admitted_at TEXT NOT NULL,
                                PRIMARY KEY (run_id, message_command_id)
                             );
                             CREATE TABLE IF NOT EXISTS snapshot_audit (
                                audit_id TEXT PRIMARY KEY,
                                run_id TEXT NOT NULL,
                                kind TEXT NOT NULL,
                                backend_instance TEXT NOT NULL,
                                backend_sequence INTEGER NOT NULL,
                                recorded_at TEXT NOT NULL
                             );",
                        )
                        .map_err(db)?;
                    }
                    if target == 5 {
                        // Held rows from schema 4 predate hold_kind; classify them by
                        // durable evidence: no mapped thread plus a live dispatch intent
                        // (and its persisted intake) is a legacy dispatch waiting to be
                        // re-authorized; anything else is a reconciled in-flight row.
                        tx.execute(
                            "UPDATE runs SET hold_kind = 'legacyDispatch'
                             WHERE reconciliation_hold = 1 AND hold_kind IS NULL
                               AND thread_id IS NULL
                               AND EXISTS (SELECT 1 FROM intake i WHERE i.run_id = runs.run_id)
                               AND EXISTS (
                                 SELECT 1 FROM outbox o
                                 WHERE o.run_id = runs.run_id AND o.domain = 'dispatch'
                               )",
                            [],
                        )
                        .map_err(db)?;
                        tx.execute(
                            "UPDATE runs SET hold_kind = 'legacyReconcile'
                             WHERE reconciliation_hold = 1 AND hold_kind IS NULL",
                            [],
                        )
                        .map_err(db)?;
                    }
                    tx.execute(&format!("PRAGMA user_version = {target};"), [])
                        .map_err(db)?;
                    tx.commit().map_err(db)?;
                }
            }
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

    /// Due intents where, per run, only the oldest unresolved turn (message/dispatch) is
    /// eligible — a turn in backoff or in flight holds its run's later turns — while
    /// cancellations and approval resolutions always flow regardless of order.
    pub(crate) fn next_outbox_intents(&self, now: &str) -> Result<Vec<OutboxIntent>, HarnessError> {
        let conn = self.lock_conn();
        let mut statement = conn
            .prepare(
                "SELECT o.intent_id, o.run_id, o.command_id, o.payload_json
                 FROM outbox o
                 WHERE (o.next_attempt_at IS NULL OR o.next_attempt_at <= ?1)
                   AND (
                     o.domain IN ('stop', 'approval-resolution')
                     OR o.outbox_seq = (
                       SELECT MIN(x.outbox_seq) FROM outbox x
                       WHERE x.run_id = o.run_id AND x.domain IN ('message', 'dispatch')
                     )
                   )
                 ORDER BY o.created_at ASC, o.run_id ASC, o.outbox_seq ASC
                 LIMIT 100000",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![now], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(db)?;
        let mut intents = Vec::new();
        for row in rows {
            let (intent_id, run_id, command_id, payload_json) = row.map_err(db)?;
            let payload: OutboxPayload = serde_json::from_str(&payload_json)
                .map_err(|error| internal(format!("outbox payload does not decode: {error}")))?;
            intents.push(OutboxIntent {
                intent_id,
                run_id: RunId(run_id),
                command_id,
                payload,
            });
        }
        Ok(intents)
    }

    /// Claims one intent for delivery with a lease and returns the fencing token that owns
    /// it. Concurrent drainers never carry the same intent; a crashed claimer's lease
    /// expires and the next claim mints a fresh token that fences the old one out.
    pub(crate) fn claim_outbox_intent(
        &self,
        intent_id: &str,
        now: &str,
        lease_cutoff: &str,
    ) -> Result<Option<String>, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        // Run eligibility (state and hold) is checked in the SAME transaction as the
        // claim, so a batch selected before a hold cannot claim after it.
        let eligible: Option<bool> = tx
            .query_row(
                "SELECT CASE
                   WHEN o.domain = 'stop' OR o.domain = 'approval-resolution' THEN 1
                   WHEN o.domain = 'dispatch' THEN
                     r.reconciliation_hold = 0
                     AND r.state = ?2
                   ELSE
                     r.reconciliation_hold = 0
                     AND r.stop_requested = 0
                     AND r.thread_id IS NOT NULL
                     AND r.state NOT IN (?3, ?4, ?5, ?6)
                 END
                 FROM outbox o JOIN runs r ON r.run_id = o.run_id
                 WHERE o.intent_id = ?1",
                params![
                    intent_id,
                    encode_state(&RunState::Accepted)?,
                    encode_state(&RunState::NeedsReconciliation)?,
                    encode_state(&RunState::Succeeded)?,
                    encode_state(&RunState::Failed)?,
                    encode_state(&RunState::Stopped)?,
                ],
                |row| row.get(0),
            )
            // Another delivery pass may have finished the intent since it was listed.
            .optional()
            .map_err(db)?;
        if eligible != Some(true) {
            tx.commit().map_err(db)?;
            return Ok(None);
        }
        let token = uuid::Uuid::new_v4().to_string();
        let claimed = tx
            .execute(
                "UPDATE outbox SET claimed_at = ?2, claim_token = ?4
                 WHERE intent_id = ?1 AND (claimed_at IS NULL OR claimed_at <= ?3)",
                params![intent_id, now, lease_cutoff, token],
            )
            .map_err(db)?;
        tx.commit().map_err(db)?;
        if claimed == 1 {
            Ok(Some(token))
        } else {
            Ok(None)
        }
    }

    /// Returns a transiently failed intent to the queue; only the current fencing token may
    /// release it. The first three attempts retry immediately; deeper attempts are deferred.
    pub(crate) fn release_outbox_intent(
        &self,
        intent_id: &str,
        token: &str,
        deferred_deadline: &str,
    ) -> Result<(), HarnessError> {
        let conn = self.lock_conn();
        conn.execute(
            "UPDATE outbox SET claimed_at = NULL, claim_token = NULL, attempts = attempts + 1,
                next_attempt_at = CASE WHEN attempts + 1 <= 3 THEN NULL ELSE ?3 END
             WHERE intent_id = ?1 AND claim_token = ?2",
            params![intent_id, token, deferred_deadline],
        )
        .map_err(db)?;
        Ok(())
    }

    /// Records a receipt (or a permanent rejection) for the exact claimed intent and removes
    /// it from the outbox. The dispatch side effects commit in the same transaction as the
    /// removal, and the delete matches both the identity and the command id.
    pub(crate) fn complete_outbox(
        &self,
        intent: &OutboxIntent,
        token: &str,
        completion: OutboxCompletion,
        now: &str,
    ) -> Result<StoreMutation, HarnessError> {
        let run_id = &intent.run_id;
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        // Validate fencing ownership before applying any state or event.
        let owned: Option<String> = tx
            .query_row(
                "SELECT claim_token FROM outbox WHERE intent_id = ?1 AND command_id = ?2",
                params![intent.intent_id, intent.command_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        if owned.as_deref() != Some(token) {
            // A stale holder (or an already-completed intent): no outcome, no delete.
            return Ok(StoreMutation {
                run: run_summary_minimal(run_id, now),
                events: Vec::new(),
            });
        }
        let mut run = match read_run_tx(&tx, run_id)? {
            Some(run) => run,
            None => {
                // The run row is gone; drop the orphaned intent by its exact identity.
                tx.execute(
                    "DELETE FROM outbox WHERE intent_id = ?1 AND command_id = ?2 AND claim_token = ?3",
                    params![intent.intent_id, intent.command_id, token],
                )
                .map_err(db)?;
                tx.commit().map_err(db)?;
                return Ok(StoreMutation {
                    run: run_summary_minimal(run_id, now),
                    events: Vec::new(),
                });
            }
        };
        let mut events = Vec::new();
        run.updated_at = now.to_owned();
        match completion {
            OutboxCompletion::Receipt => {}
            OutboxCompletion::DispatchReceipt { thread_id } => {
                // The outcome of an RPC already in flight when a hold committed is still
                // recorded: the thread mapping is durable evidence. The hold (and the run's
                // reconciliation state) stays.
                run.thread_id = Some(thread_id);
                if run.state == RunState::Accepted && !run.reconciliation_hold {
                    run.state = RunState::Queued;
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::StateChanged {
                            from: RunState::Accepted,
                            to: RunState::Queued,
                        },
                        now,
                    )?);
                }
            }
            OutboxCompletion::DispatchRejected { message } => {
                if run.state == RunState::Accepted {
                    run.state = RunState::Failed;
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::Error {
                            code: "orchestratorRejected".into(),
                            message,
                        },
                        now,
                    )?);
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::StateChanged {
                            from: RunState::Accepted,
                            to: RunState::Failed,
                        },
                        now,
                    )?);
                }
            }
            OutboxCompletion::Rejected { message } => {
                let is_stop = matches!(intent.payload, OutboxPayload::Stop { .. });
                if is_stop {
                    // A rejected cancellation stays retryable: release the intent marker so
                    // a later stop key can re-arm it.
                    run.stop_requested = false;
                }
                let settled = if !is_stop {
                    // A permanently rejected follow-up settles its turn row (Rejected
                    // with a finish ordinal): the message will never start a turn.
                    // Resolving the last open row runs the same seal decision as a turn
                    // finish — only when a row actually settled here.
                    tx.execute(
                        "UPDATE turns SET outcome = ?2,
                         finish_seq = (SELECT COALESCE(MAX(finish_seq), 0) + 1 FROM turns WHERE run_id = ?1)
                         WHERE run_id = ?1 AND message_command_id = ?3 AND finish_seq IS NULL",
                        params![
                            run.run_id.0,
                            TurnOutcome::Rejected.as_str(),
                            intent.command_id
                        ],
                    )
                    .map_err(db)?
                } else {
                    0
                };
                if !run.state.is_terminal() {
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::Error {
                            code: if is_stop {
                                "stopDeliveryRejected".into()
                            } else {
                                "deliveryRejected".into()
                            },
                            message,
                        },
                        now,
                    )?);
                    if settled > 0 {
                        Self::seal_if_resolved_tx(&tx, &mut run, &mut events, now)?;
                    }
                }
            }
        }
        write_run_tx(&tx, &run)?;
        tx.execute(
            "DELETE FROM outbox WHERE intent_id = ?1 AND command_id = ?2 AND claim_token = ?3",
            params![intent.intent_id, intent.command_id, token],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(StoreMutation {
            run: run.summary(),
            events,
        })
    }

    /// Lifts a reconciliation hold after the project target has been re-authorized through
    /// the policy. The decision recomputes from the turns table: every row finished seals
    /// by the last non-rejected finish; a started unfinished row with a mapped thread
    /// resumes running; the unstarted initial row with a verified pending dispatch intent
    /// resumes accepted; anything else refuses and stays held. The evidence is audited.
    pub fn lift_hold(
        &self,
        user: &UserId,
        run_id: &RunId,
        authorized: &AuthorizedProject,
        evidence: &str,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        // Terminality first: a lift NEVER mutates a terminal run. A later disposition
        // (for example a stop that raced the hold) is sealed history; new evidence goes
        // to the audit table, never the sealed journal.
        if run.state.is_terminal() {
            tx.execute(
                "INSERT INTO approval_audit (audit_id, approval_id, run_id, state, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    uuid::Uuid::new_v4().to_string(),
                    format!("lift-{}", uuid::Uuid::new_v4()),
                    run.run_id.0,
                    "liftRefused",
                    now,
                ],
            )
            .map_err(db)?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::Forbidden);
        }
        if !run.reconciliation_hold && run.state != RunState::NeedsReconciliation {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: RunState::Running,
            });
        }
        let pinned = !run.repo_path.is_empty();
        let mapped = run.thread_id.is_some();
        let same_repository = pinned && same_repository_path(&run.repo_path, &authorized.repo_path);
        if pinned && !same_repository {
            let audit = RunEventKind::Error {
                code: "liftRepositoryMismatch".into(),
                message: format!(
                    "the run is pinned to {} but the project now authorizes {}; the run stays held",
                    run.repo_path,
                    authorized.repo_path.to_string_lossy()
                ),
            };
            events_push_tx(&tx, &mut run, &audit, now)?;
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::Forbidden);
        }
        if mapped && !pinned {
            let audit = RunEventKind::Error {
                code: "liftTargetMissing".into(),
                message: "the run has a mapped thread but no verified repository binding; the run stays held".into(),
            };
            events_push_tx(&tx, &mut run, &audit, now)?;
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::Forbidden);
        }
        // Rule 6 — the lift decision recomputes from the turns table. No stored
        // disposition, no defaults. The only exception is the sanctioned legacy resume
        // shape: a threadless held intake with a pending dispatch intent, whose
        // re-dispatch creates the missing evidence.
        let has_dispatch_intent: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM outbox WHERE run_id = ?1 AND domain = 'dispatch')",
                params![run.run_id.0],
                |row| row.get(0),
            )
            .map_err(db)?;
        let turn_rows: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE run_id = ?1",
                params![run.run_id.0],
                |row| row.get(0),
            )
            .map_err(db)?;
        if turn_rows == 0 && (mapped || !has_dispatch_intent) {
            let audit = RunEventKind::Error {
                code: "unverifiableOutcome".into(),
                message: "the run has no recorded turn evidence; the lift is refused and the run stays held".into(),
            };
            events_push_tx(&tx, &mut run, &audit, now)?;
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::Forbidden);
        }
        let unfinished_rows: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE run_id = ?1 AND finish_seq IS NULL",
                params![run.run_id.0],
                |row| row.get(0),
            )
            .map_err(db)?;
        // The approval barrier is evaluated BEFORE any success is recorded: a lift that
        // cannot seal journals one accurate refusal and stays held.
        let approvals_pending = Self::approvals_blocking_tx(&tx, &run.run_id)?;
        if unfinished_rows == 0 && turn_rows > 0 && approvals_pending {
            run.reconciliation_hold = true;
            run.hold_kind = Some("approvalBarrier".into());
            run.updated_at = now.to_owned();
            events_push_tx(
                &tx,
                &mut run,
                &RunEventKind::Error {
                    code: "approvalBarrier".into(),
                    message: "an approval of the run is unresolved; the lift cannot seal".into(),
                },
                now,
            )?;
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::Forbidden);
        }
        run.reconciliation_hold = false;
        run.hold_kind = None;
        run.updated_at = now.to_owned();
        let mut events = Vec::new();
        events.push(append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::Error {
                code: "reconciliationHoldLifted".into(),
                message: evidence.to_owned(),
            },
            now,
        )?);
        let to = if unfinished_rows == 0 && turn_rows > 0 {
            // Every row finished: seal by the last NON-REJECTED finish (a rejected row
            // records a message T3 refused and never decides the outcome).
            let last_outcome: Option<String> = tx
                .query_row(
                    "SELECT outcome FROM turns
                     WHERE run_id = ?1 AND outcome != 'rejected'
                     ORDER BY finish_seq DESC LIMIT 1",
                    params![run.run_id.0],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?
                .flatten();
            let Some(derived) = last_outcome.as_deref().and_then(TurnOutcome::from_stored) else {
                run.reconciliation_hold = true;
                run.hold_kind = Some("unverifiableOutcome".into());
                events.push(append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::Error {
                        code: "unverifiableOutcome".into(),
                        message: "no derivable turn outcome; the run stays held".into(),
                    },
                    now,
                )?);
                write_run_tx(&tx, &run)?;
                tx.commit().map_err(db)?;
                return Err(HarnessError::Forbidden);
            };
            match derived {
                TurnOutcome::Succeeded => RunState::Succeeded,
                TurnOutcome::Failed | TurnOutcome::Rejected => RunState::Failed,
            }
        } else if unfinished_rows > 0 && mapped {
            // Unfinished work on a mapped, reauthorized thread resumes delivery. A
            // pending approval is the state the resolution path resumes from, so it is
            // preserved (AwaitingApproval). Otherwise a started turn means execution
            // was observed: resume running; nothing started yet restores QUEUED so the
            // later Started works naturally (delivery still happens for queued runs).
            if approvals_pending {
                RunState::AwaitingApproval
            } else {
                let started_unfinished: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM turns
                         WHERE run_id = ?1 AND start_seq IS NOT NULL AND finish_seq IS NULL",
                        params![run.run_id.0],
                        |row| row.get(0),
                    )
                    .map_err(db)?;
                if started_unfinished > 0 {
                    Self::ensure_start_evidence_tx(&tx, &run.run_id)?;
                    RunState::Running
                } else {
                    RunState::Queued
                }
            }
        } else {
            // The initial row unstarted with a verified pending dispatch intent resumes
            // accepted (keeping the intent); anything else refuses and stays held.
            // A migrated run with NO turn rows at all is treated as an unstarted
            // initial row when its dispatch intent is still pending (rule 6's accepted
            // resume); its re-dispatch creates the missing evidence.
            let initial_unstarted: bool = if turn_rows == 0 {
                has_dispatch_intent
            } else {
                tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM turns t
                     WHERE t.run_id = ?1 AND t.start_seq IS NULL
                       AND NOT EXISTS (
                         SELECT 1 FROM admitted_messages m
                         WHERE m.run_id = t.run_id
                           AND m.message_command_id = t.message_command_id
                       ))",
                    params![run.run_id.0],
                    |row| row.get(0),
                )
                .map_err(db)?
            };
            if !(initial_unstarted && has_dispatch_intent) {
                run.reconciliation_hold = true;
                run.hold_kind = Some("liftRefused".into());
                events.push(append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::Error {
                        code: "liftRefused".into(),
                        message:
                            "no derivable resume from the recorded turn state; the run stays held"
                                .into(),
                    },
                    now,
                )?);
                write_run_tx(&tx, &run)?;
                tx.commit().map_err(db)?;
                return Err(HarnessError::Forbidden);
            }
            // Reauthorize access, but fill ONLY bindings that were absent: an existing
            // intake commit (repo pin, base ref) is never replaced.
            if run.repo_path.is_empty() {
                run.repo_path = authorized.repo_path.to_string_lossy().into_owned();
            }
            if run.base_ref.is_none() {
                run.base_ref = authorized.base_ref.clone();
            }
            RunState::Accepted
        };
        let from = run.state;
        run.state = to;
        events.push(append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::StateChanged { from, to },
            now,
        )?);
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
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
        let first_retained: u64 = conn
            .query_row(
                "SELECT COALESCE(MIN(sequence), 1) FROM events WHERE run_id = ?1",
                params![run_id.0],
                |row| row.get::<_, i64>(0).map(|value| value.max(0) as u64),
            )
            .map_err(db)?;
        // A cursor behind retention (its successor predates the first retained event) and a
        // cursor ahead of the run both resolve to a snapshot.
        let behind_retention = after
            .and_then(|cursor| cursor.checked_add(1))
            .map(|next| next < first_retained)
            .unwrap_or(false);
        match after {
            None => Ok(EventsPage::Snapshot {
                run: run.summary(),
                events: read_events_tx_txless(&conn, run_id)?,
            }),
            Some(_) if behind_retention => Ok(EventsPage::Snapshot {
                run: run.summary(),
                events: read_events_tx_txless(&conn, run_id)?,
            }),
            Some(cursor) if cursor == run.last_event_sequence => Ok(EventsPage::Events {
                // Resuming at the tip: an empty page confirms the cursor.
                events: Vec::new(),
            }),
            Some(cursor) if cursor < run.last_event_sequence => {
                // Tail reads use the (run, sequence) key and decode only the requested
                // suffix.
                let mut statement = conn
                    .prepare(
                        "SELECT sequence, at, kind_json FROM events
                         WHERE run_id = ?1 AND sequence > ?2 ORDER BY sequence",
                    )
                    .map_err(db)?;
                let rows = statement
                    .query_map(params![run_id.0, cursor as i64], |row| {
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
                    let kind: RunEventKind = serde_json::from_str(&kind_json).map_err(|error| {
                        internal(format!("stored event does not decode: {error}"))
                    })?;
                    events.push(RunEvent {
                        sequence: sequence.max(0) as u64,
                        run_id: run_id.clone(),
                        at,
                        kind,
                    });
                }
                Ok(EventsPage::Events { events })
            }
            Some(_) => Ok(EventsPage::Snapshot {
                run: run.summary(),
                events: read_events_tx_txless(&conn, run_id)?,
            }),
        }
    }

    pub fn list_runs(&self) -> Result<Vec<RunRow>, HarnessError> {
        let conn = self.lock_conn();
        let mut statement = conn
            .prepare(
                "SELECT run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                        repo_path, base_ref, stop_requested, reconciliation_hold, hold_kind, backend_instance, backend_thread_id, backend_sequence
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
                        repo_path, base_ref, stop_requested, reconciliation_hold, hold_kind, backend_instance, backend_thread_id, backend_sequence
                 FROM runs WHERE user_id = ?1
                 ORDER BY updated_at DESC, created_at DESC, run_id DESC
                 LIMIT ?2",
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
            hold_kind: None,
            backend_instance: None,
            backend_thread_id: None,
            backend_sequence: 0,
        };
        tx.execute(
            "INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at,
                               repo_path, base_ref, stop_requested, reconciliation_hold, hold_kind, backend_instance, backend_thread_id, backend_sequence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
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
                run.hold_kind,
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
        insert_outbox_tx(
            &tx,
            new.run_id,
            new.dispatch_command_id,
            &OutboxPayload::Dispatch {
                text: new.text.to_owned(),
            },
            new.now,
        )?;
        // The initial dispatch is a first-class admitted turn: it is created here, in
        // the intake transaction, keyed by the dispatch command id. Its backend id stays
        // NULL until the backend names it; until its completion receipt finishes it the
        // run can never seal, and there is no default turn outcome anywhere.
        tx.execute(
            "INSERT INTO turns (run_id, message_command_id, backend_turn_id, started_at)
             VALUES (?1, ?2, NULL, ?3)",
            params![new.run_id.0, new.dispatch_command_id, new.now],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(CreateRunOutcome::Created(StoreMutation {
            run: run.summary(),
            events: vec![event],
        }))
    }

    /// Terminal stop evidence from the orchestrator. The decision happens inside one
    /// transaction: replays deduplicate first, an already-stopped run is an idempotent
    /// no-op, and any active or reconciling state moves to stopped.
    pub fn stop_transition(
        &self,
        run_id: &RunId,
        source: Option<&SourcePosition>,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        match check_source_tx(&tx, &mut run, source, now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
        }
        if run.state == RunState::Stopped {
            run.updated_at = now.to_owned();
            advance_source(&mut run, source);
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            return Ok(RunOutcome::Applied(StoreMutation {
                run: run.summary(),
                events: Vec::new(),
            }));
        }
        match run.state {
            RunState::Queued
            | RunState::Running
            | RunState::AwaitingApproval
            | RunState::NeedsReconciliation => {
                let from = run.state;
                run.state = RunState::Stopped;
                // A confirmed stop retires any live hold in the same transaction: a
                // sealed run must never carry a hold a lift could reopen.
                run.reconciliation_hold = false;
                run.hold_kind = None;
                run.updated_at = now.to_owned();
                let event = append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::StateChanged {
                        from,
                        to: RunState::Stopped,
                    },
                    now,
                )?;
                advance_source(&mut run, source);
                write_run_tx(&tx, &run)?;
                tx.commit().map_err(db)?;
                Ok(RunOutcome::Applied(StoreMutation {
                    run: run.summary(),
                    events: vec![event],
                }))
            }
            other => Err(HarnessError::InvalidTransition {
                from: other,
                to: RunState::Stopped,
            }),
        }
    }

    /// The backend began executing the dispatched initial turn: the Queued -> Running
    /// edge and the initial turn's start ordinal are committed in this one transaction.
    pub fn initial_turn_started(
        &self,
        run_id: &RunId,
        source: Option<&SourcePosition>,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        match check_source_tx(&tx, &mut run, source, now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
        }
        if run.state != RunState::Queued {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: RunState::Running,
            });
        }
        run.state = RunState::Running;
        run.updated_at = now.to_owned();
        let mut events = Vec::with_capacity(2);
        events.push(append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::StateChanged {
                from: RunState::Queued,
                to: RunState::Running,
            },
            now,
        )?);
        tx.execute(
            "UPDATE turns SET start_seq = (SELECT COALESCE(MAX(start_seq), 0) + 1 FROM turns WHERE run_id = ?1)
             WHERE run_id = ?1 AND start_seq IS NULL AND finish_seq IS NULL
               AND NOT EXISTS (
                 SELECT 1 FROM admitted_messages m
                 WHERE m.run_id = turns.run_id
                   AND m.message_command_id = turns.message_command_id
               )",
            params![run.run_id.0],
        )
        .map_err(db)?;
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
        match check_source_tx(&tx, &mut run, source, now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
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

/// Replays of an already-watermarked source position are dropped. The first update pins
/// the backend instance; an update from any other instance on the same thread refuses,
/// holds the run for explicit resynchronization, and audits the refusal.
/// Outcome of the source fence applied to every external update.
enum SourceCheck {
    /// The source is valid and newer; the caller may project and advance the cursor.
    NotDuplicate,
    /// The source position was already consumed; the caller changes nothing.
    Duplicate,
    /// The source instance does not match the pinned one. For live runs the fence has
    /// already committed the hold here — its mutation carries the hold event exactly once
    /// (replays of the same foreign-instance hold carry no events) and the caller must
    /// broadcast it before surfacing the refusal. Sealed runs are never mutated.
    ForeignInstance(StoreMutation),
}

/// THE source fence for every external update path: thread id, pinned instance and
/// strictly increasing sequence, checked before any projection or cursor write. A foreign
/// instance on a live run applies the hold and audit here (committed by the caller before
/// the refusal error); sealed runs are never mutated by this fence.
fn check_source_tx(
    tx: &Transaction<'_>,
    run: &mut RunRow,
    source: Option<&SourcePosition>,
    now: &str,
) -> Result<SourceCheck, HarnessError> {
    let Some(source) = source else {
        return Ok(SourceCheck::NotDuplicate);
    };
    if run.thread_id.as_ref() != Some(&source.thread_id) {
        return Err(internal(
            "update source thread does not match the run's mapped thread",
        ));
    }
    if let Some(pinned) = run.backend_instance.as_deref() {
        if pinned != source.backend_instance {
            // The hold commits once per run and foreign-instance hold: replays keep the
            // hold visible without a second event, and the caller broadcasts whatever this
            // fence committed.
            let replayed =
                run.reconciliation_hold && run.hold_kind.as_deref() == Some("foreignInstance");
            let mut events = Vec::new();
            if !run.state.is_terminal() && !replayed {
                run.reconciliation_hold = true;
                run.hold_kind = Some("foreignInstance".into());
                run.updated_at = now.to_owned();
                let error = RunEventKind::Error {
                    code: "backendInstanceChanged".into(),
                    message: format!(
                        "an update arrived from backend instance {} while {} is pinned; the run is held for resynchronization",
                        source.backend_instance, pinned
                    ),
                };
                events.push(append_event_tx(tx, run, &error, now)?);
                write_run_tx(tx, run)?;
            }
            return Ok(SourceCheck::ForeignInstance(StoreMutation {
                run: run.summary(),
                events,
            }));
        }
        if run.backend_sequence >= source.sequence {
            return Ok(SourceCheck::Duplicate);
        }
    }
    Ok(SourceCheck::NotDuplicate)
}

/// Dispositions of an update arriving for a sealed run.
enum SealedFence {
    /// The source position is stale or foreign: audited idempotently, cursor untouched.
    Quarantined,
    /// A genuinely newer pinned source: audited and the cursor advanced.
    Advanced,
}

/// The one source fence for sealed runs: thread, pinned instance, strictly increasing
/// sequence. Invalid identities are quarantined in an idempotent audit (one row per source
/// position) without adopting a watermark or touching the sealed history; only a genuinely
/// newer pinned source advances the cursor.
fn seal_fence_tx(
    tx: &Transaction<'_>,
    run: &mut RunRow,
    source: &SourcePosition,
    now: &str,
    newer_kind: &str,
    stale_kind: &str,
) -> Result<SealedFence, HarnessError> {
    if run.thread_id.as_ref() != Some(&source.thread_id) {
        return Err(internal(
            "update source thread does not match the run's mapped thread",
        ));
    }
    let foreign = run
        .backend_instance
        .as_deref()
        .map(|pinned| pinned != source.backend_instance)
        .unwrap_or(false);
    let stale = run
        .backend_instance
        .as_deref()
        .map(|pinned| pinned == source.backend_instance)
        .unwrap_or(false)
        && run.backend_sequence >= source.sequence;
    let kind = if foreign {
        "foreignInstance".to_owned()
    } else if stale {
        stale_kind.to_owned()
    } else {
        newer_kind.to_owned()
    };
    tx.execute(
        "INSERT OR IGNORE INTO snapshot_audit (audit_id, run_id, kind, backend_instance, backend_sequence, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            uuid::Uuid::new_v4().to_string(),
            run.run_id.0,
            kind,
            source.backend_instance,
            source.sequence as i64,
            now,
        ],
    )
    .map_err(db)?;
    if !foreign && !stale {
        advance_source(run, Some(source));
        write_run_tx(tx, run)?;
        Ok(SealedFence::Advanced)
    } else {
        Ok(SealedFence::Quarantined)
    }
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
                repo_path, base_ref, stop_requested, reconciliation_hold, hold_kind, backend_instance, backend_thread_id, backend_sequence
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
        request: MessageRequest<'_>,
    ) -> Result<MessageOutcome, HarnessError> {
        let MessageRequest {
            user,
            run_id,
            key,
            body_hash,
            command_id: message_command_id,
            text,
            now,
        } = request;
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
        if run.state.is_terminal()
            || run.stop_requested
            || run.reconciliation_hold
            || run.state == RunState::NeedsReconciliation
        {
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
        insert_outbox_tx(
            &tx,
            run_id,
            message_command_id,
            &OutboxPayload::Message {
                thread_id,
                text: text.to_owned(),
            },
            now,
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO admitted_messages (run_id, message_command_id, admitted_at)
             VALUES (?1, ?2, ?3)",
            params![run_id.0, message_command_id, now],
        )
        .map_err(db)?;
        // Each admitted message creates its turn row with the intent: the turns table is
        // the only source of turn and roll-up state.
        tx.execute(
            "INSERT OR IGNORE INTO turns (run_id, message_command_id, started_at)
             VALUES (?1, ?2, ?3)",
            params![run_id.0, message_command_id, now],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(MessageOutcome::Appended(StoreMutation {
            run: summary,
            events: vec![event],
        }))
    }

    pub fn stop_lookup(
        &self,
        user: &UserId,
        run_id: &RunId,
        key: &IdempotencyKey,
        body_hash: &str,
        stop_command_id: &str,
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
            RunState::Queued
            | RunState::Running
            | RunState::AwaitingApproval
            | RunState::NeedsReconciliation => {
                let thread_id = run
                    .thread_id
                    .clone()
                    .ok_or_else(|| internal("a dispatched run is missing its thread id"))?;
                run.stop_requested = true;
                run.updated_at = now.to_owned();
                write_run_tx(&tx, &run)?;
                insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
                insert_outbox_tx(
                    &tx,
                    run_id,
                    stop_command_id,
                    &OutboxPayload::Stop {
                        thread_id: thread_id.clone(),
                    },
                    now,
                )?;
                let _ = thread_id;
                tx.commit().map_err(db)?;
                Ok(StopLookup::NeedsStop)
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
        match check_source_tx(&tx, &mut run, source, now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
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

    /// Moves the approval to `next` with its ApprovalResolved event. With `resume_run`, a
    /// run in `awaiting_approval` also returns to `running`; the intermediate approved and
    /// executing states keep the run waiting. A terminal run keeps its terminal transition
    /// as the last event: the approval state still moves, but nothing is appended.
    fn resolve_approval_tx(
        tx: &Transaction<'_>,
        approval: &mut ApprovalRow,
        next: ApprovalState,
        run: &mut RunRow,
        now: &str,
        resume_run: bool,
    ) -> Result<Vec<RunEvent>, HarnessError> {
        let mut events = Vec::new();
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
        if run.state.is_terminal() {
            // The run keeps its terminal transition as the last event so the stream's end
            // stays final; the late outcome lands in the durable approval audit table.
            tx.execute(
                "INSERT INTO approval_audit (audit_id, approval_id, run_id, state, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    uuid::Uuid::new_v4().to_string(),
                    approval.approval_id.0,
                    run.run_id.0,
                    encode_state(&next)?,
                    now,
                ],
            )
            .map_err(db)?;
            write_run_tx(tx, run)?;
            return Ok(events);
        }
        events.push(append_event_tx(
            tx,
            run,
            &RunEventKind::ApprovalResolved {
                approval_id: approval.approval_id.clone(),
                state: next,
            },
            now,
        )?);
        if resume_run {
            // Restore the resolution resume edge from the approval-waiting state...
            if run.state == RunState::AwaitingApproval {
                run.state = RunState::Running;
                run.updated_at = now.to_owned();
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
            // ...and releasing the last approval barrier ALWAYS runs the common seal
            // decision, whatever live state the lift had restored: if every turn is
            // finished, no further T3 finish is required.
            if run.state == RunState::Running {
                Self::ensure_start_evidence_tx(tx, &run.run_id)?;
                Self::seal_if_resolved_tx(tx, run, &mut events, now)?;
            }
        }
        write_run_tx(tx, run)?;
        Ok(events)
    }

    /// Restart reconciliation for a run whose backend state is unknown: the run stops
    /// automatic execution, carries the hold bit, and the diagnostic precedes the state
    /// change.
    pub fn reconcile_run(&self, run_id: &RunId, now: &str) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        match run.state {
            RunState::Queued | RunState::Running => {}
            _ => {
                return Ok(RunOutcome::Missing);
            }
        }
        let from = run.state;
        run.reconciliation_hold = true;
        run.hold_kind = Some("restart".into());
        run.state = RunState::NeedsReconciliation;
        run.updated_at = now.to_owned();
        let restart_error = RunEventKind::Error {
            code: "processRestarted".into(),
            message: "the harness restarted while the run was in progress".into(),
        };
        let resumed_error = append_event_tx(&tx, &mut run, &restart_error, now)?;
        let resumed_state = append_event_tx(
            &tx,
            &mut run,
            &RunEventKind::StateChanged {
                from,
                to: RunState::NeedsReconciliation,
            },
            now,
        )?;
        let events = vec![resumed_error, resumed_state];
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
    }

    /// The single write transaction that claims an approval: authenticated owner, pending
    /// state, the actual current time against the expiry, an active run, and the request
    /// key/hash binding all settle here. Approve reserves the key and hands the executor
    /// outcome to `finish_approval_execution`; reject completes inside this transaction.
    pub fn claim_approval(
        &self,
        request: ApprovalClaimRequest<'_>,
    ) -> Result<ApprovalClaimOutcome, HarnessError> {
        let ApprovalClaimRequest {
            user,
            approval_id,
            key,
            body_hash,
            decision,
            resolution_command_id,
            now_fn,
        } = request;
        let scope = format!("approval:{}", approval_id.0);
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        // The authoritative time is read after the write lock is held.
        let now = now_fn();
        let now_str = clock::format_timestamp(now)
            .map_err(|error| internal(format!("timestamp formatting failed: {error}")))?;
        let mut approval = read_approval_tx(&tx, approval_id)?.ok_or(HarnessError::NotFound)?;
        let mut run = read_run_tx(&tx, &approval.run_id)?
            .ok_or_else(|| internal("approval row references a missing run"))?;
        if &run.user_id != user {
            return Err(HarnessError::NotFound);
        }
        if let Some(existing) = read_request_tx(&tx, user, &scope, key)? {
            if existing.body_hash != body_hash {
                return Ok(ApprovalClaimOutcome::Conflict);
            }
            let response: StoredApprovalResponse = serde_json::from_str(&existing.response_json)
                .map_err(|error| internal(format!("stored response does not decode: {error}")))?;
            return Ok(ApprovalClaimOutcome::Stored(response));
        }
        let response_for =
            |approval: &ApprovalRow, state: ApprovalState| -> Result<String, HarnessError> {
                let mut summary = approval.summary();
                summary.state = state;
                serde_json::to_string(&StoredApprovalResponse::Summary(summary)).map_err(json_error)
            };
        if approval.state != ApprovalState::Pending {
            if approval.state == ApprovalState::Expired {
                let response =
                    serde_json::to_string(&StoredApprovalResponse::Expired).map_err(json_error)?;
                insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
                tx.commit().map_err(db)?;
                return Ok(ApprovalClaimOutcome::Expired);
            }
            return Ok(ApprovalClaimOutcome::Consumed);
        }
        let expires_at = clock::parse_timestamp(&approval.expires_at)
            .map_err(|error| internal(format!("stored expiry does not decode: {error}")))?;
        if expires_at <= now {
            let events = Self::resolve_approval_tx(
                &tx,
                &mut approval,
                ApprovalState::Expired,
                &mut run,
                &now_str,
                true,
            )?;
            let response =
                serde_json::to_string(&StoredApprovalResponse::Expired).map_err(json_error)?;
            insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
            insert_outbox_tx(
                &tx,
                &approval.run_id,
                resolution_command_id,
                &OutboxPayload::ResolveApproval {
                    approval: approval.summary(),
                },
                &now_str,
            )?;
            tx.commit().map_err(db)?;
            return Ok(ApprovalClaimOutcome::ExpiredWithEvents(StoreMutation {
                run: run.summary(),
                events,
            }));
        }
        if run.state.is_terminal() {
            return Ok(ApprovalClaimOutcome::Consumed);
        }
        if decision == ApprovalDecision::Approve && (run.stop_requested || run.reconciliation_hold)
        {
            return Ok(ApprovalClaimOutcome::RunClosed(run.state));
        }
        match decision {
            ApprovalDecision::Reject => {
                let events = Self::resolve_approval_tx(
                    &tx,
                    &mut approval,
                    ApprovalState::Rejected,
                    &mut run,
                    &now_str,
                    true,
                )?;
                let response = response_for(&approval, ApprovalState::Rejected)?;
                insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
                insert_outbox_tx(
                    &tx,
                    &approval.run_id,
                    resolution_command_id,
                    &OutboxPayload::ResolveApproval {
                        approval: approval.summary(),
                    },
                    &now_str,
                )?;
                tx.commit().map_err(db)?;
                Ok(ApprovalClaimOutcome::Rejected {
                    approval: approval.summary(),
                    mutation: StoreMutation {
                        run: run.summary(),
                        events,
                    },
                })
            }
            ApprovalDecision::Approve => {
                let mut events = Vec::new();
                for state in [ApprovalState::Approved, ApprovalState::Executing] {
                    let step_events = Self::resolve_approval_tx(
                        &tx,
                        &mut approval,
                        state,
                        &mut run,
                        &now_str,
                        false,
                    )?;
                    events.extend(step_events);
                }
                let claimed_summary = {
                    let mut summary = approval.summary();
                    summary.state = ApprovalState::Executing;
                    summary
                };
                let response = serde_json::to_string(&StoredApprovalResponse::Reserved(
                    claimed_summary.clone(),
                ))
                .map_err(json_error)?;
                insert_request_tx(&tx, user, &scope, key, body_hash, &response)?;
                tx.commit().map_err(db)?;
                let project = AuthorizedProject {
                    id: run.project_id.clone(),
                    repo_path: run.repo_path.clone().into(),
                    base_ref: run.base_ref.clone(),
                };
                Ok(ApprovalClaimOutcome::Claimed(Box::new(ClaimedApproval {
                    approval: claimed_summary,
                    action_digest: approval.action_hash.clone(),
                    project,
                    mutation: StoreMutation {
                        run: run.summary(),
                        events,
                    },
                })))
            }
        }
    }

    /// Records the executor outcome and lifts or holds the run. The reserved request key is
    /// finalized here; the resolution notification goes out through the outbox.
    pub fn finish_approval_execution(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        outcome: ApprovalState,
        key: &IdempotencyKey,
        resolution_command_id: &str,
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
            // An unknown outcome puts the run on a reconciliation hold instead of resuming
            // it; trusted outcomes return the run to running.
            let resume = outcome != ApprovalState::NeedsReconciliation;
            events = Self::resolve_approval_tx(&tx, &mut approval, outcome, &mut run, now, resume)?;
            if outcome == ApprovalState::NeedsReconciliation && !run.state.is_terminal() {
                run.reconciliation_hold = true;
                run.hold_kind = Some("unknownOutcome".into());
                run.updated_at = now.to_owned();
                events.push(append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::Error {
                        code: "executionOutcomeUnknown".into(),
                        message: "the approved action finished with an unknown outcome; the run is on a reconciliation hold".into(),
                    },
                    now,
                )?);
                write_run_tx(&tx, &run)?;
            }
        }
        let summary = approval.summary();
        let response = serde_json::to_string(&StoredApprovalResponse::Summary(summary.clone()))
            .map_err(json_error)?;
        tx.execute(
            "UPDATE requests SET response_json = ?4
             WHERE user_id = ?1 AND scope = ?2 AND idempotency_key = ?3",
            params![user.0, scope, key.0, response],
        )
        .map_err(db)?;
        insert_outbox_tx(
            &tx,
            &approval.run_id,
            resolution_command_id,
            &OutboxPayload::ResolveApproval {
                approval: summary.clone(),
            },
            now,
        )?;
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
    /// `pending -> expired` at reopen). A reconciled execution holds the run, finalizes any
    /// reserved request key, and enqueues the resolution notification with a stable
    /// operation id; an expired pending approval returns the run to running and notifies
    /// the same way. Returns `None` when the approval moved on.
    pub fn recover_approval(
        &self,
        approval_id: &ApprovalId,
        from: ApprovalState,
        to: ApprovalState,
        now: &str,
    ) -> Result<Option<StoreMutation>, HarnessError> {
        let scope = format!("approval:{}", approval_id.0);
        let hold = to == ApprovalState::NeedsReconciliation;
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
        let resume = !hold;
        let mut events = Self::resolve_approval_tx(&tx, &mut approval, to, &mut run, now, resume)?;
        if hold && !run.state.is_terminal() {
            run.reconciliation_hold = true;
            run.hold_kind = Some("unknownOutcome".into());
            run.updated_at = now.to_owned();
            events.push(append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::Error {
                    code: "executionOutcomeUnknown".into(),
                    message: "the harness restarted while the approved action was executing; the run is on a reconciliation hold".into(),
                },
                now,
            )?);
        }
        if hold {
            let mut summary = approval.summary();
            summary.state = to;
            let response = serde_json::to_string(&StoredApprovalResponse::Summary(summary))
                .map_err(json_error)?;
            tx.execute(
                "UPDATE requests SET response_json = ?2
                 WHERE scope = ?1 AND response_json LIKE '%Reserved%'",
                params![scope, response],
            )
            .map_err(db)?;
        }
        let mut summary = approval.summary();
        summary.state = to;
        let resolution_command_id = command_id(
            "approval-resolution",
            &[run.user_id.0.as_str(), approval_id.0.as_str(), "recovery"],
        );
        insert_outbox_tx(
            &tx,
            &approval.run_id,
            &resolution_command_id,
            &OutboxPayload::ResolveApproval { approval: summary },
            now,
        )?;
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(Some(StoreMutation {
            run: run.summary(),
            events,
        }))
    }
}

impl Store {
    /// Rule 2 — records the backend turn for a turn row of this run and moves a queued
    /// run to running. The watermark always advances when the fence accepts. Unknown
    /// command ids, rejected/finished rows, bindings to an id another row already holds,
    /// and conflicting rebindings refuse, audit and hold; a repeat of the same binding is
    /// an accepted no-op.
    pub(crate) fn turn_started(
        &self,
        run_id: &RunId,
        source: &SourcePosition,
        message_command_id: &str,
        backend_turn_id: &str,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        // Terminal guard FIRST: a start for a sealed run is audited, never a run-log event.
        if run.state.is_terminal() {
            seal_fence_tx(
                &tx,
                &mut run,
                source,
                now,
                "sealedTurnStart",
                "staleTurnStart",
            )?;
            tx.commit().map_err(db)?;
            return Err(internal(
                "turn start for sealed run; the position was audited",
            ));
        }
        // Live runs: the source fence gates every projection and cursor write, and the
        // watermark always advances when it accepts.
        match check_source_tx(&tx, &mut run, Some(source), now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
        }
        // The turn row IS the admission (the initial from intake, follow-ups from their
        // message intents). Refuse anything the run cannot identify.
        let row: Option<(Option<String>, Option<String>, Option<i64>)> = tx
            .query_row(
                "SELECT outcome, backend_turn_id, start_seq FROM turns
                 WHERE run_id = ?1 AND message_command_id = ?2",
                params![run.run_id.0, message_command_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(db)?;
        let refused = |mut run: RunRow,
                       tx: Transaction<'_>,
                       code: &str,
                       message: String|
         -> Result<RunOutcome, HarnessError> {
            run.reconciliation_hold = true;
            run.hold_kind = Some(code.to_owned());
            run.updated_at = now.to_owned();
            let mut events = vec![append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::Error {
                    code: code.to_owned(),
                    message,
                },
                now,
            )?];
            if run.state == RunState::Running {
                run.state = RunState::NeedsReconciliation;
                events.push(append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::StateChanged {
                        from: RunState::Running,
                        to: RunState::NeedsReconciliation,
                    },
                    now,
                )?);
            }
            advance_source(&mut run, Some(source));
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            Ok(RunOutcome::Refused(StoreMutation {
                run: run.summary(),
                events,
            }))
        };
        let Some((outcome, bound, _start_seq)) = row else {
            return refused(
                run,
                tx,
                "unknownTurn",
                format!(
                    "turn start names command {message_command_id} which this run never admitted; the run is held"
                ),
            );
        };
        if outcome.is_some() {
            return refused(
                run,
                tx,
                "unknownTurn",
                format!(
                    "turn start names command {message_command_id} whose turn is already resolved; the run is held"
                ),
            );
        }
        match bound.as_deref() {
            // Already bound to the same id: an accepted no-op; the watermark advanced.
            Some(previous) if previous == backend_turn_id => {
                advance_source(&mut run, Some(source));
                write_run_tx(&tx, &run)?;
                tx.commit().map_err(db)?;
                Ok(RunOutcome::Applied(StoreMutation {
                    run: run.summary(),
                    events: Vec::new(),
                }))
            }
            // Bound to a DIFFERENT id: refuse, audit, hold.
            Some(previous) => refused(
                run,
                tx,
                "conflictingTurn",
                format!(
                    "command {message_command_id} already started as {previous}; refusing rebinding to {backend_turn_id}; the run is held"
                ),
            ),
            // Unbound: refuse when another row of this run already holds the id;
            // otherwise bind, set the start ordinal, and move a queued run to running.
            None => {
                let shared: bool = tx
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM turns
                         WHERE run_id = ?1 AND backend_turn_id = ?2)",
                        params![run.run_id.0, backend_turn_id],
                        |row| row.get(0),
                    )
                    .map_err(db)?;
                if shared {
                    return refused(
                        run,
                        tx,
                        "conflictingTurn",
                        format!(
                            "backend turn {backend_turn_id} already belongs to another command; the run is held"
                        ),
                    );
                }
                // The start ordinal and start time are allocated ONCE: binding a turn
                // that already started (its ordinal was recorded earlier) keeps them.
                tx.execute(
                    "UPDATE turns SET backend_turn_id = ?3,
                     started_at = COALESCE(started_at, ?4),
                     start_seq = COALESCE(
                         start_seq,
                         (SELECT COALESCE(MAX(start_seq), 0) + 1 FROM turns WHERE run_id = ?1)
                     )
                     WHERE run_id = ?1 AND message_command_id = ?2",
                    params![run.run_id.0, message_command_id, backend_turn_id, now],
                )
                .map_err(db)?;
                let mut events = Vec::new();
                if run.state == RunState::Queued && !run.reconciliation_hold {
                    run.state = RunState::Running;
                    run.updated_at = now.to_owned();
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::StateChanged {
                            from: RunState::Queued,
                            to: RunState::Running,
                        },
                        now,
                    )?);
                }
                advance_source(&mut run, Some(source));
                write_run_tx(&tx, &run)?;
                tx.commit().map_err(db)?;
                Ok(RunOutcome::Applied(StoreMutation {
                    run: run.summary(),
                    events,
                }))
            }
        }
    }

    /// The run's turn lineage, oldest first.
    pub fn turns(&self, run_id: &RunId) -> Result<Vec<TurnRecord>, HarnessError> {
        let conn = self.lock_conn();
        let mut statement = conn
            .prepare(
                "SELECT message_command_id, COALESCE(backend_turn_id, '') AS backend_turn_id, started_at, finished_at, outcome FROM turns
                 WHERE run_id = ?1 ORDER BY COALESCE(start_seq, rowid) ASC, message_command_id ASC",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![run_id.0], |row| {
                Ok(TurnRecord {
                    message_command_id: row.get(0)?,
                    backend_turn_id: row.get(1)?,
                    started_at: row.get(2)?,
                    finished_at: row.get(3)?,
                    outcome: row.get(4)?,
                })
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        Ok(rows)
    }

    /// Owner-scoped turn lineage for reads.
    pub fn turns_for_user(
        &self,
        user: &UserId,
        run_id: &RunId,
    ) -> Result<Option<Vec<TurnRecord>>, HarnessError> {
        let run = self.get_run(user, run_id)?;
        match run {
            None => Ok(None),
            Some(_) => Ok(Some(self.turns(run_id)?)),
        }
    }

    /// Adapter-requested reconciliation hold: blocks new effects (messages, approvals,
    /// dispatch delivery) while reads continue. Idempotent; audited once per request.
    pub(crate) fn hold_for_reconciliation(
        &self,
        run_id: &RunId,
        reason: &str,
        now: &str,
    ) -> Result<Option<StoreMutation>, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(None);
        };
        if run.state.is_terminal() {
            return Ok(None);
        }
        // Already held: return the existing summary with no second event and keep the
        // original reason and resume classification.
        if run.reconciliation_hold {
            return Ok(Some(StoreMutation {
                run: run.summary(),
                events: Vec::new(),
            }));
        }
        run.reconciliation_hold = true;
        run.hold_kind = Some("adapterRequest".into());
        run.updated_at = now.to_owned();
        let mut events = Vec::new();
        if run.state != RunState::NeedsReconciliation {
            let from = run.state;
            run.state = RunState::NeedsReconciliation;
            events.push(append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::Error {
                    code: "reconciliationHoldRequested".into(),
                    message: reason.to_owned(),
                },
                now,
            )?);
            events.push(append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::StateChanged {
                    from,
                    to: RunState::NeedsReconciliation,
                },
                now,
            )?);
        } else {
            events.push(append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::Error {
                    code: "reconciliationHoldRequested".into(),
                    message: reason.to_owned(),
                },
                now,
            )?);
        }
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(Some(StoreMutation {
            run: run.summary(),
            events,
        }))
    }

    /// The last recorded replacement content of each kind, for last-value-wins snapshot
    /// comparisons.
    fn last_content_tx(
        tx: &Transaction<'_>,
        run_id: &RunId,
    ) -> Result<SnapshotContent, HarnessError> {
        let mut statement = tx
            .prepare(
                "SELECT kind_json FROM events WHERE run_id = ?1
                 AND (kind_json LIKE '%agentMessage%' OR kind_json LIKE '%diffAvailable%'
                      OR kind_json LIKE '%testResult%')
                 ORDER BY sequence DESC",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![run_id.0], |row| row.get::<_, String>(0))
            .map_err(db)?;
        let mut agent = None;
        let mut diff = None;
        let mut tests = None;
        for row in rows {
            let kind_json: String = row.map_err(db)?;
            let kind: RunEventKind = match serde_json::from_str(&kind_json) {
                Ok(kind) => kind,
                Err(_) => continue,
            };
            match kind {
                RunEventKind::AgentMessage { text } if agent.is_none() => {
                    agent = Some(text);
                }
                RunEventKind::DiffAvailable { files } if diff.is_none() => {
                    diff = Some(files);
                }
                RunEventKind::TestResult {
                    passed,
                    failed,
                    summary,
                } if tests.is_none() => {
                    tests = Some((passed, failed, summary));
                }
                _ => {}
            }
            if agent.is_some() && diff.is_some() && tests.is_some() {
                break;
            }
        }
        Ok((agent, diff, tests))
    }

    /// Start-evidence reconciliation: a run that just became Running must have a started
    /// row. When no row carries a start ordinal (a snapshot-only start), the initial
    /// row receives the ordinal in the same transaction as the visible state.
    fn ensure_start_evidence_tx(tx: &Transaction<'_>, run_id: &RunId) -> Result<(), HarnessError> {
        let started_rows: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE run_id = ?1 AND start_seq IS NOT NULL",
                params![run_id.0],
                |row| row.get(0),
            )
            .map_err(db)?;
        if started_rows > 0 {
            return Ok(());
        }
        tx.execute(
            "UPDATE turns SET start_seq = (SELECT COALESCE(MAX(start_seq), 0) + 1 FROM turns WHERE run_id = ?1)
             WHERE run_id = ?1 AND start_seq IS NULL AND finish_seq IS NULL
               AND NOT EXISTS (
                 SELECT 1 FROM admitted_messages m
                 WHERE m.run_id = turns.run_id
                   AND m.message_command_id = turns.message_command_id
               )",
            params![run_id.0],
        )
        .map_err(db)?;
        Ok(())
    }

    /// Approvals are a seal barrier: any Pending or Executing approval of the run blocks
    /// normal terminal publication until it settles.
    fn approvals_blocking_tx(tx: &Transaction<'_>, run_id: &RunId) -> Result<bool, HarnessError> {
        tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM approvals
             WHERE run_id = ?1 AND (state = ?2 OR state = ?3))",
            params![
                run_id.0,
                encode_state(&ApprovalState::Pending)?,
                encode_state(&ApprovalState::Executing)?
            ],
            |row| row.get(0),
        )
        .map_err(db)
    }

    /// THE seal decision (rule 5), run after every finish or rejection: the run seals
    /// only when EVERY turn row has finish_seq set and the run is not held. The final
    /// state is the outcome of the non-rejected row with the highest finish_seq (a
    /// rejected row records a message T3 refused and never decides the outcome). A run
    /// with no derivable outcome fails closed onto the reconciliation hold.
    fn seal_if_resolved_tx(
        tx: &Transaction<'_>,
        run: &mut RunRow,
        events: &mut Vec<RunEvent>,
        now: &str,
    ) -> Result<bool, HarnessError> {
        if run.reconciliation_hold
            || !matches!(
                run.state,
                RunState::Queued | RunState::Running | RunState::AwaitingApproval
            )
        {
            return Ok(false);
        }
        // Approvals are a seal barrier everywhere: no terminal publication while an
        // approval of the run is pending or executing.
        if Self::approvals_blocking_tx(tx, &run.run_id)? {
            return Ok(false);
        }
        let unfinished_rows: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE run_id = ?1 AND finish_seq IS NULL",
                params![run.run_id.0],
                |row| row.get(0),
            )
            .map_err(db)?;
        if unfinished_rows != 0 {
            return Ok(false);
        }
        let last_outcome: Option<String> = tx
            .query_row(
                "SELECT outcome FROM turns
                 WHERE run_id = ?1 AND outcome != 'rejected'
                 ORDER BY finish_seq DESC LIMIT 1",
                params![run.run_id.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?
            .flatten();
        let to = match last_outcome.as_deref().and_then(TurnOutcome::from_stored) {
            Some(TurnOutcome::Succeeded) => RunState::Succeeded,
            Some(TurnOutcome::Failed) => RunState::Failed,
            _ => {
                // No non-rejected evidence: fail closed instead of defaulting.
                run.reconciliation_hold = true;
                run.hold_kind = Some("unverifiableOutcome".into());
                run.state = RunState::NeedsReconciliation;
                run.updated_at = now.to_owned();
                events.push(append_event_tx(
                    tx,
                    run,
                    &RunEventKind::Error {
                        code: "unverifiableOutcome".into(),
                        message: "the run has no derivable turn outcome; it is held instead of sealing with a default outcome".into(),
                    },
                    now,
                )?);
                events.push(append_event_tx(
                    tx,
                    run,
                    &RunEventKind::StateChanged {
                        from: RunState::Running,
                        to: RunState::NeedsReconciliation,
                    },
                    now,
                )?);
                return Ok(true);
            }
        };
        // The transition table requires walking through running: apply the intermediate
        // edges in order in this transaction (AwaitingApproval -> Running, Queued ->
        // Running), then the terminal edge stays last.
        while run.state != RunState::Running {
            let from = run.state;
            run.state = RunState::Running;
            run.updated_at = now.to_owned();
            events.push(append_event_tx(
                tx,
                run,
                &RunEventKind::StateChanged {
                    from,
                    to: RunState::Running,
                },
                now,
            )?);
        }
        run.state = to;
        run.updated_at = now.to_owned();
        events.push(append_event_tx(
            tx,
            run,
            &RunEventKind::StateChanged {
                from: RunState::Running,
                to,
            },
            now,
        )?);
        Ok(true)
    }

    /// Rule 3 — resolves the turn a DELTA completion finishes. With a backend id: the row
    /// bound to it (unknown: refused). Without one: the open STARTED row with the
    /// smallest start_seq (none open: refused). An already finished row is only accepted
    /// as a same-outcome confirmation (`Ok(None)` with `confirmed = true` semantics);
    /// a different outcome is an InvalidTransition with no write.
    fn resolve_finish_turn_tx(
        tx: &Transaction<'_>,
        run_id: &RunId,
        backend_turn_id: Option<&String>,
        outcome: &str,
    ) -> Result<Option<String>, HarnessError> {
        let Some(turn) = backend_turn_id else {
            // Unnamed: the open STARTED row with the smallest start_seq (none open is
            // refused, never a silent no-op). The resolver returns the row's command id —
            // the stable row key.
            let open: Option<String> = tx
                .query_row(
                    "SELECT message_command_id FROM turns
                     WHERE run_id = ?1 AND start_seq IS NOT NULL AND finish_seq IS NULL
                     ORDER BY start_seq ASC LIMIT 1",
                    params![run_id.0],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            return open.map(Some).ok_or(HarnessError::InvalidTransition {
                from: RunState::Running,
                to: RunState::Failed,
            });
        };
        let existing: Option<(Option<i64>, Option<String>, String)> = tx
            .query_row(
                "SELECT finish_seq, outcome, message_command_id FROM turns
                 WHERE run_id = ?1 AND backend_turn_id = ?2",
                params![run_id.0, turn],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(db)?;
        match existing {
            // Unknown backend id.
            None => Err(HarnessError::InvalidTransition {
                from: RunState::Running,
                to: RunState::Failed,
            }),
            // Open row: finish it.
            Some((None, _, command)) => Ok(Some(command)),
            // Already finished with the SAME outcome: a confirmation no-op.
            Some((_, Some(recorded), _))
                if TurnOutcome::from_stored(&recorded) == TurnOutcome::from_stored(outcome) =>
            {
                Ok(None)
            }
            // Already finished with a DIFFERENT outcome: refused, no write.
            Some(_) => Err(HarnessError::InvalidTransition {
                from: RunState::Running,
                to: RunState::Failed,
            }),
        }
    }

    /// The snapshot completion resolver: like `resolve_finish_turn_tx`, but a named turn
    /// that is ALREADY finished with the same outcome is an authoritative confirmation —
    /// its replacement content applies last-value-wins without finishing it again. A
    /// finished turn with a different outcome, or an unknown turn, is refused.
    fn resolve_snapshot_finish_tx(
        tx: &Transaction<'_>,
        run_id: &RunId,
        backend_turn_id: Option<&String>,
        outcome: &str,
    ) -> Result<Option<String>, HarnessError> {
        // Snapshots never finish unnamed: only a NAMED backend id resolves (rule 4).
        let Some(turn) = backend_turn_id else {
            return Ok(None);
        };
        let existing: Option<(Option<i64>, Option<String>, String)> = tx
            .query_row(
                "SELECT finish_seq, outcome, message_command_id FROM turns
                 WHERE run_id = ?1 AND backend_turn_id = ?2",
                params![run_id.0, turn],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(db)?;
        match existing {
            // Unknown backend id.
            None => Err(HarnessError::InvalidTransition {
                from: RunState::Running,
                to: RunState::Failed,
            }),
            // Open row: finish it.
            Some((None, _, command)) => Ok(Some(command)),
            // Already finished with the SAME outcome: a confirmation no-op.
            Some((_, Some(recorded), _))
                if TurnOutcome::from_stored(&recorded) == TurnOutcome::from_stored(outcome) =>
            {
                Ok(None)
            }
            // Different outcome: refused, no write.
            Some(_) => Err(HarnessError::InvalidTransition {
                from: RunState::Running,
                to: RunState::Failed,
            }),
        }
    }

    /// Marks one admitted turn finished. Sealing happens only when, after this completion,
    /// no admitted turn is unfinished. A run on a reconciliation hold records the outcome
    /// as the held outcome instead of sealing. Refuses: never-started runs, unknown turn
    /// ids, and ambiguous unnamed completions with multiple open turns.
    pub(crate) fn turn_finished(
        &self,
        run_id: &RunId,
        source: &SourcePosition,
        backend_turn_id: Option<String>,
        outcome: &str,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        // Late completions for a sealed run are quarantined by the sealed fence first.
        if run.state.is_terminal() {
            seal_fence_tx(
                &tx,
                &mut run,
                source,
                now,
                "lateCompletion",
                "staleCompletion",
            )?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: match outcome {
                    "failed" => RunState::Failed,
                    _ => RunState::Succeeded,
                },
            });
        }
        match check_source_tx(&tx, &mut run, Some(source), now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
        }
        // Finish evidence is accepted in every live state, including
        // AwaitingApproval: the receipt records the turn's finish and consumes the
        // source position; the approval barrier keeps the run from publishing a
        // terminal state until the approval settles.
        if !matches!(
            run.state,
            RunState::Running | RunState::NeedsReconciliation | RunState::AwaitingApproval
        ) {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: match outcome {
                    "failed" => RunState::Failed,
                    _ => RunState::Succeeded,
                },
            });
        }
        // Resolve exactly one turn to finish. A run with NO turn evidence at all (a
        // migrated pre-tracking row) fails closed onto the reconciliation hold instead
        // of sealing or erroring without a trace.
        let turn_rows: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE run_id = ?1",
                params![run_id.0],
                |row| row.get(0),
            )
            .map_err(db)?;
        let finish_target = if backend_turn_id.is_none() && turn_rows == 0 {
            run.reconciliation_hold = true;
            run.hold_kind = Some("unverifiableOutcome".into());
            run.state = RunState::NeedsReconciliation;
            run.updated_at = now.to_owned();
            let mut _events = vec![append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::Error {
                    code: "unverifiableOutcome".into(),
                    message: "the run has no recorded turn evidence; it is held instead of sealing with a default outcome".into(),
                },
                now,
            )?];
            _events.push(append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::StateChanged {
                    from: RunState::Running,
                    to: RunState::NeedsReconciliation,
                },
                now,
            )?);
            advance_source(&mut run, Some(source));
            write_run_tx(&tx, &run)?;
            tx.commit().map_err(db)?;
            return Err(internal(
                "completion for a run without turn evidence; the run is held",
            ));
        } else {
            Self::resolve_finish_turn_tx(&tx, run_id, backend_turn_id.as_ref(), outcome)?
        };
        if let Some(turn) = &finish_target {
            tx.execute(
                "UPDATE turns SET finished_at = ?3, outcome = ?4,
                 finish_seq = (SELECT COALESCE(MAX(finish_seq), 0) + 1 FROM turns WHERE run_id = ?1)
                 WHERE run_id = ?1 AND message_command_id = ?2 AND finish_seq IS NULL",
                params![run_id.0, turn, now, outcome],
            )
            .map_err(db)?;
        }
        let mut events = Vec::new();
        run.updated_at = now.to_owned();
        // The hold is authoritative: a held run's finishes are recorded on the turn rows
        // and the lift recomputes from them. Otherwise the shared seal decision applies
        // the outcome of the last finished turn.
        if !run.reconciliation_hold {
            Self::seal_if_resolved_tx(&tx, &mut run, &mut events, now)?;
        }
        advance_source(&mut run, Some(source));
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
    }

    /// Failed variant: the failure diagnostic precedes the terminal state change when the
    /// run seals; a held run records the outcome without leaving the hold.
    pub(crate) fn turn_finished_with_error(
        &self,
        run_id: &RunId,
        source: &SourcePosition,
        backend_turn_id: Option<String>,
        error: RunEventKind,
        outcome: &str,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        // Late completions for a sealed run are quarantined by the sealed fence first.
        if run.state.is_terminal() {
            seal_fence_tx(
                &tx,
                &mut run,
                source,
                now,
                "lateCompletion",
                "staleCompletion",
            )?;
            tx.commit().map_err(db)?;
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: RunState::Failed,
            });
        }
        match check_source_tx(&tx, &mut run, Some(source), now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
        }
        // Failed finish evidence is accepted in every live state, including
        // AwaitingApproval (same rule as success).
        if !matches!(
            run.state,
            RunState::Running | RunState::NeedsReconciliation | RunState::AwaitingApproval
        ) {
            return Err(HarnessError::InvalidTransition {
                from: run.state,
                to: RunState::Failed,
            });
        }
        let finish_target =
            Self::resolve_finish_turn_tx(&tx, run_id, backend_turn_id.as_ref(), outcome)?;
        if let Some(turn) = &finish_target {
            tx.execute(
                "UPDATE turns SET finished_at = ?3, outcome = ?4,
                 finish_seq = (SELECT COALESCE(MAX(finish_seq), 0) + 1 FROM turns WHERE run_id = ?1)
                 WHERE run_id = ?1 AND message_command_id = ?2 AND finish_seq IS NULL",
                params![run_id.0, turn, now, outcome],
            )
            .map_err(db)?;
        }
        let mut events = Vec::new();
        run.updated_at = now.to_owned();
        // The hold is authoritative: a held run's failure is recorded on the turn row and
        // the diagnostic event, and the lift recomputes from them. A failed non-final
        // turn records its diagnostic once, at the moment the turn fails; the shared
        // seal decision runs either way.
        if run.reconciliation_hold {
            events.push(append_event_tx(&tx, &mut run, &error, now)?);
        } else {
            events.push(append_event_tx(&tx, &mut run, &error, now)?);
            Self::seal_if_resolved_tx(&tx, &mut run, &mut events, now)?;
        }
        advance_source(&mut run, Some(source));
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
    }

    /// Applies a thread snapshot atomically: watermark dedupe, queued -> running -> terminal
    /// edges in order with their events, replacement content recorded before the terminal
    /// event, rolled back mapped to a held reconciliation state (never a false terminal),
    /// and terminal runs left untouched by stale snapshots.
    pub(crate) fn apply_snapshot(
        &self,
        run_id: &RunId,
        source: &crate::orchestrator::SourcePosition,
        snapshot: &OrchestratorSnapshot,
        now: &str,
    ) -> Result<RunOutcome, HarnessError> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction().map_err(db)?;
        let Some(mut run) = read_run_tx(&tx, run_id)? else {
            return Ok(RunOutcome::Missing);
        };
        // Source fence FIRST for sealed runs: thread, instance and strictly increasing
        // sequence. Invalid identities are quarantined in an idempotent audit (one row per
        // source position) without adopting a watermark or touching the sealed history;
        // only a genuinely newer pinned source advances the cursor.
        if run.state.is_terminal() {
            let newer_kind = format!("sealed{:?}", snapshot.state);
            seal_fence_tx(&tx, &mut run, source, now, &newer_kind, "staleSnapshot")?;
            tx.commit().map_err(db)?;
            return Ok(RunOutcome::Applied(StoreMutation {
                run: run.summary(),
                events: Vec::new(),
            }));
        }
        // Live runs: the source fence gates every projection and cursor write.
        match check_source_tx(&tx, &mut run, Some(source), now)? {
            SourceCheck::Duplicate => return Ok(RunOutcome::Duplicate),
            SourceCheck::ForeignInstance(mutation) => {
                tx.commit().map_err(db)?;
                // The hold mutation the fence committed is broadcast once by the caller.
                return Ok(RunOutcome::Refused(mutation));
            }
            SourceCheck::NotDuplicate => {}
        }
        // Backend projection stays separate from local hold and approval state: a backend
        // Running never flips a held or approval-pending run; Completed/Failed outcomes
        // for held runs are recorded on the turn rows and the run stays held.
        // Approvals are a seal barrier: Pending AND Executing both block normal
        // terminal publication.
        let pending_approval: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM approvals
                 WHERE run_id = ?1 AND (state = ?2 OR state = ?3))",
                params![
                    run.run_id.0,
                    encode_state(&ApprovalState::Pending)?,
                    encode_state(&ApprovalState::Executing)?
                ],
                |row| row.get(0),
            )
            .map_err(db)?;
        let run_held = run.reconciliation_hold;
        let blocked_from_flipping = run_held || pending_approval;
        let mut events = Vec::new();
        run.updated_at = now.to_owned();
        let edge = |run: &mut RunRow,
                    from: RunState,
                    to: RunState,
                    events: &mut Vec<RunEvent>|
         -> Result<(), HarnessError> {
            run.state = to;
            run.updated_at = now.to_owned();
            let event = append_event_tx(&tx, run, &RunEventKind::StateChanged { from, to }, now)?;
            events.push(event);
            Ok(())
        };
        // Replacement content first so the terminal event stays last. Content is
        // last-value-wins: identical content at a higher position adds nothing.
        let (last_agent, last_diff, last_tests) = Self::last_content_tx(&tx, run_id)?;
        if let Some(text) = &snapshot.agent_message
            && last_agent.as_deref() != Some(text.as_str())
        {
            events.push(append_event_tx(
                &tx,
                &mut run,
                &RunEventKind::AgentMessage { text: text.clone() },
                now,
            )?);
        }
        if let Some(files) = &snapshot.diff {
            // An explicit diff (including an empty one) replaces the previous one; an
            // identical replacement adds nothing.
            if last_diff.as_deref() != Some(files.as_slice()) {
                events.push(append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::DiffAvailable {
                        files: files.clone(),
                    },
                    now,
                )?);
            }
        }
        if let Some((passed, failed, summary)) = &snapshot.test_result {
            let current = (passed.to_owned(), failed.to_owned(), summary.to_owned());
            if last_tests.as_ref() != Some(&current) {
                events.push(append_event_tx(
                    &tx,
                    &mut run,
                    &RunEventKind::TestResult {
                        passed: current.0,
                        failed: current.1,
                        summary: current.2,
                    },
                    now,
                )?);
            }
        }
        // Edge chain: queued -> running -> terminal (or the rolled-back hold).
        match snapshot.state {
            OrchestratorSnapshotState::Running => match run.state {
                RunState::Accepted => {
                    if !blocked_from_flipping {
                        edge(&mut run, RunState::Accepted, RunState::Queued, &mut events)?;
                        edge(&mut run, RunState::Queued, RunState::Running, &mut events)?;
                        // A snapshot-only start still records start evidence.
                        Self::ensure_start_evidence_tx(&tx, run_id)?;
                    }
                }
                RunState::Queued => {
                    if !blocked_from_flipping {
                        edge(&mut run, RunState::Queued, RunState::Running, &mut events)?;
                        Self::ensure_start_evidence_tx(&tx, run_id)?;
                    }
                }
                RunState::Running => {}
                // Backend Running never flips a held or approval-pending run.
                _ => {}
            },
            OrchestratorSnapshotState::Completed => match run.state {
                RunState::Succeeded => {}
                RunState::Accepted
                | RunState::Queued
                | RunState::Running
                | RunState::AwaitingApproval
                | RunState::NeedsReconciliation => {
                    // Snapshots finish a turn ONLY when they name its backend id; an
                    // unnamed snapshot replaces content last-value-wins and never
                    // consumes a turn. A named same-outcome confirmation is a no-op on
                    // the turn.
                    if snapshot.backend_turn_id.is_some() {
                        let finish_target = Self::resolve_snapshot_finish_tx(
                            &tx,
                            run_id,
                            snapshot.backend_turn_id.as_ref(),
                            "succeeded",
                        )?;
                        if let Some(turn) = &finish_target {
                            tx.execute(
                                "UPDATE turns SET finished_at = ?3, outcome = 'succeeded',
                                 finish_seq = (SELECT COALESCE(MAX(finish_seq), 0) + 1 FROM turns WHERE run_id = ?1)
                                 WHERE run_id = ?1 AND message_command_id = ?2 AND finish_seq IS NULL",
                                params![run.run_id.0, turn, now],
                            )
                            .map_err(db)?;
                        }
                        if !(blocked_from_flipping || run_held) {
                            if run.state == RunState::Accepted {
                                edge(&mut run, RunState::Accepted, RunState::Queued, &mut events)?;
                            }
                            if run.state == RunState::Queued
                                || run.state == RunState::AwaitingApproval
                            {
                                let from = run.state;
                                edge(&mut run, from, RunState::Running, &mut events)?;
                                Self::ensure_start_evidence_tx(&tx, run_id)?;
                            }
                            // Shared seal decision: the hold is authoritative and the
                            // last finished turn decides the final state.
                            Self::seal_if_resolved_tx(&tx, &mut run, &mut events, now)?;
                        }
                    }
                }
                _ => {
                    return Err(HarnessError::InvalidTransition {
                        from: run.state,
                        to: RunState::Succeeded,
                    });
                }
            },
            OrchestratorSnapshotState::Failed => match run.state {
                RunState::Failed => {}
                RunState::Accepted
                | RunState::Queued
                | RunState::Running
                | RunState::AwaitingApproval
                | RunState::NeedsReconciliation => {
                    let failure = snapshot.failure.clone().unwrap_or_else(|| {
                        (
                            "snapshotFailed".into(),
                            "the snapshot reported a failure".into(),
                        )
                    });
                    // Snapshots finish a turn ONLY when they name its backend id; an
                    // unnamed snapshot replaces content and never consumes a turn. A
                    // named same-outcome confirmation is a no-op on the turn and must not
                    // re-record an identical diagnostic.
                    if snapshot.backend_turn_id.is_some() {
                        let finish_target = Self::resolve_snapshot_finish_tx(
                            &tx,
                            run_id,
                            snapshot.backend_turn_id.as_ref(),
                            "failed",
                        )?;
                        let confirm = finish_target.is_none();
                        let replace_failure = !confirm || {
                            let last_error: Option<String> = tx
                                .query_row(
                                    "SELECT kind_json FROM events WHERE run_id = ?1
                                     AND kind_json LIKE '%Error%'
                                     ORDER BY sequence DESC LIMIT 1",
                                    params![run.run_id.0],
                                    |row| row.get(0),
                                )
                                .optional()
                                .map_err(db)?
                                .flatten();
                            match last_error
                                .map(|json| serde_json::from_str::<RunEventKind>(&json).ok())
                            {
                                Some(Some(RunEventKind::Error { code, message })) => {
                                    code != failure.0 || message != failure.1
                                }
                                _ => true,
                            }
                        };
                        if replace_failure {
                            events.push(append_event_tx(
                                &tx,
                                &mut run,
                                &RunEventKind::Error {
                                    code: failure.0,
                                    message: failure.1,
                                },
                                now,
                            )?);
                        }
                        if let Some(turn) = &finish_target {
                            tx.execute(
                                "UPDATE turns SET finished_at = ?3, outcome = 'failed',
                                 finish_seq = (SELECT COALESCE(MAX(finish_seq), 0) + 1 FROM turns WHERE run_id = ?1)
                                 WHERE run_id = ?1 AND message_command_id = ?2 AND finish_seq IS NULL",
                                params![run.run_id.0, turn, now],
                            )
                            .map_err(db)?;
                        }
                        if !(blocked_from_flipping || run_held) {
                            if run.state == RunState::Accepted {
                                edge(&mut run, RunState::Accepted, RunState::Queued, &mut events)?;
                            }
                            if run.state == RunState::Queued
                                || run.state == RunState::AwaitingApproval
                            {
                                let from = run.state;
                                edge(&mut run, from, RunState::Running, &mut events)?;
                                Self::ensure_start_evidence_tx(&tx, run_id)?;
                            }
                            // Shared seal decision: the hold is authoritative and the
                            // last finished turn decides the final state.
                            Self::seal_if_resolved_tx(&tx, &mut run, &mut events, now)?;
                        }
                    }
                }
                _ => {
                    return Err(HarnessError::InvalidTransition {
                        from: run.state,
                        to: RunState::Failed,
                    });
                }
            },
            OrchestratorSnapshotState::Stopped => match run.state {
                RunState::Stopped => {}
                RunState::Queued
                | RunState::Running
                | RunState::AwaitingApproval
                | RunState::NeedsReconciliation => {
                    let from = run.state;
                    edge(&mut run, from, RunState::Stopped, &mut events)?;
                    // A confirmed stop retires any live hold with the seal.
                    run.reconciliation_hold = false;
                    run.hold_kind = None;
                }
                other => {
                    return Err(HarnessError::InvalidTransition {
                        from: other,
                        to: RunState::Stopped,
                    });
                }
            },
            OrchestratorSnapshotState::RolledBack => match run.state {
                RunState::NeedsReconciliation => {
                    run.reconciliation_hold = true;
                    run.hold_kind = Some("rolledBack".into());
                }
                RunState::Accepted
                | RunState::Queued
                | RunState::Running
                | RunState::AwaitingApproval => {
                    // Walk to running first so the reconciliation edge is legal; each walk
                    // step is an explicit event appended in order. Held runs stay held.
                    let mut from = run.state;
                    if !run_held && from == RunState::Accepted {
                        let accepted_event = append_event_tx(
                            &tx,
                            &mut run,
                            &RunEventKind::StateChanged {
                                from: RunState::Accepted,
                                to: RunState::Queued,
                            },
                            now,
                        )?;
                        events.push(accepted_event);
                        from = RunState::Queued;
                    }
                    if !run_held && (from == RunState::Queued || from == RunState::AwaitingApproval)
                    {
                        let running_event = append_event_tx(
                            &tx,
                            &mut run,
                            &RunEventKind::StateChanged {
                                from,
                                to: RunState::Running,
                            },
                            now,
                        )?;
                        events.push(running_event);
                    }
                    let failure = snapshot.failure.clone().unwrap_or_else(|| {
                        (
                            "rolledBack".into(),
                            "the backend rolled the turn back".into(),
                        )
                    });
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::Error {
                            code: failure.0,
                            message: failure.1,
                        },
                        now,
                    )?);
                    run.reconciliation_hold = true;
                    run.hold_kind = Some("rolledBack".into());
                    run.state = RunState::NeedsReconciliation;
                    run.updated_at = now.to_owned();
                    events.push(append_event_tx(
                        &tx,
                        &mut run,
                        &RunEventKind::StateChanged {
                            from: RunState::Running,
                            to: RunState::NeedsReconciliation,
                        },
                        now,
                    )?);
                }
                _ => {
                    // A sealed terminal run is never rewritten by a rolled-back snapshot.
                    advance_source(&mut run, Some(source));
                    write_run_tx(&tx, &run)?;
                    tx.commit().map_err(db)?;
                    return Ok(RunOutcome::Applied(StoreMutation {
                        run: run.summary(),
                        events: Vec::new(),
                    }));
                }
            },
        }
        advance_source(&mut run, Some(source));
        write_run_tx(&tx, &run)?;
        tx.commit().map_err(db)?;
        Ok(RunOutcome::Applied(StoreMutation {
            run: run.summary(),
            events,
        }))
    }
}

#[cfg(test)]
mod outbox_identity_tests {
    use super::*;

    fn test_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("test.db")).unwrap();
        (dir, store)
    }

    fn create_one(store: &Store, key: &str, text: &str) -> RunId {
        let run_id = RunId(uuid::Uuid::new_v4().to_string());
        let now = "2026-11-27T00:00:00Z";
        let outcome = store
            .create_run(NewRun {
                user: &UserId("unit-user".into()),
                project_id: &ProjectId("unit-project".into()),
                repo_path: "/tmp/unit",
                base_ref: None,
                text,
                key: &IdempotencyKey(key.into()),
                body_hash: "hash",
                run_id: &run_id,
                t3_command_id: "unit-dispatch-command",
                dispatch_command_id: "unit-dispatch-command",
                now,
            })
            .unwrap();
        let CreateRunOutcome::Created(_) = outcome else {
            panic!("expected a fresh run");
        };
        run_id
    }

    #[test]
    fn intent_ids_are_never_reused_and_stale_completions_are_noops() {
        let (_dir, store) = test_store();
        let run_id = create_one(&store, "key-1", "first");
        let (_, now) = ("", "2026-11-27T00:00:01Z");
        let intent = &store.next_outbox_intents(now).unwrap()[0];
        assert_eq!(intent.command_id, "unit-dispatch-command");
        let first_id = intent.intent_id.clone();
        // Delivering claims with a fencing token and removes it; the queue is empty.
        let token = store
            .claim_outbox_intent(&intent.intent_id, now, "2026-11-27T00:00:02Z")
            .unwrap()
            .expect("the fresh intent is claimable");
        store
            .complete_outbox(
                intent,
                &token,
                OutboxCompletion::DispatchReceipt {
                    thread_id: ThreadId("t1".into()),
                },
                now,
            )
            .unwrap();
        assert!(store.next_outbox_intents(now).unwrap().is_empty());
        // Two passes run while the daemon stops. The one that comes second finds nothing to do.
        let late = store.claim_outbox_intent(&intent.intent_id, now, "2026-11-27T00:00:02Z");
        assert_eq!(late.unwrap(), None);
        // A second intent reuses the sequence position but not the identity.
        let message_command = command_id("message", &["unit-user", &run_id.0, "key-2"]);
        let MessageOutcome::Appended(_) = store
            .record_message(MessageRequest {
                user: &UserId("unit-user".into()),
                run_id: &run_id,
                key: &IdempotencyKey("key-2".into()),
                body_hash: "hash2",
                command_id: &message_command,
                text: "second",
                now,
            })
            .unwrap()
        else {
            panic!("expected the message to append");
        };
        let intents = store.next_outbox_intents(now).unwrap();
        assert_eq!(intents.len(), 1);
        assert_ne!(intents[0].intent_id, first_id);
        // A late duplicate completion for the FIRST intent (its stale token) must not delete
        // the new one.
        let stale = OutboxIntent {
            intent_id: first_id.clone(),
            run_id: run_id.clone(),
            command_id: "unit-dispatch-command".into(),
            payload: intents[0].payload.clone(),
        };
        store
            .complete_outbox(
                &stale,
                &token,
                OutboxCompletion::DispatchReceipt {
                    thread_id: ThreadId("t1".into()),
                },
                now,
            )
            .unwrap();
        assert_eq!(store.next_outbox_intents(now).unwrap().len(), 1);
        // Completing the actual claimed intent works.
        let live_token = store
            .claim_outbox_intent(&intents[0].intent_id, now, "2026-11-27T00:00:02Z")
            .unwrap()
            .expect("the message intent is claimable");
        store
            .complete_outbox(&intents[0], &live_token, OutboxCompletion::Receipt, now)
            .unwrap();
        assert!(store.next_outbox_intents(now).unwrap().is_empty());
    }

    #[test]
    fn fenced_claims_ignore_stale_holders() {
        let (_dir, store) = test_store();
        let _run_id = create_one(&store, "key-fence", "fenced work");
        let now = "2026-11-27T00:00:01Z";
        let intent_id = store.next_outbox_intents(now).unwrap()[0].intent_id.clone();
        // Each claim takes its own lease and fencing token.
        let token_a = store
            .claim_outbox_intent(&intent_id, now, "2026-11-27T01:00:00Z")
            .unwrap()
            .expect("the fresh intent is claimable");
        // The lease lapses; a second drainer claims with a new token.
        let token_b = store
            .claim_outbox_intent(&intent_id, "2026-11-27T01:30:00Z", "2026-11-27T01:15:00Z")
            .unwrap()
            .expect("an expired lease is reclaimable");
        assert_ne!(token_a, token_b);
        let intent = &store.next_outbox_intents("2026-11-27T01:30:00Z").unwrap()[0];
        // The stale holder's completion is fenced out entirely: no outcome, no delete.
        let stale = OutboxIntent {
            intent_id: intent.intent_id.clone(),
            run_id: intent.run_id.clone(),
            command_id: intent.command_id.clone(),
            payload: intent.payload.clone(),
        };
        let mutation = store
            .complete_outbox(&stale, &token_a, OutboxCompletion::Receipt, now)
            .unwrap();
        assert!(mutation.events.is_empty());
        assert_eq!(store.next_outbox_intents(now).unwrap().len(), 1);
        // The current holder's completion applies.
        store
            .complete_outbox(
                &stale,
                &token_b,
                OutboxCompletion::DispatchReceipt {
                    thread_id: ThreadId("fenced".into()),
                },
                now,
            )
            .unwrap();
        assert!(store.next_outbox_intents(now).unwrap().is_empty());
    }
}
