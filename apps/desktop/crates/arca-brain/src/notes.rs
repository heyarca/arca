//! Notes the user writes in Memory ("내 메모"): one markdown document per note, saved as they type.
//!
//! The note row holds the latest text only. Search and the rest of the Brain see a note through
//! an event plus a search document, written when the note settles (a pause or leaving it), not on
//! every keystroke: `index_note` revokes the previous revision's event, so search, Biography and
//! entity pages always cite the current text. The table is created on open with
//! `CREATE TABLE IF NOT EXISTS`, so no schema version step is needed.

use crate::{
    BrainError, BrainStore, Commit, EventChannel, EventTrust, NewEvent, NewSearchDoc,
    PromiseStatus, promises::fetch_promise_tx,
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

pub(crate) const NOTES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS notes (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  markdown TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  -- The event that indexes the current revision, and the hash it indexed.
  event_id TEXT REFERENCES events(id),
  indexed_hash TEXT,
  -- What the sorter said, as JSON: kind, title, tags, links, todos, state.
  sorting TEXT CHECK(sorting IS NULL OR json_valid(sorting))
) STRICT;
CREATE INDEX IF NOT EXISTS notes_by_update ON notes(updated_at DESC);
";

/// The longest note the store accepts, in bytes (pasted images ride inline as data URLs).
pub const NOTE_MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub title: String,
    pub markdown: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(skip)]
    pub event_id: Option<String>,
    #[serde(skip)]
    pub indexed_hash: Option<String>,
    pub sorting: Option<Value>,
}

/// The first line that says something, without markdown markers, at most 80 characters.
pub fn note_title(markdown: &str) -> String {
    let line = markdown
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches(['#', '>', '-', '*', '+'])
                .trim_start()
                .trim_start_matches("[ ]")
                .trim_start_matches("[x]")
                .trim()
        })
        .find(|l| {
            !l.is_empty() && !l.starts_with("```") && !l.starts_with("<") && !l.starts_with("![")
        })
        .unwrap_or("");
    let line = line.replace("**", "").replace('`', "");
    line.chars().take(80).collect::<String>().trim().to_owned()
}

/// Text worth searching: no images (data URLs are huge), no HTML tags.
pub fn note_search_text(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len().min(64 * 1024));
    for line in markdown.lines() {
        let line = line.trim();
        if line.starts_with("![") || line.starts_with('<') && line.ends_with('>') {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

fn note_from_row(row: &rusqlite::Row<'_>) -> Result<Note, rusqlite::Error> {
    let sorting: Option<String> = row.get("sorting")?;
    Ok(Note {
        id: row.get("id")?,
        title: row.get("title")?,
        markdown: row.get("markdown")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        event_id: row.get("event_id")?,
        indexed_hash: row.get("indexed_hash")?,
        sorting: sorting.and_then(|s| serde_json::from_str(&s).ok()),
    })
}

const NOTE_COLUMNS: &str =
    "id, title, markdown, created_at, updated_at, event_id, indexed_hash, sorting";

fn valid_id(id: &str) -> Result<(), BrainError> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(BrainError::Invalid(
            "note id must be 1 to 64 letters, digits or -".into(),
        ));
    }
    Ok(())
}

impl BrainStore {
    /// Save the latest text of a note, creating it on the first save. Returns the stored note.
    pub fn save_note(&self, id: &str, markdown: &str, now: i64) -> Result<Note, BrainError> {
        valid_id(id)?;
        if markdown.len() > NOTE_MAX_BYTES {
            return Err(BrainError::Invalid("note is too large".into()));
        }
        let title = note_title(markdown);
        self.with_tx(|tx, _| {
            tx.execute(
                "INSERT INTO notes (id, title, markdown, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT(id) DO UPDATE SET title = ?2, markdown = ?3, updated_at = ?4
                 WHERE notes.markdown <> ?3",
                params![id, title, markdown, now],
            )?;
            tx.query_row(
                &format!("SELECT {NOTE_COLUMNS} FROM notes WHERE id = ?1"),
                [id],
                note_from_row,
            )
            .map_err(BrainError::from)
        })
    }

    pub fn get_note(&self, id: &str) -> Result<Note, BrainError> {
        self.with_tx(|tx, _| {
            tx.query_row(
                &format!("SELECT {NOTE_COLUMNS} FROM notes WHERE id = ?1"),
                [id],
                note_from_row,
            )
            .optional()?
            .ok_or_else(|| BrainError::NotFound(format!("note {id}")))
        })
    }

