//! Edits: parsing, deduplication, ordering, validation, and application.

use std::cmp::Ordering;
use std::collections::HashSet;

use crate::refs::{normalize_ref, parse_ref_with_hint, validate};
use crate::text::{
    equal_ignoring_white_space, hashline_prefix_len, leading_white_space, same_lines, trim,
};
use crate::{Failure, LineRef};

/// One edit with its tags parsed into the reference's normal form: trimmed tags, empty
/// ones dropped, `end` alone standing in for `pos`.
pub(crate) struct Parsed {
    pub(crate) pos: Option<String>,
    pub(crate) end: Option<String>,
    kind: Kind,
    index: usize,
    lines: Vec<String>,
}

enum Kind {
    Replace {
        start: LineRef,
        end: Option<LineRef>,
    },
    Append {
        anchor: Option<LineRef>,
    },
    Prepend {
        anchor: Option<LineRef>,
    },
}

impl Parsed {
    fn op(&self) -> Op {
        match self.kind {
            Kind::Replace { .. } => Op::Replace,
            Kind::Append { .. } => Op::Append,
            Kind::Prepend { .. } => Op::Prepend,
        }
    }

    pub(crate) fn parse(raw: &Edit, index: usize, lines: &[String]) -> Result<Parsed, Failure> {
        let pos_text = trim(raw.pos.as_deref().unwrap_or(""));
        let end_text = trim(raw.end.as_deref().unwrap_or(""));
        let anchor = if !pos_text.is_empty() {
            Some(pos_text)
        } else if !end_text.is_empty() {
            Some(end_text)
        } else {
            None
        };
        let range_end = if raw.op == Op::Replace && !end_text.is_empty() {
            Some(end_text)
        } else {
            None
        };
        let kind = match raw.op {
            Op::Replace => {
                let Some(anchor) = anchor else {
                    return Err(Failure::InvalidReference(
                        "replace requires at least one anchor line reference (pos or end)"
                            .to_string(),
                    ));
                };
                Kind::Replace {
                    start: parse_ref_with_hint(anchor, lines)?,
                    end: match range_end {
                        Some(text) => Some(parse_ref_with_hint(text, lines)?),
                        None => None,
                    },
                }
            }
            Op::Append => Kind::Append {
                anchor: match anchor {
                    Some(text) => Some(parse_ref_with_hint(text, lines)?),
                    None => None,
                },
            },
            Op::Prepend => Kind::Prepend {
                anchor: match anchor {
                    Some(text) => Some(parse_ref_with_hint(text, lines)?),
                    None => None,
                },
            },
        };
        Ok(Parsed {
            index,
            pos: anchor.map(String::from),
            end: range_end.map(String::from),
            kind,
            lines: raw.lines.clone(),
        })
    }

    /// Where the edit sits among the original lines: a replace at its last line, an
    /// insert in the gap after (`append`) or before (`prepend`) its anchor. Edits run
    /// from the highest position down, so an edit never moves a line that a later one
    /// still points at.
    fn position(&self) -> f64 {
        match &self.kind {
            Kind::Replace { start, end } => end.as_ref().unwrap_or(start).line as f64,
            Kind::Append { anchor } => anchor
                .as_ref()
                .map_or(f64::NEG_INFINITY, |r| r.line as f64 + 0.5),
            Kind::Prepend { anchor } => anchor
                .as_ref()
                .map_or(f64::NEG_INFINITY, |r| r.line as f64 - 0.5),
        }
    }

    fn anchor_line(&self) -> i64 {
        match &self.kind {
            Kind::Replace { start, end } => end.as_ref().unwrap_or(start).line,
            Kind::Append { anchor } | Kind::Prepend { anchor } => {
                anchor.as_ref().map_or(0, |r| r.line)
            }
        }
    }

    fn dedupe_key(&self) -> String {
        [
            self.op().as_str().to_string(),
            self.pos.as_deref().map(normalize_ref).unwrap_or_default(),
            self.end.as_deref().map(normalize_ref).unwrap_or_default(),
            strip_line_prefixes(&self.lines).join("\n"),
        ]
        .join("|")
    }

