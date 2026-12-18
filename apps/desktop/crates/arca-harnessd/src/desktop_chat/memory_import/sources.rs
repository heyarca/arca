//! Finding the memory that already lives on this Mac: Obsidian vaults, Google Drive for desktop,
//! and the notes coding agents keep. Scanning reads metadata only (names, sizes, dates); a file's
//! text is read later, one at a time, by [`text`], and only if it passes [`redact::private_file`].

use super::redact;
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Bigger files are skipped (scans, exports, databases), never read.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// What one document keeps in the Brain.
pub const MAX_CHARS: usize = 120_000;
const MAX_FILES: usize = 30_000;
const MAX_ENTRIES: usize = 400_000;
const MAX_PROJECT_DIRS: usize = 40_000;
const PROJECT_DEPTH: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct FileRef {
    pub path: PathBuf,
    pub title: String,
    pub mtime_ms: i64,
    pub size: u64,
}

#[derive(Default, Debug)]
pub struct Found {
    pub files: Vec<FileRef>,
    /// Vault names, Drive accounts: what the person recognizes.
    pub labels: Vec<String>,
    /// Drive files that are only in the cloud. Reading them would download them, so they are skipped.
    pub cloud_only: usize,
    pub truncated: bool,
    /// A folder macOS would not let Arca read: the person has not allowed it (yet).
    pub denied: bool,
}
impl Found {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Text,
    Convert,
    Pdf,
}
fn kind_of(path: &Path) -> Option<Kind> {
    if path.file_name().is_some_and(|n| n == ".cursorrules") {
        return Some(Kind::Text);
    }
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "md" | "markdown" | "mdx" | "mdc" | "txt" | "text" | "org" | "rst" => Some(Kind::Text),
        "docx" | "doc" | "rtf" | "odt" => Some(Kind::Convert),
        "pdf" => Some(Kind::Pdf),
        _ => None,
    }
}
fn text_only(k: Kind) -> bool {
    k == Kind::Text
}
fn any_kind(_: Kind) -> bool {
    true
}

#[cfg(target_os = "macos")]
fn dataless(m: &fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    m.st_flags() & 0x4000_0000 != 0 // SF_DATALESS: the bytes are in the cloud
}
#[cfg(not(target_os = "macos"))]
fn dataless(_: &fs::Metadata) -> bool {
    false
}

fn mtime_ms(m: &fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

/// A folder of installers, builds and caches, not of notes.
fn junk(name: &str) -> bool {
    redact::private_dir(name) || matches!(name, "Pods" | "DerivedData" | "build" | "dist" | "out")
}

/// Adds the file when it is readable text of a kind `allow` accepts. Returns whether it was added.
fn add_file(
    path: PathBuf,
    allow: fn(Kind) -> bool,
    found: &mut Found,
    seen: &mut HashSet<PathBuf>,
) -> bool {
    if !kind_of(&path).is_some_and(allow) || redact::private_file(&path) {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FILE_BYTES {
        return false;
    }
    if dataless(&meta) {
        found.cloud_only += 1;
        return false;
    }
    if !seen.insert(path.clone()) {
        return false;
    }
    let title = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    found.files.push(FileRef {
        path,
        title,
        mtime_ms: mtime_ms(&meta),
        size: meta.len(),
    });
    true
}

/// Every eligible file under `root`. Hidden entries, symlinks and junk folders are never entered.
fn walk(root: &Path, allow: fn(Kind) -> bool, found: &mut Found, seen: &mut HashSet<PathBuf>) {
    let mut entries = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let read = match fs::read_dir(&dir) {
            Ok(read) => read,
            Err(e) => {
                found.denied |= dir == root && e.kind() == std::io::ErrorKind::PermissionDenied;
                continue;
            }
        };
        for e in read.flatten() {
            entries += 1;
            if entries > MAX_ENTRIES || found.files.len() >= MAX_FILES {
                found.truncated = true;
                return;
            }
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                if !junk(name) {
                    stack.push(e.path());
                }
            } else if kind.is_file() {
                add_file(e.path(), allow, found, seen);
            }
        }
    }
}

fn label_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn expand(home: &Path, raw: &str) -> PathBuf {
    match raw.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(raw),
    }
}

// --- Obsidian ------------------------------------------------------------------------------

