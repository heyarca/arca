//! Canonical owner-bound briefing store: `briefings.sqlite3` in the private desktop
//! profile. One connection owned by this module; every read and write goes through it.
//! Holds product settings with their revision and audit trail, job reservations with
//! durable attempt counters, committed briefing messages, and the promise+due dedup
//! ledger that survives history clears. Message publication and the job's delivered
//! state commit in one transaction that re-checks settings revision, consent and quiet
//! hours immediately before the insert.

use super::BriefingSettings;
use super::schedule;
use rusqlite::Connection;

/// Maximum model calls per automatic slot, including the single validation retry.
pub(super) const MAX_MODEL_CALLS: i64 = 2;
/// Bounded collection/provider retries per slot before it suppresses.
pub(super) const MAX_COLLECT_ATTEMPTS: i64 = 3;
/// Space between consecutive attempts of one job.
pub(super) const RETRY_DELAY_MS: i64 = 60_000;
/// Newest runs and audit rows the state endpoint returns.
pub(super) const RECENT_LIMIT: i64 = 20;
const AUDIT_LIMIT: i64 = 50;
const MESSAGE_LIMIT: i64 = 200;

#[derive(Debug)]
pub(crate) struct StoreError(pub(crate) &'static str);

type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug)]
pub(super) enum SettingsWriteError {
    /// Another write moved the settings revision first; the caller retries with a
    /// fresh read.
    Conflict,
    /// The proposed settings document violates the validation rules.
    Invalid(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunKind {
    Morning,
    Deadline,
    Manual,
}

impl RunKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Morning => "morning",
            Self::Deadline => "deadline",
            Self::Manual => "manual",
        }
    }
    fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "morning" => Self::Morning,
            "deadline" => Self::Deadline,
            "manual" => Self::Manual,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunStatus {
    Queued,
    Collecting,
    Generating,
    Delivered,
    Suppressed,
    Failed,
}