    /// `original` gives the text of an insert's anchor line as the caller read it: by
    /// the time the insert runs, a replace of that same line may have changed or
    /// removed it.
    fn applied(&self, lines: &[String], original: &[String]) -> Result<Vec<String>, Failure> {
        match &self.kind {
            Kind::Replace { start, end } => match end {
                Some(end) => Ok(replace_range(
                    lines,
                    start.line,
                    end.line,
                    &self.lines,
                    original,
                )),
                None => Ok(replace_line(lines, start.line, &self.lines)),
            },
            Kind::Append { anchor } => match anchor {
                Some(anchor) => insert_after(
                    lines,
                    anchor.line,
                    self.pos.as_deref().unwrap_or(""),
                    &original[(anchor.line - 1) as usize],
                    &self.lines,
                ),
                None => append_at_end(lines, &self.lines),
            },
            Kind::Prepend { anchor } => match anchor {
                Some(anchor) => insert_before(
                    lines,
                    anchor.line,
                    self.pos.as_deref().unwrap_or(""),
                    &original[(anchor.line - 1) as usize],
                    &self.lines,
                ),
                None => prepend_at_start(lines, &self.lines),
            },
        }
    }
}

/// Applies every edit or none. Tags are checked against `original` first; edits then
/// run bottom-up, so an edit never shifts the lines another edit points at.
pub fn apply(edits: &[Edit], original: &[String]) -> Result<Report, Failure> {
    if edits.is_empty() {
        return Ok(Report {
            lines: original.to_vec(),
            noop_edits: 0,
            deduplicated_edits: 0,
        });
    }
    let mut parsed = Vec::with_capacity(edits.len());
    for (index, raw) in edits.iter().enumerate() {
        parsed.push(Parsed::parse(raw, index, original)?);
    }
    let mut seen = HashSet::new();
    let mut unique: Vec<&Parsed> = parsed
        .iter()
        .filter(|parsed| seen.insert(parsed.dedupe_key()))
        .collect();
    unique.sort_by(|a, b| {
        a.position()
            .partial_cmp(&b.position())
            .unwrap_or(Ordering::Equal)
            .reverse()
            .then(b.anchor_line().cmp(&a.anchor_line()))
            .then_with(|| a.op().precedence().cmp(&b.op().precedence()))
            .then_with(|| a.index.cmp(&b.index))
    });

    let mut refs = Vec::new();
    for parsed in &unique {
        match &parsed.kind {
            Kind::Replace { start, end } => {
                refs.push(start.clone());
                if let Some(end) = end {
                    refs.push(end.clone());
                }
            }
            Kind::Append { anchor } | Kind::Prepend { anchor } => {
                if let Some(anchor) = anchor {
                    refs.push(anchor.clone());
                }
            }
        }
    }
    validate(&refs, original)?;
    check_ranges(&unique)?;

    let mut lines = original.to_vec();
    let mut noop = 0;
    for parsed in &unique {
        let next = parsed.applied(&lines, original)?;
        if same_lines(&next, &lines) {
            noop += 1;
        } else {
            lines = next;
        }
    }
    Ok(Report {
        lines,
        noop_edits: noop,
        deduplicated_edits: parsed.len() - unique.len(),
    })
}

/// Start after end, then any two replaces that touch the same line, then an insert in
/// a gap inside a replaced range: the whole call is refused instead of one edit
/// silently winning.
fn check_ranges(edits: &[&Parsed]) -> Result<(), Failure> {
    let mut ranges: Vec<(i64, i64)> = Vec::new();
    for edit in edits {
        if let Kind::Replace { start, end } = &edit.kind {
            let end_line = end.as_ref().map_or(start.line, |r| r.line);
            if start.line > end_line {
                return Err(Failure::InvalidRange {
                    start: start.line,
                    end: end_line,
                });
            }
            ranges.push((start.line, end_line));
        }
    }
    ranges.sort();
    for pair in ranges.windows(2) {
        let (previous, current) = (pair[0], pair[1]);
        if current.0 <= previous.1 {
            return Err(Failure::Overlap(format!(
                "Overlapping edits detected: lines {}-{} overlap with lines {}-{}. Replace each line with one edit only.",
                previous.0, previous.1, current.0, current.1
            )));
        }
    }
    for edit in edits {
        let (op, anchor) = match &edit.kind {
            Kind::Append { anchor } => (Op::Append, anchor),
            Kind::Prepend { anchor } => (Op::Prepend, anchor),
            Kind::Replace { .. } => continue,
        };
        let Some(anchor) = anchor else { continue };
        let inside = ranges.iter().find(|range| match op {
            Op::Append => range.0 <= anchor.line && anchor.line < range.1,
            Op::Prepend => range.0 < anchor.line && anchor.line <= range.1,
            Op::Replace => false,
        });
        if let Some(range) = inside {
            return Err(Failure::Overlap(format!(
                "Overlapping edits detected: {} at line {} is inside lines {}-{}, which the same call replaces. Put the new lines into that replacement instead.",
                op.as_str(),
                anchor.line,
                range.0,
                range.1
            )));
        }
    }
    Ok(())
}

