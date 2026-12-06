//! Apple Notes, read through the Notes app itself (a JXA script run by `osascript`). macOS asks the
//! person once, in its own dialog, whether Arca may control Notes; a "no" comes back as `Denied`
//! and the import simply skips Notes. Nothing reads the Notes database directly.

use super::sources::run_capture;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// Long enough for a person to answer the system dialog.
const ASK_TIMEOUT: Duration = Duration::from_secs(120);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq)]
pub enum Access {
    Ready(Vec<Note>),
    /// macOS said no (or the person did) to controlling Notes.
    Denied,
    Unavailable,
}

#[derive(Debug, PartialEq, Deserialize, Clone)]
pub struct Note {
    pub id: String,
    pub name: String,
    pub mtime: i64,
}

const LIST: &str = r#"function run() {
  const N = Application('Notes');
  const ns = N.notes;
  const ids = ns.id(), names = ns.name(), mods = ns.modificationDate();
  let locked = [], folders = [];
  try { locked = ns.passwordProtected(); } catch (e) {}
  try { folders = ns.container.name(); } catch (e) {}
  const out = [];
  for (let i = 0; i < ids.length; i++) {
    if (locked[i]) continue;
    if (/^(Recently Deleted|최근 삭제된 항목)$/.test(folders[i] || '')) continue;
    out.push({ id: ids[i], name: names[i] || '', mtime: mods[i] ? mods[i].getTime() : 0 });
  }
  return JSON.stringify(out);
}"#;

const READ: &str = r#"function run(argv) {
  const N = Application('Notes');
  const n = N.notes.byId(argv[0]);
  return n.plaintext() || '';
}"#;

/// The fixture a test or an end-to-end check points at instead of the real Notes app: a JSON
/// array of `{id, name, mtime, text}`.
const FIXTURE_ENV: &str = "ARCA_NOTES_FIXTURE";

fn fixture() -> Option<PathBuf> {
    std::env::var_os(FIXTURE_ENV).map(PathBuf::from)
}

/// Whether this Mac has the Notes app to ask (or a fixture standing in for it).
pub fn installed() -> bool {
    fixture().is_some() || Path::new("/System/Applications/Notes.app").exists()
}

pub fn parse_list(out: &str) -> Option<Vec<Note>> {
    serde_json::from_str(out.trim()).ok()
}

/// What `osascript` printed to stderr when macOS refused to let Arca control Notes.
pub fn denied(stderr: &str) -> bool {
    stderr.contains("-1743") || stderr.to_lowercase().contains("not authorized")
}

pub fn list() -> Access {
    if let Some(path) = fixture() {
        let raw = std::fs::read_to_string(path).unwrap_or_default();
        return match serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
            Ok(rows) => Access::Ready(
                rows.iter()
                    .filter_map(|r| {
                        Some(Note {
                            id: r["id"].as_str()?.into(),
                            name: r["name"].as_str()?.into(),
                            mtime: r["mtime"].as_i64()?,
                        })
                    })
                    .collect(),
            ),
            Err(_) => Access::Unavailable,
        };
    }
    if !cfg!(target_os = "macos") {
        return Access::Unavailable;
    }
    let mut c = Command::new("/usr/bin/osascript");
    c.args(["-l", "JavaScript", "-e", LIST]);
    match run_capture(c, ASK_TIMEOUT) {
        Some((true, out, _)) => parse_list(&out).map_or(Access::Unavailable, Access::Ready),
        Some((false, _, err)) if denied(&err) => Access::Denied,
        _ => Access::Unavailable,
    }
}

/// One note's plain text; locked and missing notes give `None`.
pub fn read(id: &str) -> Option<String> {
    if let Some(path) = fixture() {
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        return rows.iter().find(|r| r["id"] == id)?["text"]
            .as_str()
            .map(str::to_owned);
    }
    // ponytail: one osascript per note (~0.2 s); batch by id range if a library of thousands feels slow.
    let mut c = Command::new("/usr/bin/osascript");
    c.args(["-l", "JavaScript", "-e", READ]).arg(id);
    run_capture(c, READ_TIMEOUT).filter(|r| r.0).map(|r| r.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_script_output_and_the_permission_error_are_understood() {
        let notes = parse_list(r#"[{"id":"x-coredata://A/ICNote/p1","name":"Trip plan","mtime":1764800000000},{"id":"x-coredata://A/ICNote/p2","name":"","mtime":0}]"#).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].name, "Trip plan");
        assert!(parse_list("not json").is_none());
        assert!(denied(
            "execution error: Not authorized to send Apple events to Notes. (-1743)"
        ));
        assert!(!denied(
            "execution error: Application isn't running. (-600)"
        ));
    }
}