impl RunStatus {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Collecting => "collecting",
            Self::Generating => "generating",
            Self::Delivered => "delivered",
            Self::Suppressed => "suppressed",
            Self::Failed => "failed",
        }
    }
    fn from_db(value: &str) -> Option<Self> {
        Some(match value {
            "queued" => Self::Queued,
            "collecting" => Self::Collecting,
            "generating" => Self::Generating,
            "delivered" => Self::Delivered,
            "suppressed" => Self::Suppressed,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct JobRow {
    pub(super) id: String,
    pub(super) slot: Option<String>,
    pub(super) command_id: Option<String>,
    pub(super) kind: RunKind,
    pub(super) status: RunStatus,
    pub(super) reason: Option<String>,
    pub(super) attempts: i64,
    pub(super) collect_attempts: i64,
    pub(super) settings_revision: i64,
    pub(super) message_id: Option<String>,
    pub(super) delivered_at: Option<i64>,
    pub(super) created_at: i64,
    pub(super) updated_at: i64,
}

#[derive(Debug, Clone)]
pub(super) struct MessageRow {
    pub(super) id: String,
    pub(super) kind: RunKind,
    pub(super) markdown: String,
    pub(super) meta_json: String,
    pub(super) created_at: i64,
}

#[derive(Debug, Clone)]
pub(super) struct AuditRow {
    pub(super) at: i64,
    pub(super) revision: i64,
    pub(super) fields: Vec<String>,
}

pub(super) struct JobInsert<'a> {
    pub(super) id: &'a str,
    pub(super) slot: Option<&'a str>,
    pub(super) command_id: Option<&'a str>,
    pub(super) kind: RunKind,
    pub(super) settings_revision: i64,
    pub(super) scheduled_for: i64,
    pub(super) now: i64,
}

/// Outcome of the publication transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PublishOutcome {
    Delivered,
    /// The settings revision moved under the prepared work.
    SettingsChanged,
    /// Briefings are disabled or unconsented in the current settings.
    Disabled,
    /// The local clock is inside quiet hours; the job stays queued for after quiet.
    Quiet,
    /// An actionable local record changed while the model ran; the job recollects.
    Stale,
}

#[derive(Debug, Default)]
pub(super) struct PublishApproval {
    pub(super) dedup: Vec<(String, String)>,
    /// Content fingerprints of the items this delivery actually presented;
    /// recorded atomically so unchanged recommendations are not re-delivered.
    pub(super) content: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PublishAbort {
    Stale,
}

pub(crate) struct Store {
    conn: Connection,
}

impl Store {
    pub(super) fn open(path: &std::path::Path) -> StoreResult<Self> {
        let conn = Connection::open(path).map_err(|_| StoreError("cannot open briefings store"))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| StoreError("cannot open briefings store"))?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(|_| StoreError("cannot open briefings store"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS briefing_settings (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                revision INTEGER NOT NULL,
                json TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS briefing_jobs (
                id TEXT PRIMARY KEY,
                slot TEXT UNIQUE,
                command_id TEXT UNIQUE,
                kind TEXT NOT NULL CHECK (kind IN ('morning','deadline','manual')),
                status TEXT NOT NULL CHECK (status IN ('queued','collecting','generating','delivered','suppressed','failed')),
                reason TEXT,
                attempts INTEGER NOT NULL DEFAULT 0,
                collect_attempts INTEGER NOT NULL DEFAULT 0,
                settings_revision INTEGER NOT NULL,
                scheduled_for INTEGER NOT NULL,
                message_id TEXT,
                delivered_at INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS briefing_messages (
                id TEXT PRIMARY KEY,
                job_id TEXT NOT NULL UNIQUE,
                slot TEXT UNIQUE,
                kind TEXT NOT NULL CHECK (kind IN ('morning','deadline','manual')),
                markdown TEXT NOT NULL,
                meta_json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS briefing_audit (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                at INTEGER NOT NULL,
                revision INTEGER NOT NULL,
                fields TEXT NOT NULL
            ) STRICT;
            CREATE TABLE IF NOT EXISTS briefing_dedup (
                promise_id TEXT NOT NULL,
                due_revision TEXT NOT NULL,
                slot TEXT NOT NULL,
                recorded_at INTEGER NOT NULL,
                PRIMARY KEY (promise_id, due_revision)
            ) STRICT;
            CREATE TABLE IF NOT EXISTS briefing_content (
                fingerprint TEXT PRIMARY KEY,
                slot TEXT NOT NULL,
                recorded_at INTEGER NOT NULL
            ) STRICT;",
        )
        .map_err(|_| StoreError("cannot create briefings store"))?;
        Ok(Self { conn })
    }

    fn job_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<JobRow> {
        let kind: String = row.get("kind")?;
        let status: String = row.get("status")?;
        Ok(JobRow {
            id: row.get("id")?,
            slot: row.get("slot")?,
            command_id: row.get("command_id")?,
            kind: RunKind::from_db(&kind).unwrap_or(RunKind::Morning),
            status: RunStatus::from_db(&status).unwrap_or(RunStatus::Failed),
            reason: row.get("reason")?,
            attempts: row.get("attempts")?,
            collect_attempts: row.get("collect_attempts")?,
            settings_revision: row.get("settings_revision")?,
            message_id: row.get("message_id")?,
            delivered_at: row.get("delivered_at")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    const JOB_COLUMNS: &'static str = "id, slot, command_id, kind, status, reason, attempts, collect_attempts, settings_revision, message_id, delivered_at, created_at, updated_at";

    /// Settings with their revision. A missing row reads as the product defaults at
    /// revision 0; a malformed document is repaired to the defaults in place and the
    /// repair is audited so a corrupt store cannot silently change product behavior.
    pub(super) fn read_settings(&mut self, now: i64) -> StoreResult<(i64, BriefingSettings)> {
        let row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT revision, json FROM briefing_settings WHERE singleton = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| StoreError("cannot read briefing settings"))?;
        let Some((revision, raw)) = row else {
            return Ok((0, BriefingSettings::default()));
        };
        match serde_json::from_str::<BriefingSettings>(&raw) {
            Ok(settings) => Ok((revision, settings)),
            Err(_) => {
                let defaults = BriefingSettings::default();
                let json = serde_json::to_string(&defaults)
                    .map_err(|_| StoreError("cannot encode briefing settings"))?;
                self.conn
                    .execute(
                        "UPDATE briefing_settings SET json = ?1, updated_at = ?2 WHERE singleton = 1",
                        rusqlite::params![json, now],
                    )
                    .map_err(|_| StoreError("cannot repair briefing settings"))?;
                self.append_audit(now, revision, &["repaired".into()])?;
                Ok((revision, defaults))
            }
        }
    }

    fn append_audit(&mut self, at: i64, revision: i64, fields: &[String]) -> StoreResult<()> {
        let fields =
            serde_json::to_string(fields).map_err(|_| StoreError("cannot encode audit"))?;
        self.conn
            .execute(
                "INSERT INTO briefing_audit (at, revision, fields) VALUES (?1, ?2, ?3)",
                rusqlite::params![at, revision, fields],
            )
            .map(|_| ())
            .map_err(|_| StoreError("cannot write briefing audit"))
    }

    /// Validate, bump the revision and audit the changed field names in one
    /// transaction. A revision mismatch or invalid document writes nothing.
    pub(super) fn write_settings(
        &mut self,
        expected_revision: i64,
        settings: &BriefingSettings,
        now: i64,
    ) -> Result<(i64, Vec<String>), SettingsWriteError> {
        validate_settings(settings).map_err(SettingsWriteError::Invalid)?;
        let next = serde_json::to_string(settings)
            .map_err(|_| SettingsWriteError::Invalid("settings could not be encoded"))?;
        let tx = self
            .conn
            .transaction()
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        let current: Option<(i64, String)> = tx
            .query_row(
                "SELECT revision, json FROM briefing_settings WHERE singleton = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        let (revision, previous) = match current {
            Some((revision, previous)) => (revision, Some(previous)),
            None => (0, None),
        };
        if revision != expected_revision {
            return Err(SettingsWriteError::Conflict);
        }
        let previous: BriefingSettings = previous
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let changed = changed_fields(&previous, settings);
        let revision = revision + 1;
        tx.execute(
            "INSERT INTO briefing_settings (singleton, revision, json, updated_at) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(singleton) DO UPDATE SET revision = ?1, json = ?2, updated_at = ?3",
            rusqlite::params![revision, next, now],
        )
        .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        let mut audit = tx
            .prepare("INSERT INTO briefing_audit (at, revision, fields) VALUES (?1, ?2, ?3)")
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        let fields = serde_json::to_string(&changed)
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        audit
            .execute(rusqlite::params![now, revision, fields])
            .map(|_| ())
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        drop(audit);
        tx.commit()
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        Ok((revision, changed))
    }

    /// Hide every published briefing body. Job slots, the dedup ledger and the audit
    /// trail survive so clearing cannot replay old briefs.
    pub(super) fn clear_history(
        &mut self,
        expected_revision: i64,
        now: i64,
    ) -> Result<(), SettingsWriteError> {
        let tx = self
            .conn
            .transaction()
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        let revision: i64 = tx
            .query_row(
                "SELECT COALESCE((SELECT revision FROM briefing_settings WHERE singleton = 1), 0)",
                [],
                |r| r.get(0),
            )
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        if revision != expected_revision {
            return Err(SettingsWriteError::Conflict);
        }
        tx.execute("DELETE FROM briefing_messages", [])
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        tx.execute(
            "INSERT INTO briefing_audit (at, revision, fields) VALUES (?1, ?2, ?3)",
            rusqlite::params![now, revision, r#"["historyCleared"]"#],
        )
        .map(|_| ())
        .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))?;
        tx.commit()
            .map_err(|_| SettingsWriteError::Invalid("briefings store is unavailable"))
    }

    pub(super) fn insert_job(&mut self, job: JobInsert<'_>) -> StoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO briefing_jobs (id, slot, command_id, kind, status, settings_revision, scheduled_for, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?6, ?7, ?7)",
                rusqlite::params![
                    job.id,
                    job.slot,
                    job.command_id,
                    job.kind.as_str(),
                    job.settings_revision,
                    job.scheduled_for,
                    job.now
                ],
            )
            .map(|_| ())
            .map_err(|_| StoreError("cannot reserve briefing job"))
    }

    pub(super) fn job(&self, id: &str) -> StoreResult<Option<JobRow>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {} FROM briefing_jobs WHERE id = ?1",
                    Self::JOB_COLUMNS
                ),
                [id],
                Self::job_from_row,
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| StoreError("cannot read briefing job"))
    }

    pub(super) fn job_by_slot(&self, slot: &str) -> StoreResult<Option<JobRow>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {} FROM briefing_jobs WHERE slot = ?1",
                    Self::JOB_COLUMNS
                ),
                [slot],
                Self::job_from_row,
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| StoreError("cannot read briefing job"))
    }

    pub(super) fn job_by_command(&self, command_id: &str) -> StoreResult<Option<JobRow>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {} FROM briefing_jobs WHERE command_id = ?1",
                    Self::JOB_COLUMNS
                ),
                [command_id],
                Self::job_from_row,
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| StoreError("cannot read briefing job"))
    }

    /// The profile's one active manual run, if any.
    pub(super) fn active_manual(&self) -> StoreResult<Option<JobRow>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {} FROM briefing_jobs WHERE kind = 'manual'
                     AND status IN ('queued','collecting','generating')
                     ORDER BY created_at DESC LIMIT 1",
                    Self::JOB_COLUMNS
                ),
                [],
                Self::job_from_row,
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| StoreError("cannot read briefing job"))
    }

    /// Queued jobs ready to pick up: manual requests first, then by due time.
    /// A failed attempt waits out the retry delay before the next one.
    pub(super) fn ready_jobs(&self, now: i64) -> StoreResult<Vec<JobRow>> {
        self.conn
            .prepare(&format!(
                "SELECT {} FROM briefing_jobs
                 WHERE status = 'queued'
                   AND (reason IS NULL OR ?1 - updated_at >= ?2)
                 ORDER BY CASE kind WHEN 'manual' THEN 0 ELSE 1 END, scheduled_for, created_at",
                Self::JOB_COLUMNS
            ))
            .map_err(|_| StoreError("cannot read briefing jobs"))?
            .query_map(rusqlite::params![now, RETRY_DELAY_MS], Self::job_from_row)
            .map_err(|_| StoreError("cannot read briefing jobs"))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| StoreError("cannot read briefing jobs"))
    }

    /// Jobs in flight from a crashed process go back to queued when their durable
    /// budget allows; otherwise they settle as failed so they cannot block future slots.
    pub(super) fn recover_inflight(&mut self, now: i64) -> StoreResult<()> {
        self.conn
            .execute(
                "UPDATE briefing_jobs SET status = 'failed', reason = 'budget-exhausted', updated_at = ?1
                 WHERE status IN ('collecting','generating') AND attempts >= ?2",
                rusqlite::params![now, MAX_MODEL_CALLS],
            )
            .map_err(|_| StoreError("cannot recover briefing jobs"))?;
        self.conn
            .execute(
                "UPDATE briefing_jobs SET status = 'queued', reason = 'interrupted', updated_at = ?1
                 WHERE status IN ('collecting','generating')",
                rusqlite::params![now],
            )
            .map(|_| ())
            .map_err(|_| StoreError("cannot recover briefing jobs"))
    }

    pub(super) fn mark_status(
        &mut self,
        id: &str,
        status: RunStatus,
        reason: Option<&str>,
        now: i64,
    ) -> StoreResult<()> {
        self.conn
            .execute(
                "UPDATE briefing_jobs SET status = ?1, reason = ?2, updated_at = ?3 WHERE id = ?4",
                rusqlite::params![status.as_str(), reason, now, id],
            )
            .map(|_| ())
            .map_err(|_| StoreError("cannot update briefing job"))
    }

    /// A queued manual request adopts the current settings revision; it has not
    /// started preparing work under the old one.
    pub(super) fn adopt_revision(&mut self, id: &str, revision: i64, now: i64) -> StoreResult<()> {
        self.conn
            .execute(
                "UPDATE briefing_jobs SET settings_revision = ?1, updated_at = ?2
                 WHERE id = ?3 AND status = 'queued'",
                rusqlite::params![revision, now, id],
            )
            .map(|_| ())
            .map_err(|_| StoreError("cannot update briefing job"))
    }

    /// A slot suppressed by an older settings revision restarts as new work under
    /// the current revision while its eligibility window is still open. Delivered
    /// and failed rows never match.
    pub(super) fn restart_suppressed(
        &mut self,
        id: &str,
        revision: i64,
        scheduled_for: i64,
        now: i64,
    ) -> StoreResult<()> {
        self.conn
            .execute(
                "UPDATE briefing_jobs SET status = 'queued', reason = NULL, attempts = 0, collect_attempts = 0, settings_revision = ?1, scheduled_for = ?2, updated_at = ?3
                 WHERE id = ?4 AND status = 'suppressed' AND reason = 'settings-changed'",
                rusqlite::params![revision, scheduled_for, now, id],
            )
            .map(|_| ())
            .map_err(|_| StoreError("cannot update briefing job"))
    }

    /// Durably consume one model call before the call happens, so a crash cannot
    /// lose count. Returns false when the slot's budget is exhausted.
    pub(super) fn reserve_model_call(&mut self, id: &str, now: i64) -> StoreResult<bool> {
        let tx = self
            .conn
            .transaction()
            .map_err(|_| StoreError("briefings store is unavailable"))?;
        let attempts: i64 = tx
            .query_row(
                "SELECT attempts FROM briefing_jobs WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .map_err(|_| StoreError("cannot read briefing job"))?;
        if attempts >= MAX_MODEL_CALLS {
            return Ok(false);
        }
        tx.execute(
            "UPDATE briefing_jobs SET attempts = attempts + 1, status = 'generating', updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, id],
        )
        .map_err(|_| StoreError("cannot update briefing job"))?;
        tx.commit()
            .map_err(|_| StoreError("briefings store is unavailable"))?;
        Ok(true)
    }

    /// Count one collection attempt; returns the new count.
    pub(super) fn bump_collect(&mut self, id: &str, now: i64) -> StoreResult<i64> {
        let tx = self
            .conn
            .transaction()
            .map_err(|_| StoreError("briefings store is unavailable"))?;
        tx.execute(
            "UPDATE briefing_jobs SET collect_attempts = collect_attempts + 1, status = 'collecting', updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, id],
        )
        .map_err(|_| StoreError("cannot update briefing job"))?;
        let count: i64 = tx
            .query_row(
                "SELECT collect_attempts FROM briefing_jobs WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .map_err(|_| StoreError("cannot read briefing job"))?;
        tx.commit()
            .map_err(|_| StoreError("briefings store is unavailable"))?;
        Ok(count)
    }

    pub(super) fn recent_runs(&self) -> StoreResult<Vec<JobRow>> {
        self.conn
            .prepare(&format!(
                "SELECT {} FROM briefing_jobs ORDER BY created_at DESC, id LIMIT ?1",
                Self::JOB_COLUMNS
            ))
            .map_err(|_| StoreError("cannot read briefing jobs"))?
            .query_map([RECENT_LIMIT], Self::job_from_row)
            .map_err(|_| StoreError("cannot read briefing jobs"))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| StoreError("cannot read briefing jobs"))
    }

    pub(super) fn audit_rows(&self) -> StoreResult<Vec<AuditRow>> {
        let mut rows = self
            .conn
            .prepare("SELECT at, revision, fields FROM briefing_audit ORDER BY seq DESC LIMIT ?1")
            .map_err(|_| StoreError("cannot read briefing audit"))?
            .query_map([AUDIT_LIMIT], |r| {
                let fields: String = r.get(2)?;
                Ok(AuditRow {
                    at: r.get(0)?,
                    revision: r.get(1)?,
                    fields: serde_json::from_str(&fields).unwrap_or_default(),
                })
            })
            .map_err(|_| StoreError("cannot read briefing audit"))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| StoreError("cannot read briefing audit"))?;
        rows.reverse();
        Ok(rows)
    }

    /// Oldest first; the Briefings conversation renders chronologically.
    pub(super) fn visible_messages(&self) -> StoreResult<Vec<MessageRow>> {
        self.conn
            .prepare("SELECT id, kind, markdown, meta_json, created_at FROM briefing_messages ORDER BY created_at, id LIMIT ?1")
            .map_err(|_| StoreError("cannot read briefing messages"))?
            .query_map([MESSAGE_LIMIT], |r| {
                let kind: String = r.get(1)?;
                Ok(MessageRow {
                    id: r.get(0)?,
                    kind: RunKind::from_db(&kind).unwrap_or(RunKind::Morning),
                    markdown: r.get(2)?,
                    meta_json: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })
            .map_err(|_| StoreError("cannot read briefing messages"))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| StoreError("cannot read briefing messages"))
    }

    pub(super) fn message_count(&self) -> StoreResult<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM briefing_messages", [], |r| r.get(0))
            .map_err(|_| StoreError("cannot read briefing messages"))
    }

    /// Which of the proposed content fingerprints were already delivered on an
    /// earlier automatic slot.
    pub(super) fn content_seen(
        &self,
        fingerprints: &[String],
    ) -> StoreResult<std::collections::HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT fingerprint FROM briefing_content WHERE fingerprint = ?1")
            .map_err(|_| StoreError("cannot read briefing content ledger"))?;
        let mut seen = std::collections::HashSet::new();
        for fingerprint in fingerprints {
            if stmt
                .query_row([fingerprint], |r| r.get::<_, String>(0))
                .is_ok()
            {
                seen.insert(fingerprint.clone());
            }
        }
        Ok(seen)
    }

    pub(super) fn dedup_seen(&self, promise_id: &str, due_revision: &str) -> StoreResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM briefing_dedup WHERE promise_id = ?1 AND due_revision = ?2)",
                [promise_id, due_revision],
                |r| r.get(0),
            )
            .map_err(|_| StoreError("cannot read briefing dedup"))
    }

    /// The publication transaction. Settings revision, consent and quiet hours are
    /// re-checked inside the transaction immediately before the insert; the runner's
    /// gate then revalidates actionable records the same way. A job publishes at most
    /// one message: the message row is unique per job.
    pub(super) fn publish(
        &mut self,
        job: &JobRow,
        message_id: &str,
        markdown: &str,
        meta_json: &str,
        now: i64,
        gate: impl FnOnce(&BriefingSettings) -> Result<PublishApproval, PublishAbort>,
    ) -> StoreResult<PublishOutcome> {
        let tx = self
            .conn
            .transaction()
            .map_err(|_| StoreError("briefings store is unavailable"))?;
        let settings = tx
            .query_row(
                "SELECT revision, json FROM briefing_settings WHERE singleton = 1",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
            .map_err(|_| StoreError("cannot read briefing settings"))?;
        let (revision, settings) = match settings {
            Some((revision, raw)) => (revision, raw),
            None => (
                0,
                serde_json::to_string(&BriefingSettings::default())
                    .map_err(|_| StoreError("cannot encode briefing settings"))?,
            ),
        };
        let settings: BriefingSettings = serde_json::from_str(&settings)
            .map_err(|_| StoreError("cannot parse briefing settings"))?;
        if revision != job.settings_revision {
            return Ok(PublishOutcome::SettingsChanged);
        }
        if !settings.enabled || !settings.consent_to_model_processing {
            return Ok(PublishOutcome::Disabled);
        }
        if quiet_now(&settings, now).unwrap_or(false) {
            return Ok(PublishOutcome::Quiet);
        }
        let approval = match gate(&settings) {
            Ok(approval) => approval,
            Err(PublishAbort::Stale) => return Ok(PublishOutcome::Stale),
        };
        tx.execute(
            "INSERT INTO briefing_messages (id, job_id, slot, kind, markdown, meta_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                message_id,
                job.id,
                job.slot,
                job.kind.as_str(),
                markdown,
                meta_json,
                now
            ],
        )
        .map_err(|_| StoreError("cannot publish briefing message"))?;
        tx.execute(
            "UPDATE briefing_jobs SET status = 'delivered', reason = NULL, message_id = ?1, delivered_at = ?2, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![message_id, now, job.id],
        )
        .map_err(|_| StoreError("cannot publish briefing message"))?;
        for (promise_id, due_revision) in &approval.dedup {
            tx.execute(
                "INSERT OR IGNORE INTO briefing_dedup (promise_id, due_revision, slot, recorded_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![promise_id, due_revision, job.slot, now],
            )
            .map_err(|_| StoreError("cannot publish briefing message"))?;
        }
        for fingerprint in &approval.content {
            tx.execute(
                "INSERT OR IGNORE INTO briefing_content (fingerprint, slot, recorded_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![fingerprint, job.slot, now],
            )
            .map_err(|_| StoreError("cannot publish briefing message"))?;
        }
        tx.commit()
            .map_err(|_| StoreError("briefings store is unavailable"))?;
        Ok(PublishOutcome::Delivered)
    }
}

