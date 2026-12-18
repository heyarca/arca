//! The memory types the UI reads and the validation every write passes through.

use serde::{Deserialize, Serialize};

/// What a memory is about. The values match the Swift `MemoryFact` kinds plus
/// the two graph-only kinds the Memory screen renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
pub enum MemoryNodeKind {
    User,
    Preference,
    Project,
    Fact,
    Insight,
    Session,
}

/// One memory of the local brain; `label` is the display title, `text` the full body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MemoryNode {
    pub id: String,
    pub label: String,
    pub kind: MemoryNodeKind,
    /// RFC 3339 timestamp in UTC.
    pub created_at: String,
    /// Where it was learned: chat, meeting, manual, session, brain, …
    pub source: String,
    /// Empty when the label is the whole memory.
    pub text: String,
}

/// A link between two memories. `node_a` and `node_b` are unordered endpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MemoryEdge {
    pub id: String,
    pub node_a: String,
    pub node_b: String,
    pub strength: f64,
    #[serde(default)]
    pub is_insight: bool,
    #[serde(default)]
    pub insight_text: Option<String>,
}

/// The whole graph in one read: nodes newest first, then their edges.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MemoryGraph {
    pub nodes: Vec<MemoryNode>,
    pub edges: Vec<MemoryEdge>,
}

/// A memory to record. The label is required and cannot be blank.
#[derive(Debug, Clone, PartialEq)]
pub struct NewMemoryNode {
    pub label: String,
    pub kind: MemoryNodeKind,
    pub source: String,
    pub text: String,
}

impl NewMemoryNode {
    pub fn new(label: impl Into<String>, kind: MemoryNodeKind) -> Self {
        Self {
            label: label.into(),
            kind,
            source: "manual".to_owned(),
            text: String::new(),
        }
    }

    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = source.into();
        self
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub(crate) fn validate(&self) -> Result<(), MemoryError> {
        if self.label.trim().is_empty() {
            return Err(MemoryError::BlankLabel);
        }
        Ok(())
    }
}

/// A link to create. Endpoints must exist; linking a node to itself is refused.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryLink {
    pub node_a: String,
    pub node_b: String,
    pub strength: f64,
    pub is_insight: bool,
    pub insight_text: Option<String>,
}

impl MemoryLink {
    pub fn between(node_a: impl Into<String>, node_b: impl Into<String>) -> Self {
        Self {
            node_a: node_a.into(),
            node_b: node_b.into(),
            strength: 0.5,
            is_insight: false,
            insight_text: None,
        }
    }

    pub fn with_strength(mut self, strength: f64) -> Self {
        self.strength = strength;
        self
    }

    pub fn as_insight(mut self, insight_text: impl Into<String>) -> Self {
        self.is_insight = true;
        self.insight_text = Some(insight_text.into());
        self
    }

    pub(crate) fn validate(&self) -> Result<(), MemoryError> {
        if self.node_a == self.node_b {
            return Err(MemoryError::SelfLink);
        }
        if !(0.0..=1.0).contains(&self.strength) {
            return Err(MemoryError::StrengthOutOfRange);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MemoryError {
    #[error("A memory needs a non-blank label.")]
    BlankLabel,
    #[error("A memory cannot link to itself.")]
    SelfLink,
    #[error("A link strength must be between 0 and 1.")]
    StrengthOutOfRange,
    #[error("The linked memory does not exist.")]
    UnknownNode,
    #[error("The memory store could not be opened or read.")]
    Store,
}

pub(crate) fn now_timestamp() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}