/// The vault Arca already knows (`~/.arca/connections.json`) and every vault Obsidian lists.
pub fn obsidian_roots(home: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(p) = read_json(&home.join(".arca/connections.json"))
        .and_then(|j| j["obsidianPath"].as_str().map(|p| expand(home, p)))
    {
        roots.push(p);
    }
    if let Some(vaults) =
        read_json(&home.join("Library/Application Support/obsidian/obsidian.json"))
            .and_then(|j| j["vaults"].as_object().cloned())
    {
        let mut listed: Vec<(i64, PathBuf)> = vaults
            .values()
            .filter_map(|v| {
                Some((
                    v["ts"].as_i64().unwrap_or(0),
                    expand(home, v["path"].as_str()?),
                ))
            })
            .collect();
        listed.sort_by_key(|a| std::cmp::Reverse(a.0));
        roots.extend(listed.into_iter().map(|(_, p)| p));
    }
    let mut seen = HashSet::new();
    roots.retain(|p| p.is_dir() && seen.insert(fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    roots
}

pub fn obsidian(home: &Path) -> Found {
    let mut found = Found::default();
    let mut seen = HashSet::new();
    for root in obsidian_roots(home) {
        let before = found.files.len();
        walk(&root, text_only, &mut found, &mut seen);
        if found.files.len() > before {
            found.labels.push(label_of(&root));
        }
    }
    found
}

// --- Google Drive for desktop ----------------------------------------------------------------

pub fn drive_roots(home: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(home.join("Library/CloudStorage")) else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = read
        .flatten()
        .filter(|e| {
            e.file_name().to_string_lossy().starts_with("GoogleDrive-") && e.path().is_dir()
        })
        .map(|e| e.path())
        .collect();
    roots.sort();
    roots
}

pub fn drive(home: &Path) -> Found {
    let mut found = Found::default();
    let mut seen = HashSet::new();
    for root in drive_roots(home) {
        let before = found.files.len();
        walk(&root, any_kind, &mut found, &mut seen);
        if found.files.len() > before {
            found.labels.push(
                label_of(&root)
                    .trim_start_matches("GoogleDrive-")
                    .to_owned(),
            );
        }
    }
    found
}

// --- Agent memories --------------------------------------------------------------------------

/// Top-level folders that are never somebody's repos. Documents, Desktop and Downloads are left out
/// too: looking inside them would make macOS ask for access before the person chose anything there.
const NOT_REPOS: &[&str] = &[
    "Library",
    "Documents",
    "Applications",
    "Movies",
    "Music",
    "Pictures",
    "Public",
    "Desktop",
    "Downloads",
    "Sites",
];

fn titled_walk(root: &Path, label: &str, found: &mut Found, seen: &mut HashSet<PathBuf>) {
    let start = found.files.len();
    walk(root, text_only, found, seen);
    for f in &mut found.files[start..] {
        f.title = format!("{label} · {}", f.title);
    }
}

fn titled_file(path: PathBuf, title: String, found: &mut Found, seen: &mut HashSet<PathBuf>) {
    if add_file(path, text_only, found, seen)
        && let Some(f) = found.files.last_mut()
    {
        f.title = title;
    }
}

/// The notes agents keep: Claude, Codex and Cursor files in the home folder, and the
/// `AGENTS.md` / `CLAUDE.md` / Cursor rules of every repo found a few folders under home.
pub fn agents(home: &Path) -> Found {
    let mut found = Found::default();
    let mut seen = HashSet::new();
    titled_file(
        home.join(".claude/CLAUDE.md"),
        "Claude · CLAUDE".into(),
        &mut found,
        &mut seen,
    );
    titled_walk(
        &home.join(".claude/rules"),
        "Claude rules",
        &mut found,
        &mut seen,
    );
    if let Ok(read) = fs::read_dir(home.join(".claude/projects")) {
        let mut dirs: Vec<PathBuf> = read.flatten().map(|e| e.path().join("memory")).collect();
        dirs.sort();
        for dir in dirs.into_iter().filter(|d| d.is_dir()) {
            titled_walk(&dir, "Claude memory", &mut found, &mut seen);
        }
    }
    titled_file(
        home.join(".codex/AGENTS.md"),
        "Codex · AGENTS".into(),
        &mut found,
        &mut seen,
    );
    titled_walk(
        &home.join(".codex/memories"),
        "Codex memory",
        &mut found,
        &mut seen,
    );
    titled_walk(
        &home.join(".cursor/rules"),
        "Cursor rules",
        &mut found,
        &mut seen,
    );
    repos(home, &mut found, &mut seen);
    if !found.files.is_empty() {
        found.labels = ["Claude", "Codex", "Cursor"].map(String::from).to_vec();
    }
    found
}

fn repos(home: &Path, found: &mut Found, seen: &mut HashSet<PathBuf>) {
    let mut queue = std::collections::VecDeque::from([(home.to_path_buf(), 0usize)]);
    let mut visited = 0usize;
    while let Some((dir, depth)) = queue.pop_front() {
        visited += 1;
        if visited > MAX_PROJECT_DIRS {
            found.truncated = true;
            return;
        }
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        let parent = label_of(&dir);
        for e in read.flatten() {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_file() {
                if matches!(name, "AGENTS.md" | "CLAUDE.md" | ".cursorrules") {
                    let stem = name.trim_end_matches(".md").trim_start_matches('.');
                    titled_file(e.path(), format!("{parent} · {stem}"), found, seen);
                }
            } else if kind.is_dir() {
                if name == ".cursor" {
                    titled_walk(
                        &e.path().join("rules"),
                        &format!("{parent} · Cursor rules"),
                        found,
                        seen,
                    );
                } else if depth < PROJECT_DEPTH
                    && !name.starts_with('.')
                    && !junk(name)
                    && !(depth == 0 && NOT_REPOS.contains(&name))
                {
                    queue.push_back((e.path(), depth + 1));
                }
            }
        }
    }
}

// --- Reading one file ------------------------------------------------------------------------

/// stdout of a finished command, or `None` when it failed or ran past `timeout`.
pub fn run_capture(mut cmd: Command, timeout: Duration) -> Option<(bool, String, String)> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let mut err = child.stderr.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.by_ref().take(16 * 1024 * 1024).read_to_string(&mut s);
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.by_ref().take(64 * 1024).read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let (out, err) = (
        reader.join().unwrap_or_default(),
        err_reader.join().unwrap_or_default(),
    );
    status.map(|s| (s.success(), out, err))
}

/// PDFKit through JXA: no extra tools, works offline, never opens a window.
const PDF_SCRIPT: &str = r#"ObjC.import('Quartz');
function run(argv) {
  const d = $.PDFDocument.alloc.initWithURL($.NSURL.fileURLWithPath(argv[0]));
  if (!d || d.isLocked) return '';
  const s = d.string;
  return s ? ObjC.unwrap(s) : '';
}"#;

/// The redacted text of a file, or `None` for a file that is private, binary, too big, still in
/// the cloud, or too short to say anything.
pub fn text(path: &Path) -> Option<String> {
    if redact::private_file(path) {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES || dataless(&meta) {
        return None;
    }
    let raw = match kind_of(path)? {
        Kind::Text => {
            let bytes = fs::read(path).ok()?;
            if bytes.contains(&0) {
                return None;
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }
        Kind::Convert => {
            let mut c = Command::new("/usr/bin/textutil");
            c.args(["-convert", "txt", "-stdout"]).arg(path);
            run_capture(c, Duration::from_secs(30)).filter(|r| r.0)?.1
        }
        Kind::Pdf => {
            let mut c = Command::new("/usr/bin/osascript");
            c.args(["-l", "JavaScript", "-e", PDF_SCRIPT]).arg(path);
            run_capture(c, Duration::from_secs(30)).filter(|r| r.0)?.1
        }
    };
    clean(&raw)
}

/// Redacts, trims and caps text; `None` when too little is left to learn from.
pub fn clean(raw: &str) -> Option<String> {
    let t = redact::text(raw.trim());
    if t.chars().count() < 20 {
        return None;
    }
    Some(match t.char_indices().nth(MAX_CHARS) {
        Some((cut, _)) => t[..cut].to_owned(),
        None => t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    const LONG: &str = "Notes about the Pilot project and what Hana Kim asked for.";

    #[test]
    fn obsidian_vaults_come_from_arca_and_from_obsidian_itself() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        put(h, "Vaults/Mine/People/Ana.md", LONG);
        put(h, "Vaults/Mine/.obsidian/workspace.md", LONG);
        put(h, "Vaults/Mine/image.png", "x");
        put(h, "Vaults/Mine/Passwords.md", LONG);
        put(h, "Vaults/Other/Daily.md", LONG);
        put(
            h,
            ".arca/connections.json",
            &format!(
                r#"{{"obsidianPath":"{}"}}"#,
                h.join("Vaults/Mine").display()
            ),
        );
        put(
            h,
            "Library/Application Support/obsidian/obsidian.json",
            &format!(
                r#"{{"vaults":{{"a":{{"path":"{}","ts":2}},"b":{{"path":"{}","ts":1}},"c":{{"path":"{}/gone"}}}}}}"#,
                h.join("Vaults/Mine").display(),
                h.join("Vaults/Other").display(),
                h.display()
            ),
        );
        let found = obsidian(h);
        let mut names: Vec<_> = found.files.iter().map(|f| f.title.clone()).collect();
        names.sort();
        assert_eq!(
            names,
            ["Ana", "Daily"],
            "hidden folders, images and password files stay out"
        );
        assert_eq!(
            found.labels,
            ["Mine", "Other"],
            "the same vault is listed once"
        );
    }

    #[test]
    fn drive_keeps_text_documents_and_skips_binaries_and_big_files() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        let root = "Library/CloudStorage/GoogleDrive-me@example.com/My Drive";
        put(h, &format!("{root}/Plan.md"), LONG);
        put(h, &format!("{root}/Report.pdf"), "%PDF-1.4");
        put(h, &format!("{root}/Letter.docx"), "PK");
        put(h, &format!("{root}/photo.jpg"), "x");
        put(h, &format!("{root}/Doc.gdoc"), "{}");
        put(
            h,
            &format!("{root}/Big.txt"),
            &"a".repeat(MAX_FILE_BYTES as usize + 1),
        );
        put(h, &format!("{root}/.env"), LONG);
        put(h, "Library/CloudStorage/Dropbox/Other.md", LONG);
        let found = drive(h);
        let mut names: Vec<_> = found.files.iter().map(|f| f.title.clone()).collect();
        names.sort();
        assert_eq!(names, ["Letter", "Plan", "Report"]);
        assert_eq!(found.labels, ["me@example.com"]);
    }

    #[test]
    fn agent_memories_cover_claude_codex_cursor_and_repos() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        put(h, ".claude/CLAUDE.md", LONG);
        put(h, ".claude/rules/web.md", LONG);
        put(
            h,
            ".claude/projects/-Users-me-app/memory/token-economics.md",
            LONG,
        );
        put(h, ".claude/projects/-Users-me-app/abc.jsonl", LONG);
        put(h, ".codex/AGENTS.md", LONG);
        put(h, ".codex/memories/note.md", LONG);
        put(h, ".codex/auth.json", LONG);
        put(h, ".cursor/rules/style.mdc", LONG);
        put(h, "Projects/app/AGENTS.md", LONG);
        put(h, "Projects/app/CLAUDE.md", LONG);
        put(h, "Projects/app/.cursorrules", LONG);
        put(h, "Projects/app/.cursor/rules/ui.mdc", LONG);
        put(h, "Projects/app/node_modules/dep/AGENTS.md", LONG);
        put(h, "Library/Deep/AGENTS.md", LONG);
        put(h, "Downloads/AGENTS.md", LONG);
        put(h, "Documents/AGENTS.md", LONG);
        let found = agents(h);
        let mut titles: Vec<_> = found.files.iter().map(|f| f.title.clone()).collect();
        titles.sort();
        assert_eq!(
            titles,
            [
                "Claude memory · token-economics",
                "Claude rules · web",
                "Claude · CLAUDE",
                "Codex memory · note",
                "Codex · AGENTS",
                "Cursor rules · style",
                "app · AGENTS",
                "app · CLAUDE",
                "app · Cursor rules · ui",
                "app · cursorrules",
            ]
            .map(String::from)
        );
    }

    #[test]
    fn text_is_redacted_and_private_or_binary_files_are_never_read() {
        let dir = tempfile::tempdir().unwrap();
        put(
            dir.path(),
            "a.md",
            "We talked about pricing.\npassword: hunter2hunter2\nCall Ana on Friday.",
        );
        let t = text(&dir.path().join("a.md")).unwrap();
        assert!(t.contains("pricing") && t.contains("password:") && !t.contains("hunter2"));
        put(dir.path(), "tiny.md", "hi");
        assert!(
            text(&dir.path().join("tiny.md")).is_none(),
            "too short to learn from"
        );
        put(
            dir.path(),
            "bin.txt",
            "abc\0def and a long enough line of text",
        );
        assert!(text(&dir.path().join("bin.txt")).is_none());
        put(dir.path(), ".env", "KEY=value that is long enough to count");
        assert!(text(&dir.path().join(".env")).is_none());
        let long = "x".repeat(MAX_CHARS + 500);
        put(dir.path(), "long.md", &long);
        assert_eq!(
            text(&dir.path().join("long.md")).unwrap().chars().count(),
            MAX_CHARS
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pdf_and_office_text_come_out_through_the_system_tools() {
        let dir = tempfile::tempdir().unwrap();
        let stream = "BT /F1 18 Tf 20 100 Td (Quarterly pricing decision for Pilot) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = vec![];
        for (i, o) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for off in offsets {
            pdf.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        put(dir.path(), "plan.pdf", &pdf);
        let t = text(&dir.path().join("plan.pdf")).expect("pdf text");
        assert!(t.contains("Quarterly pricing decision"), "{t}");
        put(
            dir.path(),
            "memo.rtf",
            r"{\rtf1\ansi Meeting memo: we decided to ship the Pilot on Friday.}",
        );
        let t = text(&dir.path().join("memo.rtf")).expect("rtf text");
        assert!(t.contains("ship the Pilot on Friday"), "{t}");
    }
}