/// Every accepted settings write bumps the revision, so even a no-op field change
/// invalidates work prepared under the previous revision.
fn changed_fields(previous: &BriefingSettings, next: &BriefingSettings) -> Vec<String> {
    let mut changed = Vec::new();
    let pairs: [(&str, bool); 13] = [
        ("enabled", previous.enabled != next.enabled),
        (
            "consentToModelProcessing",
            previous.consent_to_model_processing != next.consent_to_model_processing,
        ),
        ("language", previous.language != next.language),
        ("timezone", previous.timezone != next.timezone),
        ("morningTime", previous.morning_time != next.morning_time),
        ("quietStart", previous.quiet_start != next.quiet_start),
        ("quietEnd", previous.quiet_end != next.quiet_end),
        (
            "deadlineNudges",
            previous.deadline_nudges != next.deadline_nudges,
        ),
        (
            "notifications",
            previous.notifications != next.notifications,
        ),
        ("interests", previous.interests != next.interests),
        ("displayName", previous.display_name != next.display_name),
        ("weather", previous.weather != next.weather),
        ("sources", previous.sources != next.sources),
    ];
    for (name, is_changed) in pairs {
        if is_changed {
            changed.push(name.into());
        }
    }
    changed
}

/// Validation for one proposed settings document. Types the serde deserializer
/// cannot express (https-only URLs, IANA zone, HH:mm, bounds, consent coupling)
/// are checked here; violations produce a stable 400, never a partial write.
fn validate_settings(s: &BriefingSettings) -> Result<(), &'static str> {
    if s.enabled && !s.consent_to_model_processing {
        return Err("enabling briefings requires consent to model processing");
    }
    schedule::zone(&s.timezone).map_err(|_| "timezone must be an IANA zone")?;
    schedule::parse_hh_mm(&s.morning_time).map_err(|_| "morningTime must be HH:mm")?;
    schedule::parse_hh_mm(&s.quiet_start).map_err(|_| "quietStart must be HH:mm")?;
    schedule::parse_hh_mm(&s.quiet_end).map_err(|_| "quietEnd must be HH:mm")?;
    if s.interests.chars().count() > 2_000 {
        return Err("interests is too long");
    }
    if s.display_name.chars().count() > 80 {
        return Err("displayName is too long");
    }
    if let Some(weather) = &s.weather {
        if weather.name.trim().is_empty() || weather.name.chars().count() > 80 {
            return Err("weather location needs a name");
        }
        if !weather.latitude.is_finite()
            || !weather.longitude.is_finite()
            || !(-90.0..=90.0).contains(&weather.latitude)
            || !(-180.0..=180.0).contains(&weather.longitude)
        {
            return Err("weather coordinates are out of range");
        }
    }
    if s.sources.len() > 20 {
        return Err("at most 20 approved sources");
    }
    let mut seen = std::collections::HashSet::new();
    for source in &s.sources {
        if source.id.trim().is_empty() || source.id.len() > 64 || !seen.insert(source.id.clone()) {
            return Err("source ids must be unique and short");
        }
        if source.label.trim().is_empty() || source.label.chars().count() > 80 {
            return Err("source label must be short and named");
        }
        let url = url::Url::parse(&source.url).map_err(|_| "source url must be https")?;
        if url.scheme() != "https"
            || url.host_str().is_none_or(str::is_empty)
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("source url must be https without credentials");
        }
    }
    Ok(())
}

