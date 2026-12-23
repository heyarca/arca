//! The agent loop's durable queue: what happened that Arca may speak about, and what it said.
//! An event's id names the thing that happened (`recording:<id>:notes`, `morning:<date>`), so
//! queueing it twice is one event. A message and the events it tells are settled in one
//! transaction: a crash before it leaves the events waiting, a crash after it cannot say them again.
use super::store::{Store, StoreError, StoreResult};
use rusqlite::{OptionalExtension, params};

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS arca_events (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        subject TEXT NOT NULL,
        status TEXT NOT NULL CHECK (status IN ('waiting','said','quiet','dropped')),
        reason TEXT,
        attempts INTEGER NOT NULL DEFAULT 0,
        retry_at INTEGER NOT NULL DEFAULT 0,
        message_id TEXT,
        created_at INTEGER NOT NULL,
        settled_at INTEGER
    ) STRICT;
    CREATE INDEX IF NOT EXISTS arca_events_waiting ON arca_events (status, created_at);
    CREATE TABLE IF NOT EXISTS arca_messages (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL,
        reasons TEXT NOT NULL,
        markdown TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        carried_by TEXT
    ) STRICT;
    CREATE INDEX IF NOT EXISTS arca_messages_thread ON arca_messages (thread, created_at);
    CREATE TABLE IF NOT EXISTS arca_loop (
        key TEXT PRIMARY KEY,
        value INTEGER NOT NULL
    ) STRICT;";

const FAILED: StoreError = StoreError("cannot use the event queue");
/// Messages a view shows; older ones stay in the database.
const SHOWN: i64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop_chat) enum EventKind {
    Recording,
    Morning,
    Deadline,
    Task,
}

