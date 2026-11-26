//! Hashline: line edits addressed by hash-verified tags.
//!
//! A Rust port of the Swift engine in
//! `apps/arca/Packages/ArcaVoiceKit/Sources/Intelligence/Hashline.swift` (itself a port
//! of `@oh-my-opencode/hashline-core`). Every line is shown as `N#ID|text`; an edit
//! names the lines it changes by their `N#ID` tag, and the whole call is refused when
//! any tag no longer matches its line, so an edit never lands on a line the caller did
//! not see. Outputs are byte-identical to the Swift engine.

mod apply;
mod hash;
mod refs;
mod text;

#[cfg(test)]
mod tests;

pub use apply::{Edit, Op, Report, apply, strip_line_prefixes};
pub use hash::{format, format_line, line_hash, lines, tag};
pub use refs::{mismatch_message, normalize_ref, parse_ref, parse_ref_with_hint, validate};

use std::collections::BTreeMap;

/// Why an edit call is refused; `message` matches the Swift error text byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    /// Tags that no longer match their line; `remaps` maps each stale `N#ID` to the fresh one.
    #[error("{message}")]
    Mismatch {
        lines: Vec<i64>,
        remaps: BTreeMap<String, String>,
        message: String,
    },
    /// A tag that cannot be parsed or a replace without any anchor.
    #[error("{0}")]
    InvalidReference(String),
    /// A tag pointing outside the lines.
    #[error("Line number {line} out of bounds (there are {count} lines)")]
    OutOfRange { line: i64, count: usize },
    /// Two edits claiming the same lines.
    #[error("{0}")]
    Overlap(String),
    /// A replace whose start line is after its end line.
    #[error("Invalid range: start line {start} cannot be greater than end line {end}")]
    InvalidRange { start: i64, end: i64 },
    /// An append or prepend whose text is empty once prefixes and echoes are stripped.
    #[error("{0}")]
    EmptyInsert(String),
}

impl Failure {
    /// The message shown to the caller, as the Swift `Failure.message` computes it.
    pub fn message(&self) -> String {
        self.to_string()
    }
}

/// The reference to one line: its number and its two-letter hash id (`N#ID`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRef {
    pub line: i64,
    pub hash: String,
}

impl LineRef {
    /// Builds `LineRef { line, hash }` from the parts.
    pub fn new(line: i64, hash: impl Into<String>) -> Self {
        LineRef {
            line,
            hash: hash.into(),
        }
    }
}
