//! SQLite persistence for the memory graph. One connection behind a mutex, WAL mode,
//! foreign keys on, schema versioned with `user_version`. Every method is blocking and
//! reached through `tokio::task::spawn_blocking` from the Tauri commands.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{
    MemoryEdge, MemoryError, MemoryGraph, MemoryLink, MemoryNode, MemoryNodeKind, NewMemoryNode,
    now_timestamp,
};

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE memory_nodes (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'manual',
    created_at TEXT NOT NULL
);

CREATE TABLE memory_edges (
    id TEXT PRIMARY KEY,
    node_a TEXT NOT NULL REFERENCES memory_nodes(id) ON DELETE CASCADE,
    node_b TEXT NOT NULL REFERENCES memory_nodes(id) ON DELETE CASCADE,
    strength REAL NOT NULL DEFAULT 0.5,
    is_insight INTEGER NOT NULL DEFAULT 0,
    insight_text TEXT
);

CREATE INDEX idx_memory_edges_node_a ON memory_edges(node_a);
CREATE INDEX idx_memory_edges_node_b ON memory_edges(node_b);
CREATE INDEX idx_memory_nodes_created_at ON memory_nodes(created_at);
"#;

/// The device-local memory graph. Clone the handle to share one store.
#[derive(Clone)]
pub struct MemoryStore {
    connection: Arc<Mutex<Connection>>,
}

// rusqlite::Connection has no Debug; the store prints as an opaque handle.
impl std::fmt::Debug for MemoryStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("MemoryStore")
    }
}

impl MemoryStore {
    /// Opens (and creates) the store file, running migrations when needed.
    pub fn open(path: &Path) -> Result<Self, MemoryError> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory).map_err(|_| MemoryError::Store)?;
        }
        let mut connection = Connection::open(path).map_err(|_| MemoryError::Store)?;
        let _: String = connection
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(|_| MemoryError::Store)?;
        connection
            .execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|_| MemoryError::Store)?;
        migrate(&mut connection)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    /// An unnamed in-memory store for tests.
    pub fn open_in_memory() -> Result<Self, MemoryError> {
        let mut connection = Connection::open_in_memory().map_err(|_| MemoryError::Store)?;
        connection
            .execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|_| MemoryError::Store)?;
        migrate(&mut connection)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    /// Every memory, newest first, with the links between them.
    pub fn list(&self) -> Result<MemoryGraph, MemoryError> {
        let connection = self.lock();
        let nodes = read_nodes(&connection, "ORDER BY created_at DESC, id")?;
        let edges = read_edges(&connection)?;
        Ok(MemoryGraph { nodes, edges })
    }

    /// Records one memory and returns the stored row.
    pub fn add(&self, memory: NewMemoryNode) -> Result<MemoryNode, MemoryError> {
        memory.validate()?;
        let node = MemoryNode {
            id: uuid::Uuid::new_v4().to_string(),
            label: memory.label.trim().to_owned(),
            kind: memory.kind,
            created_at: now_timestamp(),
            source: memory.source.trim().to_owned(),
            text: memory.text,
        };
        let connection = self.lock();
        connection
            .execute(
                "INSERT INTO memory_nodes (id, label, kind, text, source, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    node.id,
                    node.label,
                    encode_kind(node.kind),
                    node.text,
                    node.source,
                    node.created_at,
                ],
            )
            .map_err(|_| MemoryError::Store)?;
        Ok(node)
    }

    /// Forgets one memory and its links. True when a memory was deleted.
    pub fn forget(&self, id: &str) -> Result<bool, MemoryError> {
        let connection = self.lock();
        let deleted = connection
            .execute("DELETE FROM memory_nodes WHERE id = ?1", params![id])
            .map_err(|_| MemoryError::Store)?;
        Ok(deleted > 0)
    }

    /// Memories whose label or body contains the query, case-sensitive for
    /// ASCII (SQLite LIKE is case-insensitive only there). An empty query matches nothing.
    pub fn search(&self, query: &str) -> Result<Vec<MemoryNode>, MemoryError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let connection = self.lock();
        let sql = format!(
            "SELECT {NODE_COLUMNS} FROM memory_nodes
             WHERE label LIKE ?1 ESCAPE '\\' OR text LIKE ?1 ESCAPE '\\'
             ORDER BY created_at DESC, id"
        );
        let mut statement = connection.prepare(&sql).map_err(|_| MemoryError::Store)?;
        let rows = statement
            .query_map(params![pattern], row_node)
            .map_err(|_| MemoryError::Store)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| MemoryError::Store)?;
        Ok(rows)
    }

    /// Links two memories. The endpoints must exist and differ.
    pub fn link_nodes(&self, link: MemoryLink) -> Result<MemoryEdge, MemoryError> {
        link.validate()?;
        let mut connection = self.lock();
        let transaction = connection.transaction().map_err(|_| MemoryError::Store)?;
        let known = |id: &str| -> Result<bool, MemoryError> {
            Ok(transaction
                .query_row(
                    "SELECT 1 FROM memory_nodes WHERE id = ?1",
                    params![id],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|_| MemoryError::Store)?
                .is_some())
        };
        if !known(&link.node_a)? || !known(&link.node_b)? {
            return Err(MemoryError::UnknownNode);
        }
        let edge = MemoryEdge {
            id: uuid::Uuid::new_v4().to_string(),
            node_a: link.node_a,
            node_b: link.node_b,
            strength: link.strength,
            is_insight: link.is_insight,
            insight_text: link.insight_text,
        };
        transaction
            .execute(
                "INSERT INTO memory_edges (id, node_a, node_b, strength, is_insight, insight_text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    edge.id,
                    edge.node_a,
                    edge.node_b,
                    edge.strength,
                    edge.is_insight,
                    edge.insight_text,
                ],
            )
            .map_err(|_| MemoryError::Store)?;
        transaction.commit().map_err(|_| MemoryError::Store)?;
        Ok(edge)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection.lock().expect("memory store lock poisoned")
    }
}

