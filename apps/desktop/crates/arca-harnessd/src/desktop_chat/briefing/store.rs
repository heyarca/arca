//! `briefings.sqlite3` in the private desktop profile, behind one connection. It holds the settings
//! with their revision and audit trail, the agent loop's events and the messages Arca started
//! (`events.rs`), the ledger of deadlines and sources already told, and the read-only history of
//! the old Briefings chat.

use super::BriefingSettings;
use super::schedule;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

const AUDIT_LIMIT: i64 = 50;
const MESSAGE_LIMIT: i64 = 200;

#[derive(Debug)]
pub(crate) struct StoreError(pub(crate) &'static str);

pub(in crate::desktop_chat) type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug)]
pub(in crate::desktop_chat) enum SettingsWriteError {
    /// Another write moved the settings revision first; the caller retries with a
    /// fresh read.
    Conflict,
    /// The proposed settings document violates the validation rules.
    Invalid(&'static str),
}

/// One brief in the old read-only Briefings chat. Nothing writes these any more.
#[derive(Debug, Clone)]
pub(super) struct MessageRow {
    pub(super) id: String,
    pub(super) kind: String,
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

pub(crate) struct Store {
    pub(super) conn: Connection,
}

const CANNOT_OPEN: StoreError = StoreError("cannot open the briefing store");
const UNAVAILABLE: SettingsWriteError =
    SettingsWriteError::Invalid("the briefing store is unavailable");

impl Store {
    pub(super) fn open(path: &std::path::Path) -> StoreResult<Self> {
        let conn = Connection::open(path).map_err(|_| CANNOT_OPEN)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| CANNOT_OPEN)?;
        let _: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(|_| CANNOT_OPEN)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS briefing_settings (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                revision INTEGER NOT NULL,
                json TEXT NOT NULL,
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
        .map_err(|_| CANNOT_OPEN)?;
        conn.execute_batch(super::events::SCHEMA)
            .map_err(|_| CANNOT_OPEN)?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    /// Speaking first used to need a yes; now it is on until the person turns it off. A stored
    /// "off" that nobody ever set is the old default and turns on once. An off the person set
    /// stays. Timezone and language they never set follow this Mac and the conversation.
    fn migrate(&mut self) -> StoreResult<()> {
        let failed = |_| CANNOT_OPEN;
        let tx = self.conn.transaction().map_err(failed)?;
        let version: i64 = tx
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(failed)?;
        if version >= 1 {
            return Ok(());
        }
        let stored: Option<String> = tx
            .query_row(
                "SELECT json FROM briefing_settings WHERE singleton = 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(failed)?;
        if let Some(mut settings) = stored
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            && let Some(fields) = settings.as_object_mut()
        {
            // Both switches of the old form decided whether anything was sent to a model.
            if !touched(&tx, "enabled")? && !touched(&tx, "consentToModelProcessing")? {
                fields.insert("enabled".into(), true.into());
            }
            fields.remove("consentToModelProcessing");
            if !touched(&tx, "timezone")? {
                fields.insert("timezone".into(), "".into());
            }
            if !touched(&tx, "language")? {
                fields.insert("language".into(), Value::Null);
            }
            tx.execute(
                "UPDATE briefing_settings SET json = ?1 WHERE singleton = 1",
                [settings.to_string()],
            )
            .map_err(failed)?;
        }
        tx.execute_batch("PRAGMA user_version = 1")
            .map_err(failed)?;
        tx.commit().map_err(failed)
    }

    /// Settings with their revision. A missing row reads as the product defaults at revision 0. A
    /// malformed document is repaired in place and audited; if the person ever used the switch,
    /// the repair leaves it off, because their choice cannot be read any more.
    pub(in crate::desktop_chat) fn read_settings(
        &mut self,
        now: i64,
    ) -> StoreResult<(i64, BriefingSettings)> {
        let row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT revision, json FROM briefing_settings WHERE singleton = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| StoreError("cannot read briefing settings"))?;
        let Some((revision, raw)) = row else {
            return Ok((0, BriefingSettings::default()));
        };
        if let Ok(settings) = serde_json::from_str::<BriefingSettings>(&raw) {
            return Ok((revision, settings));
        }
        let failed = StoreError("cannot repair briefing settings");
        let repaired = BriefingSettings {
            enabled: !touched(&self.conn, "enabled")?,
            ..Default::default()
        };
        let Ok(json) = serde_json::to_string(&repaired) else {
            return Err(failed);
        };
        self.conn
            .execute(
                "UPDATE briefing_settings SET json = ?1, updated_at = ?2 WHERE singleton = 1",
                rusqlite::params![json, now],
            )
            .and_then(|_| {
                self.conn.execute(
                    "INSERT INTO briefing_audit (at, revision, fields) VALUES (?1, ?2, ?3)",
                    rusqlite::params![now, revision, r#"["repaired"]"#],
                )
            })
            .map_err(|_| failed)?;
        Ok((revision, repaired))
    }

    /// Validate, bump the revision and audit the changed field names in one
    /// transaction. A revision mismatch or invalid document writes nothing.
    pub(in crate::desktop_chat) fn write_settings(
        &mut self,
        expected_revision: i64,
        settings: &BriefingSettings,
        now: i64,
    ) -> Result<(i64, Vec<String>), SettingsWriteError> {
        validate_settings(settings).map_err(SettingsWriteError::Invalid)?;
        let next = serde_json::to_string(settings)
            .map_err(|_| SettingsWriteError::Invalid("settings could not be encoded"))?;
        let tx = self.conn.transaction().map_err(|_| UNAVAILABLE)?;
        let current: Option<(i64, String)> = tx
            .query_row(
                "SELECT revision, json FROM briefing_settings WHERE singleton = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| UNAVAILABLE)?;
        let revision = current.as_ref().map_or(0, |(revision, _)| *revision);
        if revision != expected_revision {
            return Err(SettingsWriteError::Conflict);
        }
        let previous: BriefingSettings = current
            .and_then(|(_, raw)| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let changed = changed_fields(&previous, settings);
        let revision = revision + 1;
        tx.execute(
            "INSERT INTO briefing_settings (singleton, revision, json, updated_at) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(singleton) DO UPDATE SET revision = ?1, json = ?2, updated_at = ?3",
            rusqlite::params![revision, next, now],
        )
        .map_err(|_| UNAVAILABLE)?;
        let fields = serde_json::to_string(&changed).map_err(|_| UNAVAILABLE)?;
        tx.execute(
            "INSERT INTO briefing_audit (at, revision, fields) VALUES (?1, ?2, ?3)",
            rusqlite::params![now, revision, fields],
        )
        .map_err(|_| UNAVAILABLE)?;
        tx.commit().map_err(|_| UNAVAILABLE)?;
        Ok((revision, changed))
    }

    /// Empties the old Briefings chat. What was already told stays recorded, so nothing repeats.
    pub(super) fn clear_history(
        &mut self,
        expected_revision: i64,
        now: i64,
    ) -> Result<(), SettingsWriteError> {
        let tx = self.conn.transaction().map_err(|_| UNAVAILABLE)?;
        let revision: i64 = tx
            .query_row(
                "SELECT COALESCE((SELECT revision FROM briefing_settings WHERE singleton = 1), 0)",
                [],
                |r| r.get(0),
            )
            .map_err(|_| UNAVAILABLE)?;
        if revision != expected_revision {
            return Err(SettingsWriteError::Conflict);
        }
        tx.execute("DELETE FROM briefing_messages", [])
            .map_err(|_| UNAVAILABLE)?;
        tx.execute(
            "INSERT INTO briefing_audit (at, revision, fields) VALUES (?1, ?2, ?3)",
            rusqlite::params![now, revision, r#"["historyCleared"]"#],
        )
        .map_err(|_| UNAVAILABLE)?;
        tx.commit().map_err(|_| UNAVAILABLE)
    }

    pub(super) fn audit_rows(&self) -> StoreResult<Vec<AuditRow>> {
        let failed = |_| StoreError("cannot read briefing audit");
        let mut rows = self
            .conn
            .prepare("SELECT at, revision, fields FROM briefing_audit ORDER BY seq DESC LIMIT ?1")
            .map_err(failed)?
            .query_map([AUDIT_LIMIT], |r| {
                let fields: String = r.get(2)?;
                Ok(AuditRow {
                    at: r.get(0)?,
                    revision: r.get(1)?,
                    fields: serde_json::from_str(&fields).unwrap_or_default(),
                })
            })
            .map_err(failed)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(failed)?;
        rows.reverse();
        Ok(rows)
    }

    /// Oldest first; the Briefings conversation renders chronologically.
    pub(super) fn visible_messages(&self) -> StoreResult<Vec<MessageRow>> {
        let failed = |_| StoreError("cannot read briefing messages");
        self.conn
            .prepare("SELECT id, kind, markdown, meta_json, created_at FROM briefing_messages ORDER BY created_at, id LIMIT ?1")
            .map_err(failed)?
            .query_map([MESSAGE_LIMIT], |r| {
                Ok(MessageRow {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    markdown: r.get(2)?,
                    meta_json: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })
            .map_err(failed)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(failed)
    }

    /// Which of the proposed content fingerprints an earlier message already told.
    pub(in crate::desktop_chat) fn content_seen(
        &self,
        fingerprints: &[String],
    ) -> StoreResult<std::collections::HashSet<String>> {
        let failed = |_| StoreError("cannot read briefing content ledger");
        let mut stmt = self
            .conn
            .prepare("SELECT 1 FROM briefing_content WHERE fingerprint = ?1")
            .map_err(failed)?;
        let mut seen = std::collections::HashSet::new();
        for fingerprint in fingerprints {
            if stmt.exists([fingerprint]).map_err(failed)? {
                seen.insert(fingerprint.clone());
            }
        }
        Ok(seen)
    }

    pub(in crate::desktop_chat) fn dedup_seen(
        &self,
        promise_id: &str,
        due_revision: &str,
    ) -> StoreResult<bool> {
        Ok(self.told_at(promise_id, due_revision)?.is_some())
    }

    pub(in crate::desktop_chat) fn told_at(
        &self,
        promise_id: &str,
        revision: &str,
    ) -> StoreResult<Option<i64>> {
        self.conn
            .query_row(
                "SELECT recorded_at FROM briefing_dedup WHERE promise_id = ?1 AND due_revision = ?2",
                [promise_id, revision],
                |r| r.get(0),
            ).optional()
            .map_err(|_| StoreError("cannot read briefing dedup"))
    }
}

/// Whether the person ever changed this setting.
fn touched(conn: &Connection, field: &str) -> StoreResult<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM briefing_audit AS a,
         json_each(CASE WHEN json_valid(a.fields) THEN a.fields ELSE '[]' END) AS field
         WHERE field.value = ?1)",
        [field],
        |r| r.get(0),
    )
    .map_err(|_| StoreError("cannot read briefing audit"))
}

fn changed_fields(previous: &BriefingSettings, next: &BriefingSettings) -> Vec<String> {
    [
        ("enabled", previous.enabled != next.enabled),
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
    ]
    .into_iter()
    .filter(|(_, changed)| *changed)
    .map(|(name, _)| name.to_owned())
    .collect()
}

/// Validation for one proposed settings document. Types the serde deserializer
/// cannot express (https-only URLs, IANA zone, HH:mm, bounds) are checked here;
/// violations produce a stable 400, never a partial write.
fn validate_settings(s: &BriefingSettings) -> Result<(), &'static str> {
    s.zone().map_err(|_| "timezone must be an IANA zone")?;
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

/// Whether `now_ms` sits inside the settings' quiet window. Unreadable settings are an error, so
/// the caller decides what that means.
pub(in crate::desktop_chat) fn quiet_now(
    settings: &BriefingSettings,
    now_ms: i64,
) -> Result<bool, StoreError> {
    let tz = settings
        .zone()
        .map_err(|_| StoreError("invalid briefing timezone"))?;
    let local =
        schedule::local_now(now_ms, &tz).map_err(|_| StoreError("invalid clock reading"))?;
    let start = schedule::parse_hh_mm(&settings.quiet_start)
        .map_err(|_| StoreError("invalid quiet start"))?;
    let end =
        schedule::parse_hh_mm(&settings.quiet_end).map_err(|_| StoreError("invalid quiet end"))?;
    Ok(schedule::in_quiet(&local, start, end))
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
