//! What the import has already brought in, so a second run skips unchanged files and an
//! interrupted one picks up where it stopped. A small SQLite file next to the Brain; the Brain
//! itself stays the only place the text lives.

use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, sync::Mutex};

/// Shorter documents are searchable but not worth a model call.
pub const MIN_EXTRACT_CHARS: i64 = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// `<source>\u{1f}<object>`: one row per file, note or Slack conversation day.
    pub key: String,
    pub source: String,
    /// The Brain event this revision of the document lives in.
    pub event: String,
    /// Cheap change detector the source can compute without reading (modified time and size).
    pub rev: String,
    /// Hash of the stored text, so a touched but unchanged file keeps its event.
    pub hash: String,
    pub mtime: i64,
    pub chars: i64,
    pub extracted: bool,
    pub title: String,
}

pub struct Ledger(Mutex<Connection>);

impl Ledger {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS docs(
               key TEXT PRIMARY KEY, source TEXT NOT NULL, event TEXT NOT NULL, rev TEXT NOT NULL,
               hash TEXT NOT NULL, mtime INTEGER NOT NULL, chars INTEGER NOT NULL,
               extracted INTEGER NOT NULL DEFAULT 0, title TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS docs_pending ON docs(extracted, mtime);",
        )?;
        Ok(Self(Mutex::new(db)))
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, key: &str) -> Option<Row> {
        self.db()
            .query_row(
                "SELECT key, source, event, rev, hash, mtime, chars, extracted, title FROM docs WHERE key=?1",
                [key],
                from_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn put(&self, r: &Row) -> rusqlite::Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO docs(key, source, event, rev, hash, mtime, chars, extracted, title)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![r.key, r.source, r.event, r.rev, r.hash, r.mtime, r.chars, r.extracted, r.title],
        )?;
        Ok(())
    }

    pub fn mark_extracted(&self, key: &str) {
        let _ = self
            .db()
            .execute("UPDATE docs SET extracted=1 WHERE key=?1", [key]);
    }

    /// The next documents to read for people, projects and decisions: newest first.
    pub fn pending(&self, sources: &[String], limit: usize) -> Vec<Row> {
        let db = self.db();
        let Ok(mut st) = db.prepare(
            "SELECT key, source, event, rev, hash, mtime, chars, extracted, title FROM docs
             WHERE extracted=0 AND chars>=?1 ORDER BY mtime DESC, key",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map([MIN_EXTRACT_CHARS], from_row) else {
            return Vec::new();
        };
        rows.flatten()
            .filter(|r| sources.contains(&r.source))
            .take(limit)
            .collect()
    }

    /// `(documents indexed, documents still waiting for extraction)` for these sources.
    pub fn counts(&self, sources: &[String]) -> (usize, usize) {
        let db = self.db();
        let Ok(mut st) = db.prepare("SELECT source, extracted, chars FROM docs") else {
            return (0, 0);
        };
        let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) else {
            return (0, 0);
        };
        rows.flatten().filter(|(s, ..)| sources.contains(s)).fold(
            (0, 0),
            |(all, pending), (_, done, chars)| {
                (
                    all + 1,
                    pending + usize::from(!done && chars >= MIN_EXTRACT_CHARS),
                )
            },
        )
    }
}

fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        key: r.get(0)?,
        source: r.get(1)?,
        event: r.get(2)?,
        rev: r.get(3)?,
        hash: r.get(4)?,
        mtime: r.get(5)?,
        chars: r.get(6)?,
        extracted: r.get(7)?,
        title: r.get(8)?,
    })
}