/// The result of `apply`: the new lines, edits that left them unchanged, and identical
/// edits dropped before applying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub lines: Vec<String>,
    pub noop_edits: usize,
    pub deduplicated_edits: usize,
}

/// The edit operations: `replace` changes the line at `pos` (or the range
/// `pos..end`); `append` / `prepend` insert after / before `pos`, or at the end / the
/// start when `pos` is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    Replace,
    Append,
    Prepend,
}

impl Op {
    /// The lowercase wire name, as the Swift raw value spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Replace => "replace",
            Op::Append => "append",
            Op::Prepend => "prepend",
        }
    }

    /// Same line: replace first, then append, then prepend.
    fn precedence(self) -> u8 {
        match self {
            Op::Replace => 0,
            Op::Append => 1,
            Op::Prepend => 2,
        }
    }
}

/// One edit call: the operation, its `N#ID` tag references, and the replacement lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub op: Op,
    pub pos: Option<String>,
    pub end: Option<String>,
    pub lines: Vec<String>,
}

impl Edit {
    /// Builds an edit with no references yet; set `pos` and `end` with the builders.
    pub fn new(op: Op, lines: Vec<String>) -> Self {
        Edit {
            op,
            pos: None,
            end: None,
            lines,
        }
    }

    /// Sets the `pos` tag reference.
    pub fn with_pos(mut self, pos: impl Into<String>) -> Self {
        self.pos = Some(pos.into());
        self
    }

    /// Sets the `end` tag reference of a range replace.
    pub fn with_end(mut self, end: impl Into<String>) -> Self {
        self.end = Some(end.into());
        self
    }
}

fn replace_line(lines: &[String], line: i64, text: &[String]) -> Vec<String> {
    let original = &lines[(line - 1) as usize];
    let corrected = restore_indent_for_paired_replacement(
        std::slice::from_ref(original),
        &strip_line_prefixes(text),
    );
    let restored = restoring_first_indent(&corrected, original);
    let mut result = lines.to_vec();
    result.splice((line - 1) as usize..line as usize, restored);
    result
}

/// `original`: the lines as the caller read them. The echo of the line before or
/// after the range is recognised against those, not against lines another edit of the
/// same call put next to the range.
fn replace_range(
    lines: &[String],
    start: i64,
    end: i64,
    text: &[String],
    original: &[String],
) -> Vec<String> {
    let replaced = lines[(start - 1) as usize..end as usize].to_vec();
    let stripped = strip_range_boundary_echo(original, start, end, &strip_line_prefixes(text));
    let corrected = restore_indent_for_paired_replacement(&replaced, &stripped);
    let restored = restoring_first_indent(&corrected, &lines[(start - 1) as usize]);
    let mut result = lines.to_vec();
    result.splice((start - 1) as usize..end as usize, restored);
    result
}

fn insert_after(
    lines: &[String],
    line: i64,
    anchor: &str,
    anchor_text: &str,
    text: &[String],
) -> Result<Vec<String>, Failure> {
    let new = strip_insert_anchor_echo(anchor_text, &strip_line_prefixes(text));
    if new.is_empty() {
        return Err(Failure::EmptyInsert(format!(
            "append (anchored) requires non-empty text for {anchor}"
        )));
    }
    let mut result = lines.to_vec();
    result.splice(line as usize..line as usize, new);
    Ok(result)
}

fn insert_before(
    lines: &[String],
    line: i64,
    anchor: &str,
    anchor_text: &str,
    text: &[String],
) -> Result<Vec<String>, Failure> {
    let new = strip_insert_before_echo(anchor_text, &strip_line_prefixes(text));
    if new.is_empty() {
        return Err(Failure::EmptyInsert(format!(
            "prepend (anchored) requires non-empty text for {anchor}"
        )));
    }
    let mut result = lines.to_vec();
    result.splice((line - 1) as usize..(line - 1) as usize, new);
    Ok(result)
}