    /// Every note, last edited first.
    pub fn list_notes(&self) -> Result<Vec<Note>, BrainError> {
        self.with_tx(|tx, _| {
            let rows = tx
                .prepare(&format!(
                    "SELECT {NOTE_COLUMNS} FROM notes ORDER BY updated_at DESC, id"
                ))?
                .query_map([], note_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Delete a note and hide its indexed revision (and the sorter's event) from every derived read.
    pub fn delete_note(&self, commit: &Commit, id: &str) -> Result<(), BrainError> {
        let note = match self.get_note(id) {
            Ok(note) => note,
            Err(BrainError::NotFound(_)) => return Ok(()),
            Err(e) => return Err(e),
        };
        let sort_event = note
            .sorting
            .as_ref()
            .and_then(|s| s["eventId"].as_str().map(str::to_owned));
        for (i, event) in note.event_id.iter().chain(sort_event.iter()).enumerate() {
            let c = Commit::new(
                &commit.device_id,
                format!("{}:{i}", commit.command_id),
                &commit.request_hash,
            );
            self.revoke_event(&c, event)?;
        }
        self.with_tx(|tx, _| {
            tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Put the note's current text into search as one event. Unchanged text is a no-op; a new
    /// revision revokes the previous one. Returns the current event id, None for an empty note.
    pub fn index_note(&self, id: &str, hash: &str) -> Result<Option<String>, BrainError> {
        let note = self.get_note(id)?;
        if note.indexed_hash.as_deref() == Some(hash) {
            return Ok(note.event_id);
        }
        let text = note_search_text(&note.markdown);
        if text.is_empty() {
            return Ok(None);
        }
        // The edit time keeps a revision new even when the text returns to an earlier one, whose
        // event is already revoked.
        let revision = format!("{hash}:{}", note.updated_at);
        let key = format!("note\u{1f}{id}\u{1f}{revision}");
        let event = self
            .record_event(
                &Commit::new("desktop-notes", format!("event:{key}"), hash),
                NewEvent {
                    channel: EventChannel::User,
                    source_account: "desktop-note".into(),
                    source_object: id.into(),
                    source_revision: revision.clone(),
                    segment_key: "note".into(),
                    thread_key: None,
                    occurred_at: note.created_at,
                    trust: EventTrust::Direct,
                    source_ref: json!({"origin": "note", "noteId": id, "title": note.title}),
                    content_hash: hash.into(),
                },
            )?
            .value
            .id;
        self.add_search_doc(
            &Commit::new("desktop-notes", format!("doc:{key}"), hash),
            NewSearchDoc {
                event_id: event.clone(),
                span_key: "body".into(),
                normalized_text: text,
            },
        )?;
        if let Some(previous) = note.event_id.filter(|e| e != &event) {
            self.revoke_event(
                &Commit::new("desktop-notes", format!("revoke:{key}"), hash),
                &previous,
            )?;
        }
        self.with_tx(|tx, _| {
            tx.execute(
                "UPDATE notes SET event_id = ?2, indexed_hash = ?3 WHERE id = ?1",
                params![id, event, hash],
            )?;
            Ok(())
        })?;
        Ok(Some(event))
    }

    /// Note ids whose current text matches the query, best first.
    pub fn search_notes(&self, query: &str) -> Result<Vec<String>, BrainError> {
        let mut ids = Vec::new();
        for hit in self.search_documents(query)? {
            let event = self.get_event(&hit.event_id)?;
            if event.source_ref["origin"] != "note" {
                continue;
            }
            if let Some(id) = event.source_ref["noteId"].as_str()
                && !ids.iter().any(|known| known == id)
            {
                ids.push(id.to_owned());
            }
        }
        Ok(ids)
    }

    pub fn set_note_sorting(&self, id: &str, sorting: &Value) -> Result<(), BrainError> {
        let text = serde_json::to_string(sorting)?;
        self.with_tx(|tx, _| {
            let changed = tx.execute(
                "UPDATE notes SET sorting = ?2 WHERE id = ?1",
                params![id, text],
            )?;
            if changed == 0 {
                return Err(BrainError::NotFound(format!("note {id}")));
            }
            Ok(())
        })
    }

    /// Take back an open promise nobody has acted on (an undone suggestion). The ledger has no
    /// "withdrawn" status, so the promise and its single history row go, as an entity merge does.
    /// A promise that was done, broken or snoozed is kept and reported as `false`.
    pub fn withdraw_promise(&self, id: &str) -> Result<bool, BrainError> {
        self.with_tx(|tx, context| {
            let Some(promise) = fetch_promise_tx(tx, id)? else {
                return Ok(false);
            };
            if promise.status != PromiseStatus::Open {
                return Ok(false);
            }
            let rows: i64 = tx.query_row(
                "SELECT count(*) FROM promise_history WHERE promise_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            if rows != 1 {
                return Ok(false);
            }
            tx.execute("DELETE FROM promise_history WHERE promise_id = ?1", [id])?;
            tx.execute("DELETE FROM promises WHERE id = ?1", [id])?;
            context.touch(&promise.promisor_id);
            context.touch(&promise.beneficiary_id);
            Ok(true)
        })
    }
}