impl EventKind {
    pub(in crate::desktop_chat) fn as_str(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Morning => "morning",
            Self::Deadline => "deadline",
            Self::Task => "task",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "recording" => Self::Recording,
            "morning" => Self::Morning,
            "deadline" => Self::Deadline,
            "task" => Self::Task,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub(in crate::desktop_chat) struct Event {
    pub id: String,
    pub kind: EventKind,
    /// The recording, local date or task the event is about.
    pub subject: String,
    pub status: String,
    pub reason: Option<String>,
    pub attempts: i64,
    pub message_id: Option<String>,
    pub created_at: i64,
    pub settled_at: Option<i64>,
}

/// A message Arca started. It lives here and not in the engine, because it is written without
/// tools by a call that has no thread; the main chat's view shows it in its place.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::desktop_chat) struct ArcaMessage {
    pub id: String,
    pub thread: String,
    /// JSON of `blocks::Reason`: the line above the message.
    pub reasons: String,
    pub markdown: String,
    pub created_at: i64,
    /// The person's message that carried this one to the agent, so it knows what it said.
    pub carried_by: Option<String>,
}

/// What a message told, recorded with it so a later one does not repeat it.
#[derive(Debug, Default, Clone)]
pub(in crate::desktop_chat) struct Told {
    /// Commitments with the due date they were told with; a changed date can be told again.
    pub deadlines: Vec<(String, String)>,
    /// Silence and fading use a signal timestamp, independent of the deadline.
    pub signals: Vec<(String, String)>,
    /// Fingerprints of web pages and memories.
    pub content: Vec<String>,
}

const COLUMNS: &str =
    "id, kind, subject, status, reason, attempts, message_id, created_at, settled_at";

fn event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Event>> {
    let kind: String = row.get(1)?;
    let Some(kind) = EventKind::parse(&kind) else {
        return Ok(None);
    };
    Ok(Some(Event {
        id: row.get(0)?,
        kind,
        subject: row.get(2)?,
        status: row.get(3)?,
        reason: row.get(4)?,
        attempts: row.get(5)?,
        message_id: row.get(6)?,
        created_at: row.get(7)?,
        settled_at: row.get(8)?,
    }))
}

fn message(row: &rusqlite::Row<'_>) -> rusqlite::Result<ArcaMessage> {
    Ok(ArcaMessage {
        id: row.get(0)?,
        thread: row.get(1)?,
        reasons: row.get(2)?,
        markdown: row.get(3)?,
        created_at: row.get(4)?,
        carried_by: row.get(5)?,
    })
}

impl Store {
    /// Queues an event once; false when it was already known, told or not.
    pub(in crate::desktop_chat) fn add_event(
        &mut self,
        id: &str,
        kind: EventKind,
        subject: &str,
        now: i64,
    ) -> StoreResult<bool> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO arca_events (id, kind, subject, status, created_at)
                 VALUES (?1, ?2, ?3, 'waiting', ?4)",
                params![id, kind.as_str(), subject, now],
            )
            .map(|added| added == 1)
            .map_err(|_| FAILED)
    }

    pub(in crate::desktop_chat) fn event(&self, id: &str) -> StoreResult<Option<Event>> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM arca_events WHERE id = ?1"),
                [id],
                event,
            )
            .optional()
            .map(Option::flatten)
            .map_err(|_| FAILED)
    }

    fn events(&self, rest: &str, bind: impl rusqlite::Params) -> StoreResult<Vec<Event>> {
        self.conn
            .prepare(&format!("SELECT {COLUMNS} FROM arca_events {rest}"))
            .map_err(|_| FAILED)?
            .query_map(bind, event)
            .map_err(|_| FAILED)?
            .filter_map(rusqlite::Result::transpose)
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| FAILED)
    }

    /// Events nobody has heard about yet, oldest first, once their retry pause is over.
    pub(in crate::desktop_chat) fn waiting_events(&self, now: i64) -> StoreResult<Vec<Event>> {
        self.events(
            "WHERE status = 'waiting' AND retry_at <= ?1 ORDER BY created_at, id",
            [now],
        )
    }

    /// The newest events with how each ended, for Settings.
    pub(in crate::desktop_chat) fn recent_events(&self, limit: i64) -> StoreResult<Vec<Event>> {
        self.events("ORDER BY created_at DESC, id LIMIT ?1", [limit])
    }

    /// Counts a try before the model is called, so a crash cannot lose count.
    pub(in crate::desktop_chat) fn count_try(&mut self, ids: &[String]) -> StoreResult<()> {
        self.each(ids, |tx, id| {
            tx.execute(
                "UPDATE arca_events SET attempts = attempts + 1 WHERE id = ?1 AND status = 'waiting'",
                [id],
            )
        })
    }

    /// Takes the counted try back: no model was asked, or the person spoke first.
    pub(in crate::desktop_chat) fn give_back(&mut self, ids: &[String]) -> StoreResult<()> {
        self.each(ids, |tx, id| {
            tx.execute(
                "UPDATE arca_events SET attempts = MAX(attempts - 1, 0) WHERE id = ?1 AND status = 'waiting'",
                [id],
            )
        })
    }

    pub(in crate::desktop_chat) fn retry_events(
        &mut self,
        ids: &[String],
        reason: &str,
        retry_at: i64,
    ) -> StoreResult<()> {
        self.each(ids, |tx, id| {
            tx.execute(
                "UPDATE arca_events SET reason = ?2, retry_at = ?3 WHERE id = ?1 AND status = 'waiting'",
                params![id, reason, retry_at],
            )
        })
    }

    /// Ends events without a message: "quiet" (nothing worth saying) or "dropped".
    pub(in crate::desktop_chat) fn end_events(
        &mut self,
        ids: &[String],
        status: &str,
        reason: &str,
        now: i64,
    ) -> StoreResult<()> {
        self.each(ids, |tx, id| {
            tx.execute(
                "UPDATE arca_events SET status = ?2, reason = ?3, settled_at = ?4
                 WHERE id = ?1 AND status = 'waiting'",
                params![id, status, reason, now],
            )
        })
    }

    fn each(
        &mut self,
        ids: &[String],
        run: impl Fn(&rusqlite::Transaction<'_>, &str) -> rusqlite::Result<usize>,
    ) -> StoreResult<()> {
        let tx = self.conn.transaction().map_err(|_| FAILED)?;
        for id in ids {
            run(&tx, id).map_err(|_| FAILED)?;
        }
        tx.commit().map_err(|_| FAILED)
    }

    /// Posts a message and settles the events it tells, all or nothing. False when any of them was
    /// settled meanwhile: that message is already out, or nobody wants it any more.
    pub(in crate::desktop_chat) fn say(
        &mut self,
        message: &ArcaMessage,
        events: &[String],
        told: &Told,
    ) -> StoreResult<bool> {
        let tx = self.conn.transaction().map_err(|_| FAILED)?;
        for id in events {
            let settled = tx
                .execute(
                    "UPDATE arca_events SET status = 'said', reason = NULL, message_id = ?2, settled_at = ?3
                     WHERE id = ?1 AND status = 'waiting'",
                    params![id, message.id, message.created_at],
                )
                .map_err(|_| FAILED)?;
            if settled != 1 {
                return Ok(false);
            }
        }
        let added = tx
            .execute(
                "INSERT OR IGNORE INTO arca_messages (id, thread, reasons, markdown, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    message.id,
                    message.thread,
                    message.reasons,
                    message.markdown,
                    message.created_at
                ],
            )
            .map_err(|_| FAILED)?;
        if added != 1 {
            return Ok(false);
        }
        record(&tx, told, &message.id, message.created_at).map_err(|_| FAILED)?;
        tx.commit().map_err(|_| FAILED)?;
        Ok(true)
    }

    /// Records what a quiet turn looked at, so the same deadline does not ask again tomorrow.
    pub(in crate::desktop_chat) fn note_told(
        &mut self,
        told: &Told,
        by: &str,
        now: i64,
    ) -> StoreResult<()> {
        let tx = self.conn.transaction().map_err(|_| FAILED)?;
        record(&tx, told, by, now).map_err(|_| FAILED)?;
        tx.commit().map_err(|_| FAILED)
    }

    /// The messages Arca started in a chat, oldest first.
    pub(in crate::desktop_chat) fn arca_messages(
        &self,
        thread: &str,
    ) -> StoreResult<Vec<ArcaMessage>> {
        let mut rows = self
            .conn
            .prepare(
                "SELECT id, thread, reasons, markdown, created_at, carried_by FROM arca_messages
                 WHERE thread = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
            )
            .map_err(|_| FAILED)?
            .query_map(params![thread, SHOWN], message)
            .map_err(|_| FAILED)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| FAILED)?;
        rows.reverse();
        Ok(rows)
    }

    /// Marks messages as told to the agent with the person's message `by`. One whose earlier
    /// carrier was taken back is carried again.
    pub(in crate::desktop_chat) fn carry(&mut self, ids: &[String], by: &str) -> StoreResult<()> {
        self.each(ids, |tx, id| {
            tx.execute(
                "UPDATE arca_messages SET carried_by = ?2 WHERE id = ?1",
                params![id, by],
            )
        })
    }

    pub(in crate::desktop_chat) fn forget_chat(&mut self, thread: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM arca_messages WHERE thread = ?1", [thread])
            .map(|_| ())
            .map_err(|_| FAILED)
    }

    /// When the newest told morning was, so the next one starts there.
    pub(in crate::desktop_chat) fn last_morning(&self) -> StoreResult<Option<i64>> {
        self.conn
            .query_row(
                "SELECT MAX(settled_at) FROM arca_events
                 WHERE kind = 'morning' AND status IN ('said','quiet')",
                [],
                |r| r.get(0),
            )
            .map_err(|_| FAILED)
    }

    /// When this profile's loop first ran. Nothing older is news.
    pub(in crate::desktop_chat) fn baseline(&mut self, now: i64) -> StoreResult<i64> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO arca_loop (key, value) VALUES ('baseline', ?1)",
                [now],
            )
            .map_err(|_| FAILED)?;
        self.conn
            .query_row(
                "SELECT value FROM arca_loop WHERE key = 'baseline'",
                [],
                |r| r.get(0),
            )
            .map_err(|_| FAILED)
    }
}

fn record(tx: &rusqlite::Transaction<'_>, told: &Told, by: &str, now: i64) -> rusqlite::Result<()> {
    // A quiet draft never asked the person whether to drop a promise.
    let signals = told.signals.iter().filter(|_| by != "quiet");
    for (promise, due) in told.deadlines.iter().chain(signals) {
        tx.execute(
            "INSERT OR IGNORE INTO briefing_dedup (promise_id, due_revision, slot, recorded_at) VALUES (?1, ?2, ?3, ?4)",
            params![promise, due, by, now],
        )?;
    }
    for fingerprint in &told.content {
        tx.execute(
            "INSERT OR IGNORE INTO briefing_content (fingerprint, slot, recorded_at) VALUES (?1, ?2, ?3)",
            params![fingerprint, by, now],
        )?;
    }
    Ok(())
}
