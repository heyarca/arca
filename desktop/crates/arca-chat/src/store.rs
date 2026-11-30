//! SQLite persistence for chat threads. One connection behind a mutex, WAL mode,
//! foreign keys on, schema versioned with `user_version`. Every method is blocking;
//! callers reach them through `tokio::task::spawn_blocking`.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::ChatError;

/// A thread title is the first line of its first user message, cut here.
pub const TITLE_MAX_CHARS: usize = 60;

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS chat_threads (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES chat_threads(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    markdown TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_chat_messages_thread ON chat_messages(thread_id, created_at);
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ChatRole {
    User,
    Assistant,
}

impl ChatRole {
    pub(crate) fn stored(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }

    fn loaded(raw: &str) -> Option<Self> {
        match raw {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub role: ChatRole,
    pub markdown: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ChatThread {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<ChatMessage>,
}

/// The stored title for a first user message: its first non-empty line, cut at
/// `TITLE_MAX_CHARS` characters on a char boundary. Empty text keeps an empty title.
pub fn thread_title(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= TITLE_MAX_CHARS {
        return line.to_owned();
    }
    let mut cut = TITLE_MAX_CHARS;
    while !line.is_char_boundary(cut) {
        cut -= 1;
    }
    line[..cut].to_owned()
}

fn timestamp() -> Result<String, ChatError> {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .map_err(|_| ChatError::Persistence)
}

fn lock(connection: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    connection.lock().unwrap_or_else(PoisonError::into_inner)
}

fn thread_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatThread> {
    Ok(ChatThread {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        messages: Vec::new(),
    })
}

fn message_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatMessage> {
    let role: String = row.get(1)?;
    Ok(ChatMessage {
        id: row.get(0)?,
        role: ChatRole::loaded(&role).ok_or(rusqlite::Error::InvalidColumnType(
            1,
            "role".into(),
            rusqlite::types::Type::Text,
        ))?,
        markdown: row.get(2)?,
        created_at: row.get(3)?,
    })
}

fn messages_of(connection: &Connection, thread_id: &str) -> Result<Vec<ChatMessage>, ChatError> {
    let mut statement = connection
        .prepare(
            "SELECT id, role, markdown, created_at FROM chat_messages
             WHERE thread_id = ?1 ORDER BY created_at, rowid",
        )
        .map_err(ChatError::from)?;
    statement
        .query_map(params![thread_id], message_row)
        .map_err(ChatError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(ChatError::from)
}

pub struct ChatStore {
    connection: Mutex<Connection>,
}

impl ChatStore {
    /// Opens (and migrates) the chat database at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ChatError> {
        Self::init(Connection::open(path).map_err(ChatError::from)?)
    }

    pub fn open_in_memory() -> Result<Self, ChatError> {
        Self::init(Connection::open_in_memory().map_err(ChatError::from)?)
    }

    fn init(connection: Connection) -> Result<Self, ChatError> {
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(ChatError::from)?;
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(ChatError::from)?;
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(ChatError::from)?;
        if version < SCHEMA_VERSION {
            connection.execute_batch(SCHEMA).map_err(ChatError::from)?;
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(ChatError::from)?;
        }
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn create_thread(&self, title: &str) -> Result<ChatThread, ChatError> {
        let now = timestamp()?;
        let thread = ChatThread {
            id: Uuid::new_v4().to_string(),
            title: title.to_owned(),
            created_at: now.clone(),
            updated_at: now,
            messages: Vec::new(),
        };
        let connection = lock(&self.connection);
        connection
            .execute(
                "INSERT INTO chat_threads (id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
                params![thread.id, thread.title, thread.created_at, thread.updated_at],
            )
            .map_err(ChatError::from)?;
        Ok(thread)
    }

    /// Newest threads first, each with its full message history.
    pub fn list_threads(&self) -> Result<Vec<ChatThread>, ChatError> {
        let connection = lock(&self.connection);
        let mut statement = connection
            .prepare(
                "SELECT id, title, created_at, updated_at FROM chat_threads
                 ORDER BY updated_at DESC, rowid DESC",
            )
            .map_err(ChatError::from)?;
        let mut threads = statement
            .query_map([], thread_row)
            .map_err(ChatError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(ChatError::from)?;
        drop(statement);
        for thread in &mut threads {
            thread.messages = messages_of(&connection, &thread.id)?;
        }
        Ok(threads)
    }

    pub fn read_thread(&self, id: &str) -> Result<Option<ChatThread>, ChatError> {
        let connection = lock(&self.connection);
        let thread = connection
            .query_row(
                "SELECT id, title, created_at, updated_at FROM chat_threads WHERE id = ?1",
                params![id],
                thread_row,
            )
            .optional()
            .map_err(ChatError::from)?;
        match thread {
            Some(mut thread) => {
                thread.messages = messages_of(&connection, id)?;
                Ok(Some(thread))
            }
            None => Ok(None),
        }
    }

    /// Deletes a thread and, through the foreign key, its messages. Reports
    /// whether a thread was deleted.
    pub fn delete_thread(&self, id: &str) -> Result<bool, ChatError> {
        let connection = lock(&self.connection);
        let deleted = connection
            .execute("DELETE FROM chat_threads WHERE id = ?1", params![id])
            .map_err(ChatError::from)?;
        Ok(deleted > 0)
    }

    /// Appends one message, touches the thread, and names the thread after its
    /// first user message. Fails when the thread does not exist.
    pub fn append_message(
        &self,
        thread_id: &str,
        role: ChatRole,
        markdown: &str,
    ) -> Result<ChatMessage, ChatError> {
        let now = timestamp()?;
        let message = ChatMessage {
            id: Uuid::new_v4().to_string(),
            role,
            markdown: markdown.to_owned(),
            created_at: now,
        };
        let mut connection = lock(&self.connection);
        let transaction = connection.transaction().map_err(ChatError::from)?;
        let known: bool = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_threads WHERE id = ?1)",
                params![thread_id],
                |row| row.get(0),
            )
            .map_err(ChatError::from)?;
        if !known {
            return Err(ChatError::NotFound);
        }
        transaction
            .execute(
                "INSERT INTO chat_messages (id, thread_id, role, markdown, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    message.id,
                    thread_id,
                    message.role.stored(),
                    message.markdown,
                    message.created_at
                ],
            )
            .map_err(ChatError::from)?;
        transaction
            .execute(
                "UPDATE chat_threads SET updated_at = ?2 WHERE id = ?1",
                params![thread_id, message.created_at],
            )
            .map_err(ChatError::from)?;
        if role == ChatRole::User {
            let earlier: i64 = transaction
                .query_row(
                    "SELECT COUNT(*) FROM chat_messages
                     WHERE thread_id = ?1 AND role = 'user' AND created_at < ?2",
                    params![thread_id, message.created_at],
                    |row| row.get(0),
                )
                .map_err(ChatError::from)?;
            if earlier == 0 {
                transaction
                    .execute(
                        "UPDATE chat_threads SET title = ?2 WHERE id = ?1 AND title = ''",
                        params![thread_id, thread_title(markdown)],
                    )
                    .map_err(ChatError::from)?;
            }
        }
        transaction.commit().map_err(ChatError::from)?;
        Ok(message)
    }
}
