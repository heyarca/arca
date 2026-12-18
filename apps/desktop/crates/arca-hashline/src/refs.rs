//! Tag parsing (tolerant) and validation against the lines as the caller read them.

use std::collections::BTreeMap;

use crate::hash::{format_line, line_hash, tag};
use crate::text::{
    collapse_hash_space, first_ref_extract, in_alphabet, match_full_ref, strip_diff_prefix,
    strip_pipe_suffix, trailing_hash, trim,
};
use crate::{Failure, LineRef};

/// Lines of context shown around each stale line in the mismatch message.
const MISMATCH_CONTEXT: i64 = 2;

/// Accepts `12#VK`, `>>> 12#VK`, `+12#VK`, `12 # VK`, `12#VK|text`, and the first tag
/// inside longer text.
pub fn normalize_ref(r: &str) -> String {
    let original = trim(r);
    let mut text = strip_diff_prefix(original);
    text = collapse_hash_space(&text);
    text = strip_pipe_suffix(&text);
    let text = trim(&text);
    if match_full_ref(text).is_some() {
        return text.to_string();
    }
    if let Some(extracted) = first_ref_extract(text) {
        return extracted;
    }
    original.to_string()
}

/// Parses a tolerant reference into a `LineRef`, or says why it is invalid.
pub fn parse_ref(r: &str) -> Result<LineRef, Failure> {
    let normalized = normalize_ref(r);
    if let Some((digits, hash)) = match_full_ref(&normalized) {
        let line = digits.parse::<i64>().unwrap_or(i64::MAX);
        return Ok(LineRef {
            line,
            hash: hash.to_string(),
        });
    }
    if let Some(hash_index) = normalized.find('#')
        && hash_index > 0
    {
        let prefix = &normalized[..hash_index];
        let suffix = &normalized[hash_index + 1..];
        let digits_only = !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit());
        let hash_shaped = suffix.chars().count() == 2 && suffix.chars().all(in_alphabet);
        if !digits_only && hash_shaped {
            return Err(Failure::InvalidReference(format!(
                "Invalid line reference: \"{r}\". \"{prefix}\" is not a line number. Use the actual line number from the tagged lines."
            )));
        }
    }
    Err(Failure::InvalidReference(format!(
        "Invalid line reference format: \"{r}\". Expected format: \"{{line_number}}#{{hash_id}}\""
    )))
}

/// `parseRef`, adding "Did you mean ...?" when the hash is on some line.
pub fn parse_ref_with_hint(r: &str, lines: &[String]) -> Result<LineRef, Failure> {
    match parse_ref(r) {
        Ok(parsed) => Ok(parsed),
        Err(err) => {
            let Failure::InvalidReference(message) = &err else {
                return Err(err);
            };
            let Some(hash) = trailing_hash(trim(r)) else {
                return Err(err);
            };
            let index = lines
                .iter()
                .enumerate()
                .find(|(offset, line)| line_hash(*offset as i64 + 1, line) == hash)
                .map(|(offset, _)| offset);
            match index {
                Some(offset) => Err(Failure::InvalidReference(format!(
                    "{message} Did you mean \"{}#{hash}\"?",
                    offset + 1
                ))),
                None => Err(err),
            }
        }
    }
}

/// Every tag must point inside the lines and match the line it names.
pub fn validate(refs: &[LineRef], lines: &[String]) -> Result<(), Failure> {
    let mut mismatched: Vec<&LineRef> = Vec::new();
    for r in refs {
        if r.line < 1 || (r.line as usize) > lines.len() {
            return Err(Failure::OutOfRange {
                line: r.line,
                count: lines.len(),
            });
        }
        let text = &lines[(r.line - 1) as usize];
        if line_hash(r.line, text) != r.hash && !mismatched.iter().any(|m| m.line == r.line) {
            mismatched.push(r);
        }
    }
    if mismatched.is_empty() {
        return Ok(());
    }
    let mut remaps = BTreeMap::new();
    for r in &mismatched {
        let text = &lines[(r.line - 1) as usize];
        remaps.insert(format!("{}#{}", r.line, r.hash), tag(r.line, text));
    }
    let changed: Vec<i64> = mismatched.iter().map(|m| m.line).collect();
    let mut sorted = changed.clone();
    sorted.sort();
    Err(Failure::Mismatch {
        lines: sorted,
        remaps,
        message: mismatch_message(&changed, lines),
    })
}

/// The message listing the changed lines (marked `>>>`) with fresh tags and two lines
/// of context.
pub fn mismatch_message(changed: &[i64], lines: &[String]) -> String {
    let mut shown = std::collections::BTreeSet::new();
    for &line in changed {
        let low = (line - MISMATCH_CONTEXT).max(1);
        let high = (line + MISMATCH_CONTEXT).min(lines.len() as i64);
        if low <= high {
            shown.extend(low..=high);
        }
    }
    let count_word = if changed.len() > 1 { "s have" } else { " has" };
    let mut output = vec![
        format!(
            "{} line{count_word} changed since last read. Use updated {{line_number}}#{{hash_id}} references below (>>> marks changed lines).",
            changed.len()
        ),
        String::new(),
    ];
    let mut previous: Option<i64> = None;
    for &line in &shown {
        if let Some(last) = previous
            && line > last + 1
        {
            output.push("    ...".to_string());
        }
        previous = Some(line);
        let prefix = format_line(line, &lines[(line - 1) as usize]);
        if changed.contains(&line) {
            output.push(format!(">>> {prefix}"));
        } else {
            output.push(format!("    {prefix}"));
        }
    }
    output.join("\n")
}