fn migrate(connection: &mut Connection) -> Result<(), MemoryError> {
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|_| MemoryError::Store)?;
    match version {
        0 => {
            connection
                .execute_batch(SCHEMA)
                .map_err(|_| MemoryError::Store)?;
            connection
                .execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))
                .map_err(|_| MemoryError::Store)?;
        }
        SCHEMA_VERSION => {}
        _ => return Err(MemoryError::Store),
    }
    Ok(())
}

const NODE_COLUMNS: &str = "id, label, kind, text, source, created_at";

fn read_nodes(connection: &Connection, order_by: &str) -> Result<Vec<MemoryNode>, MemoryError> {
    let sql = format!("SELECT {NODE_COLUMNS} FROM memory_nodes {order_by}");
    let mut statement = connection.prepare(&sql).map_err(|_| MemoryError::Store)?;
    let rows = statement
        .query_map([], row_node)
        .map_err(|_| MemoryError::Store)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| MemoryError::Store)?;
    Ok(rows)
}

fn row_node(row: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryNode> {
    let kind: String = row.get(2)?;
    Ok(MemoryNode {
        id: row.get(0)?,
        label: row.get(1)?,
        kind: decode_kind(kind).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                "unknown memory node kind".into(),
            )
        })?,
        text: row.get(3)?,
        source: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn read_edges(connection: &Connection) -> Result<Vec<MemoryEdge>, MemoryError> {
    let mut statement = connection
        .prepare(
            "SELECT id, node_a, node_b, strength, is_insight, insight_text
             FROM memory_edges ORDER BY id",
        )
        .map_err(|_| MemoryError::Store)?;
    let rows = statement
        .query_map([], |row| {
            Ok(MemoryEdge {
                id: row.get(0)?,
                node_a: row.get(1)?,
                node_b: row.get(2)?,
                strength: row.get(3)?,
                is_insight: row.get::<_, i64>(4)? != 0,
                insight_text: row.get(5)?,
            })
        })
        .map_err(|_| MemoryError::Store)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| MemoryError::Store)?;
    Ok(rows)
}

fn encode_kind(kind: MemoryNodeKind) -> &'static str {
    match kind {
        MemoryNodeKind::User => "user",
        MemoryNodeKind::Preference => "preference",
        MemoryNodeKind::Project => "project",
        MemoryNodeKind::Fact => "fact",
        MemoryNodeKind::Insight => "insight",
        MemoryNodeKind::Session => "session",
    }
}