/// Whether `now_ms` sits inside the settings' quiet window in the settings' zone.
/// Unreadable settings are not quiet; the publication gate decides separately.
pub(super) fn quiet_now(settings: &BriefingSettings, now_ms: i64) -> Result<bool, StoreError> {
    let tz =
        schedule::zone(&settings.timezone).map_err(|_| StoreError("invalid briefing timezone"))?;
    let local =
        schedule::local_now(now_ms, &tz).map_err(|_| StoreError("invalid clock reading"))?;
    let start = schedule::parse_hh_mm(&settings.quiet_start)
        .map_err(|_| StoreError("invalid quiet start"))?;
    let end =
        schedule::parse_hh_mm(&settings.quiet_end).map_err(|_| StoreError("invalid quiet end"))?;
    Ok(schedule::in_quiet(&local, start, end))
}

#[cfg(test)]
mod tests {
    use super::super::schedule::Language;
    use super::*;
    use tempfile::tempdir;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("briefings.sqlite3")).unwrap();
        (dir, store)
    }

    fn enabled() -> BriefingSettings {
        BriefingSettings {
            enabled: true,
            consent_to_model_processing: true,
            ..Default::default()
        }
    }

    /// 2026-12-01 10:00 UTC: outside the default 22:00-07:00 quiet window.
    const NOON: i64 = 1_796_118_400_000;

    #[test]
    fn defaults_read_as_revision_zero_and_repair_audits_corruption() {
        let (_dir, mut s) = store();
        let (rev, settings) = s.read_settings(1).unwrap();
        assert_eq!(rev, 0);
        assert!(!settings.enabled);
        assert_eq!(settings.language, Language::En);
        // Corrupt the document; the next read repairs and audits.
        s.conn
            .execute(
                "INSERT INTO briefing_settings (singleton, revision, json, updated_at) VALUES (1, 3, 'not json', 1)",
                [],
            )
            .unwrap();
        let (rev, settings) = s.read_settings(2).unwrap();
        assert_eq!(rev, 3);
        assert_eq!(settings, BriefingSettings::default());
        let audit = s.audit_rows().unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].fields, vec!["repaired".to_string()]);
    }

    #[test]
    fn writes_bump_revision_and_audit_changed_fields_in_one_transaction() {
        let (_dir, mut s) = store();
        let mut next = enabled();
        next.morning_time = "07:30".into();
        let (rev, changed) = s.write_settings(0, &next, 5).unwrap();
        assert_eq!(rev, 1);
        let expected: Vec<String> = vec![
            "enabled".into(),
            "consentToModelProcessing".into(),
            "morningTime".into(),
        ];
        assert_eq!(changed, expected);
        let audit = s.audit_rows().unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].revision, 1);
        assert_eq!(audit[0].fields, changed);
        // Stale revision is rejected without writing.
        assert!(matches!(
            s.write_settings(0, &next, 6),
            Err(SettingsWriteError::Conflict)
        ));
        let (rev, _) = s.read_settings(7).unwrap();
        assert_eq!(rev, 1);
    }

    #[test]
    fn invalid_documents_write_nothing() {
        let (_dir, mut s) = store();
        let mut next = enabled();
        next.timezone = "Mars/Olympus".into();
        assert!(matches!(
            s.write_settings(0, &next, 1),
            Err(SettingsWriteError::Invalid(_))
        ));
        next = enabled();
        next.enabled = true;
        next.consent_to_model_processing = false;
        assert!(matches!(
            s.write_settings(0, &next, 1),
            Err(SettingsWriteError::Invalid(_))
        ));
        next = enabled();
        next.sources
            .push(crate::desktop_chat::briefing::evidence::ApprovedSource {
                id: "feed-1".into(),
                label: "Blog".into(),
                url: "http://example.com/feed.xml".into(),
                kind: crate::desktop_chat::briefing::evidence::SourceKind::Feed,
            });
        assert!(matches!(
            s.write_settings(0, &next, 1),
            Err(SettingsWriteError::Invalid(_))
        ));
        assert_eq!(s.read_settings(2).unwrap().0, 0);
    }

    #[test]
    fn clear_keeps_jobs_dedup_and_audit_but_drops_bodies() {
        let (_dir, mut s) = store();
        let mut next = enabled();
        let (rev, _) = s.write_settings(0, &next, NOON).unwrap();
        next.enabled = false;
        let (rev, _) = s.write_settings(rev, &next, NOON + 1_000).unwrap();
        let job = JobInsert {
            id: "job-1",
            slot: Some("morning-2026-12-01"),
            command_id: None,
            kind: RunKind::Morning,
            settings_revision: 2,
            scheduled_for: NOON + 2_000,
            now: NOON + 2_000,
        };
        s.insert_job(job).unwrap();
        let row = s.job("job-1").unwrap().unwrap();
        let outcome = s
            .publish(&row, "message-1", "hello", "{}", NOON + 3_000, |_| {
                Ok(PublishApproval::default())
            })
            .unwrap();
        // Disabled settings suppress at publish.
        assert_eq!(outcome, PublishOutcome::Disabled);
        let next = enabled();
        let (rev, _) = s.write_settings(rev, &next, NOON + 4_000).unwrap();
        // The queued slot adopts the current revision, like the runner does.
        s.adopt_revision("job-1", rev, NOON + 4_000).unwrap();
        let row = s.job("job-1").unwrap().unwrap();
        let outcome = s
            .publish(&row, "message-1", "hello", "{}", NOON + 5_000, |_| {
                Ok(PublishApproval {
                    dedup: vec![("p1".into(), "at:1".into())],
                    content: Vec::new(),
                })
            })
            .unwrap();
        assert_eq!(outcome, PublishOutcome::Delivered);
        assert_eq!(s.message_count().unwrap(), 1);
        assert!(s.dedup_seen("p1", "at:1").unwrap());
        // Stale revision cannot clear.
        assert!(matches!(
            s.clear_history(rev - 1, NOON + 6_000),
            Err(SettingsWriteError::Conflict)
        ));
        s.clear_history(rev, NOON + 6_000).unwrap();
        assert_eq!(s.message_count().unwrap(), 0);
        assert!(s.dedup_seen("p1", "at:1").unwrap());
        assert_eq!(
            s.job("job-1").unwrap().unwrap().status,
            RunStatus::Delivered
        );
        let audit = s.audit_rows().unwrap();
        assert_eq!(
            audit.last().unwrap().fields,
            vec!["historyCleared".to_string()]
        );
    }

    #[test]
    fn a_job_publishes_exactly_one_message() {
        let (_dir, mut s) = store();
        let next = enabled();
        let (rev, _) = s.write_settings(0, &next, 1).unwrap();
        s.insert_job(JobInsert {
            id: "job-1",
            slot: Some("morning-2026-12-01"),
            command_id: None,
            kind: RunKind::Morning,
            settings_revision: rev,
            scheduled_for: NOON,
            now: NOON,
        })
        .unwrap();
        let row = s.job("job-1").unwrap().unwrap();
        let outcome = s
            .publish(&row, "m1", "first", "{}", NOON + 1_000, |_| {
                Ok(PublishApproval::default())
            })
            .unwrap();
        assert_eq!(outcome, PublishOutcome::Delivered);
        // A second publication attempt for the same job hits the unique-job backstop:
        // no duplicate row, and the first message survives.
        let delivered = s.job("job-1").unwrap().unwrap();
        assert!(
            s.publish(&delivered, "m2", "again", "{}", NOON + 2_000, |_| Ok(
                PublishApproval::default()
            ))
            .is_err()
        );
        assert_eq!(s.message_count().unwrap(), 1);
        assert_eq!(s.visible_messages().unwrap()[0].id, "m1");
    }

    #[test]
    fn model_call_reservation_is_durable_and_bounded() {
        let (_dir, mut s) = store();
        let next = enabled();
        let (rev, _) = s.write_settings(0, &next, 1).unwrap();
        s.insert_job(JobInsert {
            id: "job-1",
            slot: None,
            command_id: Some("cmd-1"),
            kind: RunKind::Manual,
            settings_revision: rev,
            scheduled_for: 2,
            now: 2,
        })
        .unwrap();
        assert!(s.reserve_model_call("job-1", 3).unwrap());
        assert_eq!(
            s.job("job-1").unwrap().unwrap().status,
            RunStatus::Generating
        );
        assert!(s.reserve_model_call("job-1", 4).unwrap());
        assert!(!s.reserve_model_call("job-1", 5).unwrap());
        assert_eq!(s.job("job-1").unwrap().unwrap().attempts, 2);
        // Crash recovery settles the exhausted slot instead of blocking future days.
        s.recover_inflight(6).unwrap();
        let row = s.job("job-1").unwrap().unwrap();
        assert_eq!(row.status, RunStatus::Failed);
        assert_eq!(row.reason.as_deref(), Some("budget-exhausted"));
    }

    #[test]
    fn interrupted_inflight_recovers_to_queued_within_budget() {
        let (_dir, mut s) = store();
        let next = enabled();
        let (rev, _) = s.write_settings(0, &next, 1).unwrap();
        s.insert_job(JobInsert {
            id: "job-1",
            slot: Some("morning-2026-12-01"),
            command_id: None,
            kind: RunKind::Morning,
            settings_revision: rev,
            scheduled_for: 2,
            now: 2,
        })
        .unwrap();
        s.mark_status("job-1", RunStatus::Generating, None, 3)
            .unwrap();
        s.recover_inflight(4).unwrap();
        let row = s.job("job-1").unwrap().unwrap();
        assert_eq!(row.status, RunStatus::Queued);
        assert_eq!(row.attempts, 0);
    }

    #[test]
    fn ready_jobs_wait_out_the_retry_delay_and_put_manual_first() {
        let (_dir, mut s) = store();
        let next = enabled();
        let (rev, _) = s.write_settings(0, &next, 1).unwrap();
        s.insert_job(JobInsert {
            id: "sched",
            slot: Some("morning-2026-12-01"),
            command_id: None,
            kind: RunKind::Morning,
            settings_revision: rev,
            scheduled_for: 10,
            now: 10,
        })
        .unwrap();
        s.insert_job(JobInsert {
            id: "manual",
            slot: None,
            command_id: Some("cmd"),
            kind: RunKind::Manual,
            settings_revision: rev,
            scheduled_for: 11,
            now: 11,
        })
        .unwrap();
        s.mark_status("sched", RunStatus::Failed, Some("provider-unavailable"), 20)
            .unwrap();
        // Back to queued with a failure reason: still within the retry delay.
        s.mark_status("sched", RunStatus::Queued, Some("provider-unavailable"), 30)
            .unwrap();
        let ready = s.ready_jobs(35).unwrap();
        assert_eq!(
            ready.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(),
            vec!["manual"]
        );
        let ready = s.ready_jobs(30 + RETRY_DELAY_MS + 1).unwrap();
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].id, "manual");
        assert_eq!(ready[1].id, "sched");
    }

    #[test]
    fn audit_rows_return_oldest_first_with_changed_fields() {
        let (_dir, mut s) = store();
        let mut next = enabled();
        let (rev, _) = s.write_settings(0, &next, NOON).unwrap();
        next.notifications = false;
        s.write_settings(rev, &next, NOON + 1_000).unwrap();
        let audit = s.audit_rows().unwrap();
        assert_eq!(audit.len(), 2);
        // Oldest first: the first write changed the consent coupling fields.
        assert_eq!(audit[0].revision, 1);
        assert_eq!(
            audit[0].fields,
            vec![
                "enabled".to_string(),
                "consentToModelProcessing".to_string()
            ]
        );
        assert_eq!(audit[1].revision, 2);
        assert_eq!(audit[1].fields, vec!["notifications".to_string()]);
    }

    #[test]
    fn quiet_gate_uses_the_settings_zone() {
        let mut settings = enabled();
        settings.timezone = "Asia/Seoul".into();
        settings.quiet_start = "22:00".into();
        settings.quiet_end = "07:00".into();
        // 2026-12-01 08:00Z is 17:00 in Seoul: not quiet.
        let day = 1_796_112_000_000i64;
        assert!(!quiet_now(&settings, day).unwrap());
        // 13:00Z is 22:00 in Seoul: quiet.
        assert!(quiet_now(&settings, day + 5 * 3_600_000).unwrap());
    }
}