fn append_at_end(lines: &[String], text: &[String]) -> Result<Vec<String>, Failure> {
    let new = strip_line_prefixes(text);
    if new.is_empty() {
        return Err(Failure::EmptyInsert(
            "append requires non-empty text".to_string(),
        ));
    }
    Ok(if lines.len() == 1 && lines[0].is_empty() {
        new
    } else {
        [lines, new.as_slice()].concat()
    })
}

fn prepend_at_start(lines: &[String], text: &[String]) -> Result<Vec<String>, Failure> {
    let new = strip_line_prefixes(text);
    if new.is_empty() {
        return Err(Failure::EmptyInsert(
            "prepend requires non-empty text".to_string(),
        ));
    }
    Ok(if lines.len() == 1 && lines[0].is_empty() {
        new
    } else {
        [new.as_slice(), lines].concat()
    })
}

/// Drops `N#ID|` prefixes echoed from the tagged lines when at least half of the
/// non-empty lines carry them. A leading diff `+` is text in a note, so it stays.
pub fn strip_line_prefixes(lines: &[String]) -> Vec<String> {
    let non_empty = lines.iter().filter(|line| !line.is_empty()).count();
    if non_empty == 0 {
        return lines.to_vec();
    }
    let hash_count = lines
        .iter()
        .filter(|line| !line.is_empty() && hashline_prefix_len(line).is_some())
        .count();
    if hash_count == 0 || 2 * hash_count < non_empty {
        return lines.to_vec();
    }
    lines
        .iter()
        .map(|line| match hashline_prefix_len(line) {
            Some(len) => line[len..].to_string(),
            None => line.clone(),
        })
        .collect()
}

/// Same number of lines: each new line without indent takes the indent of the line it
/// replaces. (The reference also splits merged lines and joins re-wrapped ones; a
/// note's line break is content, so both are left out.)
fn restore_indent_for_paired_replacement(
    original: &[String],
    replacement: &[String],
) -> Vec<String> {
    if original.len() != replacement.len() {
        return replacement.to_vec();
    }
    original
        .iter()
        .zip(replacement.iter())
        .map(|(old, line)| {
            if line.is_empty() || !leading_white_space(line).is_empty() {
                return line.clone();
            }
            let indent = leading_white_space(old);
            if indent.is_empty() || trim(old) == trim(line) {
                return line.clone();
            }
            format!("{indent}{line}")
        })
        .collect()
}

/// An indented replacement line without its own indent takes the template's indent.
fn restore_leading_indent(template: &str, line: &str) -> String {
    if line.is_empty() {
        return line.to_string();
    }
    let indent = leading_white_space(template);
    if indent.is_empty() || !leading_white_space(line).is_empty() || trim(template) == trim(line) {
        return line.to_string();
    }
    format!("{indent}{line}")
}

fn restoring_first_indent(lines: &[String], template: &str) -> Vec<String> {
    match lines.first() {
        None => lines.to_vec(),
        Some(first) => std::iter::once(restore_leading_indent(template, first))
            .chain(lines[1..].iter().cloned())
            .collect(),
    }
}

/// A first insert line that repeats the anchor line is the model echoing it; drop it.
fn strip_insert_anchor_echo(anchor_text: &str, lines: &[String]) -> Vec<String> {
    match lines.first() {
        Some(first) if equal_ignoring_white_space(first, anchor_text) => lines[1..].to_vec(),
        _ => lines.to_vec(),
    }
}

/// A last insert line that repeats the anchor line is the model echoing it; drop it.
fn strip_insert_before_echo(anchor_text: &str, lines: &[String]) -> Vec<String> {
    match lines.last() {
        Some(last) if lines.len() > 1 && equal_ignoring_white_space(last, anchor_text) => {
            lines[..lines.len() - 1].to_vec()
        }
        _ => lines.to_vec(),
    }
}

/// A range replacement that also repeats, exactly, the line before or after it.
fn strip_range_boundary_echo(
    lines: &[String],
    start: i64,
    end: i64,
    new: &[String],
) -> Vec<String> {
    if !(new.len() > 1 && new.len() > (end - start + 1) as usize) {
        return new.to_vec();
    }
    let mut out = new.to_vec();
    if start >= 2 && out[0].as_bytes() == lines[(start - 2) as usize].as_bytes() {
        out.remove(0);
    }
    if (end as usize) < lines.len()
        && out
            .last()
            .map(|last| last.as_bytes() == lines[end as usize].as_bytes())
            == Some(true)
    {
        out.pop();
    }
    out
}