fn decode_kind(raw: String) -> Option<MemoryNodeKind> {
    match raw.as_str() {
        "user" => Some(MemoryNodeKind::User),
        "preference" => Some(MemoryNodeKind::Preference),
        "project" => Some(MemoryNodeKind::Project),
        "fact" => Some(MemoryNodeKind::Fact),
        "insight" => Some(MemoryNodeKind::Insight),
        "session" => Some(MemoryNodeKind::Session),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MemoryNodeKind::*;

    fn store() -> MemoryStore {
        MemoryStore::open_in_memory().expect("in-memory store")
    }

    fn node(kind: MemoryNodeKind, label: &str) -> NewMemoryNode {
        NewMemoryNode::new(label, kind)
            .with_source("chat")
            .with_text(format!("{label}\n\nFull memory body."))
    }

    #[test]
    fn add_and_list_round_trip_every_field() {
        let memory = store();
        let added = memory
            .add(node(Fact, "Jules works remotely").with_source("meeting"))
            .expect("add");
        assert_eq!(added.label, "Jules works remotely");
        assert_eq!(added.kind, Fact);
        assert_eq!(added.source, "meeting");
        assert_eq!(added.text, "Jules works remotely\n\nFull memory body.");
        assert!(!added.id.is_empty());
        assert!(!added.created_at.is_empty());

        let graph = memory.list().expect("list");
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0], added);
        assert!(graph.edges.is_empty());
    }

    #[test]
    fn a_blank_label_is_refused_and_labels_are_trimmed() {
        let memory = store();
        assert_eq!(
            memory.add(NewMemoryNode::new("   ", Fact)).unwrap_err(),
            MemoryError::BlankLabel
        );
        let added = memory
            .add(node(Project, "  Release planning  "))
            .expect("add");
        assert_eq!(added.label, "Release planning");
    }

    #[test]
    fn list_orders_newest_first() {
        let memory = store();
        let first = memory.add(node(Fact, "older")).expect("add");
        let second = memory.add(node(Fact, "newer")).expect("add");
        let graph = memory.list().expect("list");
        assert_eq!(
            graph
                .nodes
                .iter()
                .map(|node| node.id.as_str())
                .collect::<Vec<_>>(),
            [second.id.as_str(), first.id.as_str()]
        );
    }

    #[test]
    fn search_matches_label_and_body_and_escapes_like_patterns() {
        let memory = store();
        memory
            .add(node(Fact, "Mina reviews the draft"))
            .expect("add");
        memory
            .add(node(Project, "Release planning").with_text("Owner is Mina from platform."))
            .expect("add");
        memory.add(node(Fact, "Jules works remotely")).expect("add");

        let hit = |query: &str| {
            memory
                .search(query)
                .expect("search")
                .iter()
                .map(|node| node.label.clone())
                .collect::<Vec<_>>()
        };
        // Rows in the same timestamp bucket are tie-broken by id; compare as a set.
        let mut hits = hit("mina");
        hits.sort();
        assert_eq!(hits, ["Mina reviews the draft", "Release planning"]);
        assert_eq!(hit("draft"), ["Mina reviews the draft"]);
        assert!(hit("").is_empty());
        assert!(hit("   ").is_empty());
        assert!(hit("nonexistent").is_empty());
        // % and _ are literals, not patterns.
        memory.add(node(Fact, "100% done")).expect("add");
        assert_eq!(hit("% done"), ["100% done"]);
        assert!(hit("1__% done").is_empty());
    }

    #[test]
    fn link_nodes_requires_two_known_distinct_endpoints() {
        let memory = store();
        let a = memory.add(node(Insight, "decision")).expect("add");
        let b = memory.add(node(Session, "meeting")).expect("add");

        assert_eq!(
            memory
                .link_nodes(MemoryLink::between(&a.id, &a.id))
                .unwrap_err(),
            MemoryError::SelfLink
        );
        assert_eq!(
            memory
                .link_nodes(MemoryLink::between(&a.id, "missing"))
                .unwrap_err(),
            MemoryError::UnknownNode
        );
        assert_eq!(
            memory
                .link_nodes(MemoryLink::between(&a.id, &b.id).with_strength(1.5))
                .unwrap_err(),
            MemoryError::StrengthOutOfRange
        );

        let edge = memory
            .link_nodes(MemoryLink::between(&a.id, &b.id).with_strength(0.75))
            .expect("link");
        assert_eq!(edge.node_a, a.id);
        assert_eq!(edge.node_b, b.id);
        assert!(!edge.is_insight);
        assert_eq!(edge.strength, 0.75);

        let insight = memory
            .link_nodes(MemoryLink::between(&b.id, &a.id).as_insight("they decided the timeline"))
            .expect("insight link");
        assert!(insight.is_insight);
        assert_eq!(
            insight.insight_text.as_deref(),
            Some("they decided the timeline")
        );

        let graph = memory.list().expect("list");
        assert_eq!(graph.edges.len(), 2);
    }

    #[test]
    fn forget_removes_the_node_and_cascades_its_links() {
        let memory = store();
        let a = memory.add(node(Fact, "keep")).expect("add");
        let b = memory.add(node(Fact, "drop")).expect("add");
        memory
            .link_nodes(MemoryLink::between(&a.id, &b.id))
            .expect("link");

        assert!(memory.forget(&b.id).expect("forget"));
        assert!(!memory.forget(&b.id).expect("forget again"));

        let graph = memory.list().expect("list");
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].id, a.id);
        assert!(graph.edges.is_empty());
    }

    #[test]
    fn reopen_preserves_the_graph_and_rejects_foreign_schema_versions() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("nested/memory.sqlite3");
        let memory = MemoryStore::open(&path).expect("open");
        let added = memory
            .add(node(Preference, "prefers dark mode"))
            .expect("add");
        let other = memory.add(node(User, "Jules")).expect("add");
        memory
            .link_nodes(MemoryLink::between(&added.id, &other.id))
            .expect("link");
        drop(memory);

        let reopened = MemoryStore::open(&path).expect("reopen");
        let graph = reopened.list().expect("list");
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        // Rows added in the same timestamp bucket are tie-broken by id, so compare as a set.
        let mut labels = graph
            .nodes
            .iter()
            .map(|node| node.label.clone())
            .collect::<Vec<_>>();
        labels.sort();
        assert_eq!(labels, ["Jules", "prefers dark mode"]);
        assert_eq!(graph.edges[0].node_a, added.id);
        assert_eq!(graph.edges[0].node_b, other.id);

        let foreign =
            Connection::open(directory.path().join("foreign.sqlite3")).expect("open foreign");
        foreign
            .execute_batch("PRAGMA user_version = 99;")
            .expect("stamp version");
        drop(foreign);
        assert_eq!(
            MemoryStore::open(&directory.path().join("foreign.sqlite3")).unwrap_err(),
            MemoryError::Store
        );
    }
}
