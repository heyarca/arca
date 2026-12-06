//! Threads that know about each other: which threads are active, where each works (project
//! folder or its own worktree), which files each touched lately, and which pairs collide: two
//! threads in one folder without separate worktrees, or two threads that touched the same file.
//! `GET /v3/chat/map` answers with all of it; Chat shows the banner, World draws the line.
use super::*;
use std::collections::{BTreeSet, HashMap};
use time::OffsetDateTime;

/// A thread that worked within this window still counts as active (and its edits as recent).
const ACTIVE_SECS: i64 = 2 * 3600;
/// Files listed per thread and per overlap; the banner names a few, never the whole tree.
const MAX_FILES: usize = 20;
const OVERLAP_FILES: usize = 8;
/// One map read serves every poller inside this window (Chat, the main panel and World).
const CACHE_MS: u128 = 1500;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Active {
    pub id: String,
    pub title: String,
    pub project: String,
    pub project_title: Option<String>,
    /// The canonical folder it works in.
    pub folder: String,
    /// The project's own folder (the same as `folder` unless the thread has a worktree).
    pub root: String,
    pub own_worktree: bool,
    pub branch: Option<String>,
    /// "working", "blocked" (waits on the person or another thread) or "idle" (recently active).
    pub status: &'static str,
    pub files: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Overlap {
    pub a: String,
    pub b: String,
    /// "folder": one folder, no separate worktrees. "file": both touched the same file.
    pub kind: &'static str,
    pub files: Vec<String>,
}

fn at(value: &Value) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(
        value.as_str()?,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()
}

fn canonical(path: &str) -> String {
    std::fs::canonicalize(path).map_or_else(
        |_| path.trim_end_matches('/').to_owned(),
        |p| p.to_string_lossy().into_owned(),
    )
}

/// What a thread is doing now, or None when it is not active.
pub(super) fn thread_status(t: &Value, now: OffsetDateTime) -> Option<&'static str> {
    if t["pendingRuntimeRequest"].is_object()
        && t["pendingRuntimeRequest"]["kind"] != "auth_refresh"
        || t["blockedOnThreadWait"] == true
    {
        return Some("blocked");
    }
    if turns::in_progress(&json!({"status": t["status"]})) {
        return Some("working");
    }
    if t["settledOverride"] == "settled" {
        return None;
    }
    let last = at(&t["latestRunCompletedAt"]).or_else(|| at(&t["updatedAt"]))?;
    ((now - last).whole_seconds() < ACTIVE_SECS && t["latestRunId"].is_string()).then_some("idle")
}

/// The active threads of the shell with their folders; files are filled in afterwards.
pub(super) fn active(
    shell: &Value,
    hidden: Option<&str>,
    scratch: &Value,
    now: OffsetDateTime,
) -> Vec<Active> {
    let projects: HashMap<&str, (&str, Option<&str>)> = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["id"] != *scratch && p["archivedAt"].is_null())
        .filter_map(|p| {
            Some((
                p["id"].as_str()?,
                (p["workspaceRoot"].as_str()?, p["title"].as_str()),
            ))
        })
        .collect();
    shell["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let id = t["id"]
                .as_str()
                .filter(|id| valid_thread_id(id) && hidden != Some(*id))?;
            if t["archivedAt"].is_string()
                || t["createdBy"] == "system"
                || t["lineage"]["sideChat"] == true
                || t["lineage"]["relationshipToParent"] == "subagent"
            {
                return None;
            }
            let project = t["projectId"].as_str()?;
            let (root, project_title) = projects.get(project)?;
            let status = thread_status(t, now)?;
            let worktree = t["worktreePath"]
                .as_str()
                .filter(|w| canonical(w) != canonical(root));
            Some(Active {
                id: id.to_owned(),
                title: t["title"].as_str().unwrap_or("").chars().take(80).collect(),
                project: project.to_owned(),
                project_title: project_title.map(str::to_owned),
                folder: canonical(worktree.unwrap_or(root)),
                root: canonical(root),
                own_worktree: worktree.is_some(),
                branch: t["branch"].as_str().map(str::to_owned),
                status,
                files: BTreeSet::new(),
            })
        })
        .collect()
}

/// A path the engine reported, relative to the folder when it lies inside it.
pub(super) fn relative(folder: &str, path: &str) -> Option<String> {
    let path = path.trim_end();
    if path.is_empty() {
        return None;
    }
    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return Some(path.trim_start_matches("./").to_owned());
    }
    let real = canonical(path);
    let inside = std::path::Path::new(&real)
        .strip_prefix(folder)
        .ok()
        .or_else(|| p.strip_prefix(folder).ok());
    Some(inside.map_or(real.clone(), |r| r.to_string_lossy().into_owned()))
}

/// Files each thread changed lately: its file edits and ready checkpoints since `since`, read
/// straight from the engine's projection (read-only), so no thread detail is loaded.
pub(super) fn recent_files(
    db: &std::path::Path,
    ids: &[&str],
    since: &str,
) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(conn) =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return out;
    };
    let list = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
    let mut read = |sql: &str, pick: &dyn Fn(&Value) -> Vec<String>| {
        let Ok(mut q) = conn.prepare(sql) else { return };
        let rows = q.query_map(rusqlite::params![list, since], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        });
        for (thread, payload) in rows.into_iter().flatten().flatten() {
            if let Ok(v) = serde_json::from_str::<Value>(&payload) {
                out.entry(thread).or_default().extend(pick(&v));
            }
        }
    };
    read(
        "SELECT thread_id, payload_json FROM orchestration_v2_projection_turn_items
         WHERE type = 'file_change' AND thread_id IN (SELECT value FROM json_each(?1)) AND updated_at >= ?2",
        &|v| v["fileName"].as_str().map(str::to_owned).into_iter().collect(),
    );
    read(
        "SELECT thread_id, payload_json FROM orchestration_v2_projection_checkpoints
         WHERE status = 'ready' AND thread_id IN (SELECT value FROM json_each(?1)) AND captured_at >= ?2",
        &|v| v["files"].as_array().into_iter().flatten().filter_map(|f| f["path"].as_str().map(str::to_owned)).collect(),
    );
    out
}

/// Uncommitted files of a folder (`git status`), at most 200. Unreadable reads as none.
pub(super) fn dirty(folder: &str) -> Vec<String> {
    std::process::Command::new("git")
        .args([
            "-C",
            folder,
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            o.stdout
                .split(|b| *b == 0)
                .filter(|e| e.len() > 3)
                .map(|e| String::from_utf8_lossy(&e[3..]).into_owned())
                .take(200)
                .collect()
        })
        .unwrap_or_default()
}

/// Files a worktree changed against the project folder's branch: committed since their merge base,
/// plus uncommitted. Unreadable reads as none.
pub(super) fn worktree_changes(folder: &str, root: &str) -> Vec<String> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let mut out = dirty(folder);
    let base = projects::worktree_branch(root)
        .and_then(|b| git(&["merge-base", "HEAD", &format!("refs/heads/{b}")]));
    if let Some(base) = base
        .map(|b| b.trim().to_owned())
        .filter(|b| b.len() >= 7 && b.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        out.extend(
            git(&["diff", "--name-only", &base, "HEAD"])
                .into_iter()
                .flat_map(|o| o.lines().map(str::to_owned).collect::<Vec<_>>()),
        );
    }
    out.sort();
    out.dedup();
    out.truncate(200);
    out
}

/// The pairs that collide. A shared folder counts once one of the two is working or waiting; a
/// shared file counts whenever both touched it lately, worktrees or not (it will conflict).
pub(super) fn overlaps(threads: &[Active], dirty_of: &dyn Fn(&str) -> Vec<String>) -> Vec<Overlap> {
    let mut out = vec![];
    for (i, a) in threads.iter().enumerate() {
        for b in &threads[i + 1..] {
            if a.project != b.project {
                continue;
            }
            let shared: Vec<String> = a.files.intersection(&b.files).cloned().collect();
            let same_folder = a.folder == b.folder && !a.own_worktree && !b.own_worktree;
            let live = a.status != "idle" || b.status != "idle";
            let (kind, mut files) = if same_folder && (live || !shared.is_empty()) {
                let files = if shared.is_empty() {
                    let touched: BTreeSet<_> = a.files.union(&b.files).collect();
                    let dirty = dirty_of(&a.folder);
                    let mine: Vec<String> = dirty
                        .iter()
                        .filter(|f| touched.contains(f))
                        .cloned()
                        .collect();
                    if mine.is_empty() { dirty } else { mine }
                } else {
                    shared
                };
                ("folder", files)
            } else if !shared.is_empty() {
                ("file", shared)
            } else {
                continue;
            };
            files.truncate(OVERLAP_FILES);
            out.push(Overlap {
                a: a.id.clone(),
                b: b.id.clone(),
                kind,
                files,
            });
        }
    }
    out
}

fn row(t: &Active) -> Value {
    json!({"id":t.id,"title":t.title,"projectId":t.project,"projectTitle":t.project_title,"folder":t.folder,
        "ownWorktree":t.own_worktree,"branch":t.branch,"status":t.status,
        "files":t.files.iter().take(MAX_FILES).collect::<Vec<_>>()})
}

pub(super) fn map_view(threads: &[Active], found: &[Overlap]) -> Value {
    json!({
        "threads": threads.iter().map(row).collect::<Vec<_>>(),
        "overlaps": found.iter().map(|o| json!({"threads":[o.a, o.b],"kind":o.kind,"files":o.files})).collect::<Vec<_>>(),
    })
}

static CACHE: std::sync::Mutex<Option<(std::time::Instant, Value)>> = std::sync::Mutex::new(None);

/// The thread map, read at most once per `CACHE_MS` however many screens poll it.
pub(super) async fn compute(s: &App) -> Result<Value> {
    if let Some((when, value)) = CACHE.lock().unwrap().as_ref()
        && when.elapsed().as_millis() < CACHE_MS
    {
        return Ok(value.clone());
    }
    // Nothing runs while the engine is down, and a poll must not start it.
    let (shell, scratch) = {
        let mut guard = s.engine.lock().await;
        let Some(engine) = guard.as_mut() else {
            return Ok(map_view(&[], &[]));
        };
        if !s.engine_child.alive().await {
            return Ok(map_view(&[], &[]));
        }
        let shell = engine.read("/api/orchestration/shell").await?;
        (
            shell,
            engine
                .rpc
                .unary("projects.ensureScratch", &json!({}))
                .await?,
        )
    };
    let now = OffsetDateTime::now_utc();
    let mut threads = active(
        &shell,
        s.memory.memory_thread().as_deref(),
        &scratch["projectId"],
        now,
    );
    let since = (now - time::Duration::seconds(ACTIVE_SECS))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    let db = s.state.join("engine/userdata/statev2.sqlite");
    let value = tokio::task::spawn_blocking(move || {
        let ids: Vec<&str> = threads.iter().map(|t| t.id.as_str()).collect();
        let mut files = recent_files(&db, &ids, &since);
        for t in &mut threads {
            // A worktree holds exactly its own work: what it changed against the project's branch.
            // Edits a moved thread made in the project folder earlier no longer count.
            if t.own_worktree {
                t.files.extend(worktree_changes(&t.folder, &t.root));
                continue;
            }
            for path in files.remove(&t.id).unwrap_or_default() {
                if let Some(rel) = relative(&t.folder, &path) {
                    t.files.insert(rel);
                }
            }
        }
        let found = overlaps(&threads, &|folder| dirty(folder));
        map_view(&threads, &found)
    })
    .await
    .map_err(|_| Failure("could not read the thread map"))?;
    *CACHE.lock().unwrap() = Some((std::time::Instant::now(), value.clone()));
    Ok(value)
}

/// The thread's projection once its new worktree is bound (checked every 250 ms, at most 30 s).
pub(super) async fn bound_worktree(s: &App, id: &str, mut projection: Value) -> Result<Value> {
    for _ in 0..120 {
        if projection["thread"]["worktreePath"].is_string() {
            return Ok(projection);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        projection = s.detail(id).await?;
    }
    Err(Failure("the new worktree was not ready in time"))
}

/// Whether an active thread works in this project's own folder (not a worktree of it) and the
/// folder can take a worktree.
pub(super) async fn folder_busy(s: &App, project: &str) -> bool {
    let Ok(map) = compute(s).await else {
        return false;
    };
    let busy = map["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["projectId"] == project && t["ownWorktree"] == false);
    busy.and_then(|t| t["folder"].as_str())
        .is_some_and(|folder| projects::worktree_branch(folder).is_some())
}

/// `GET /v3/chat/map`: running, blocked and recently active threads, and the pairs that collide.
pub(super) async fn map(State(s): State<App>) -> Result<Json<Value>> {
    let mut value = compute(&s).await?;
    value["captain"] = super::captain::runs_view(&s);
    Ok(Json(value))
}

/// The branch a moved thread gets: `arca/<words of the title>-<6 hex>`, only safe ref characters.
pub(super) fn move_branch(title: &str, id: &str) -> String {
    let words: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join("-");
    let slug = if words.is_empty() {
        "thread".to_owned()
    } else {
        words.chars().take(40).collect()
    };
    format!(
        "arca/{}-{}",
        slug.trim_end_matches('-'),
        &id[..6.min(id.len())]
    )
}

/// `POST /v3/chat/threads/{id}/move-to-worktree`: gives a thread that shares its project folder a
/// new worktree off the folder's current branch (T3's worktree handoff). Only between runs, so no
/// run loses its folder midway; files it already changed stay in the project folder.
pub(super) async fn move_to_worktree(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    let _turn = s.admit_turn()?;
    let p = s.detail(&id).await?;
    let refuse = |message: &str| {
        (
            StatusCode::CONFLICT,
            Json(json!({"code":"conflict","message":message})),
        )
            .into_response()
    };
    if p["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .any(turns::in_progress)
    {
        return Ok(refuse("the thread is working; move it when the run ends"));
    }
    if p["thread"]["worktreePath"].is_string() {
        return Ok(refuse("the thread already has its own worktree"));
    }
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let root = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == p["thread"]["projectId"])
        .and_then(|x| x["workspaceRoot"].as_str())
        .ok_or(Failure("unknown project"))?
        .to_owned();
    let base = projects::worktree_branch(&root)
        .ok_or(Failure("a worktree needs a Git folder on a branch"))?;
    let branch = move_branch(p["thread"]["title"].as_str().unwrap_or(""), &id);
    let rpc = s.rpc().await?;
    let made = rpc
        .unary(
            "vcs.createWorktree",
            &json!({"cwd":root,"refName":base,"newRefName":branch,"path":null}),
        )
        .await?;
    let (Some(path), Some(name)) = (
        made["worktree"]["path"].as_str(),
        made["worktree"]["refName"].as_str(),
    ) else {
        return Err(Failure("incompatible engine response"));
    };
    let bound = rpc
        .unary(
            "orchestration.dispatchCommand",
            &json!({"type":"thread.metadata.update","commandId":random_id(),"threadId":id,
                "branch":name,"worktreePath":path,"expectedWorktreePath":null}),
        )
        .await;
    if let Err(e) = bound {
        // Nothing points at the new worktree; take it down again (it is empty).
        let _ = rpc
            .unary("vcs.removeWorktree", &json!({"cwd":root,"path":path}))
            .await;
        return Err(e.into());
    }
    *CACHE.lock().unwrap() = None;
    let _rows = list(State(s)).await?;
    Ok(Json(json!({"worktreePath":path,"branch":name})).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> OffsetDateTime {
        OffsetDateTime::parse(
            "2026-12-04T10:00:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
    }
    fn id(n: u8) -> String {
        format!("{n:02x}").repeat(32)
    }
    fn shell_thread(n: u8, status: &str, worktree: Option<&str>) -> Value {
        json!({"id":id(n),"projectId":"p","title":format!("T{n}"),"status":status,"worktreePath":worktree,
            "updatedAt":"2026-12-04T09:50:00Z","latestRunId":"r","latestRunCompletedAt":"2026-12-04T09:50:00Z",
            "lineage":{"parentThreadId":null,"relationshipToParent":null},"pendingRuntimeRequest":null,"archivedAt":null})
    }
    fn act(n: u8, folder: &str, own: bool, status: &'static str, files: &[&str]) -> Active {
        Active {
            id: id(n),
            title: format!("T{n}"),
            project: "p".into(),
            project_title: None,
            folder: folder.into(),
            root: "/repo".into(),
            own_worktree: own,
            branch: None,
            status,
            files: files.iter().map(|f| f.to_string()).collect(),
        }
    }

    #[test]
    fn active_threads_skip_old_settled_archived_scratch_and_subagents() {
        let mut old = shell_thread(3, "idle", None);
        old["latestRunCompletedAt"] = json!("2026-12-04T06:00:00Z");
        let mut settled = shell_thread(4, "idle", None);
        settled["settledOverride"] = json!("settled");
        let mut sub = shell_thread(5, "running", None);
        sub["lineage"]["relationshipToParent"] = json!("subagent");
        let mut archived = shell_thread(6, "running", None);
        archived["archivedAt"] = json!("2026-12-04T09:00:00Z");
        let mut scratch = shell_thread(7, "running", None);
        scratch["projectId"] = json!("s");
        let mut waiting = shell_thread(8, "running", None);
        waiting["pendingRuntimeRequest"] = json!({"kind":"command_approval"});
        let mut never = shell_thread(9, "idle", None);
        never["latestRunId"] = Value::Null;
        let shell = json!({"projects":[{"id":"p","workspaceRoot":"/repo","title":"Repo","archivedAt":null},{"id":"s","workspaceRoot":"/scratch","archivedAt":null}],
            "threads":[shell_thread(1,"running",None),shell_thread(2,"idle",Some("/wt/two")),old,settled,sub,archived,scratch,waiting,never]});
        let rows = active(&shell, None, &json!("s"), now());
        let ids: Vec<_> = rows
            .iter()
            .map(|t| (t.id.clone(), t.status, t.own_worktree))
            .collect();
        assert_eq!(
            ids,
            vec![
                (id(1), "working", false),
                (id(2), "idle", true),
                (id(8), "blocked", false)
            ]
        );
        assert_eq!(rows[0].folder, "/repo");
        assert_eq!(rows[1].folder, "/wt/two");
        assert_eq!(rows[0].project_title.as_deref(), Some("Repo"));
        assert!(
            active(&shell, Some(&id(1)), &json!("s"), now())
                .iter()
                .all(|t| t.id != id(1))
        );
    }

    #[test]
    fn a_shared_folder_without_worktrees_overlaps_once_someone_works() {
        let dirty = |_: &str| vec!["a.txt".to_owned(), "b.txt".to_owned()];
        // Both in the project folder, one working, no shared file yet: the folder's dirty files.
        let found = overlaps(
            &[
                act(1, "/repo", false, "working", &[]),
                act(2, "/repo", false, "idle", &[]),
            ],
            &dirty,
        );
        assert_eq!(
            found,
            vec![Overlap {
                a: id(1),
                b: id(2),
                kind: "folder",
                files: vec!["a.txt".into(), "b.txt".into()]
            }]
        );
        // The dirty files they touched come first; a shared file wins over dirty files.
        let found = overlaps(
            &[
                act(1, "/repo", false, "working", &["b.txt"]),
                act(2, "/repo", false, "idle", &["c.txt"]),
            ],
            &dirty,
        );
        assert_eq!(found[0].files, vec!["b.txt".to_owned()]);
        let found = overlaps(
            &[
                act(1, "/repo", false, "working", &["a.txt", "z.rs"]),
                act(2, "/repo", false, "idle", &["z.rs"]),
            ],
            &dirty,
        );
        assert_eq!(found[0].files, vec!["z.rs".to_owned()]);
        // Two resting threads in one folder with nothing shared are left alone.
        assert!(
            overlaps(
                &[
                    act(1, "/repo", false, "idle", &["a"]),
                    act(2, "/repo", false, "idle", &["b"])
                ],
                &dirty
            )
            .is_empty()
        );
    }

    #[test]
    fn worktrees_only_overlap_on_a_shared_file_and_projects_never_mix() {
        let none = |_: &str| vec![];
        assert!(
            overlaps(
                &[
                    act(1, "/repo", false, "working", &["a.rs"]),
                    act(2, "/wt/2", true, "working", &["b.rs"])
                ],
                &none
            )
            .is_empty()
        );
        let found = overlaps(
            &[
                act(1, "/wt/1", true, "working", &["src/a.rs", "x"]),
                act(2, "/wt/2", true, "idle", &["src/a.rs"]),
            ],
            &none,
        );
        assert_eq!(
            found,
            vec![Overlap {
                a: id(1),
                b: id(2),
                kind: "file",
                files: vec!["src/a.rs".into()]
            }]
        );
        let mut other = act(2, "/repo", false, "working", &["a.rs"]);
        other.project = "q".into();
        assert!(
            overlaps(
                &[act(1, "/repo", false, "working", &["a.rs"]), other],
                &none
            )
            .is_empty()
        );
        // Three threads in one folder: every pair is named.
        let three = [
            act(1, "/repo", false, "working", &[]),
            act(2, "/repo", false, "working", &[]),
            act(3, "/repo", false, "idle", &[]),
        ];
        assert_eq!(overlaps(&three, &none).len(), 3);
    }

    #[test]
    fn engine_paths_become_folder_relative_and_branch_names_are_safe() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = canonical(tmp.path().to_str().unwrap());
        std::fs::write(tmp.path().join("a.txt"), "").unwrap();
        assert_eq!(
            relative(&folder, tmp.path().join("a.txt").to_str().unwrap()).as_deref(),
            Some("a.txt")
        );
        assert_eq!(relative(&folder, "./src/b.rs").as_deref(), Some("src/b.rs"));
        assert_eq!(
            relative(&folder, "/elsewhere/c.rs").as_deref(),
            Some("/elsewhere/c.rs")
        );
        assert_eq!(relative(&folder, "  "), None);
        assert_eq!(
            move_branch("Fix the login; rm -rf /", &id(0xab)),
            "arca/fix-the-login-rm-rf-ababab"
        );
        assert_eq!(move_branch("한글 제목", &id(1)), "arca/thread-010101");
        assert!(move_branch(&"x".repeat(200), &id(1)).len() < 60);
    }

    #[test]
    fn recent_files_reads_edits_and_ready_checkpoints_inside_the_window() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("state.sqlite");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE orchestration_v2_projection_turn_items (turn_item_id TEXT, thread_id TEXT, type TEXT, updated_at TEXT, payload_json TEXT);
             CREATE TABLE orchestration_v2_projection_checkpoints (checkpoint_id TEXT, thread_id TEXT, status TEXT, captured_at TEXT, payload_json TEXT);
             INSERT INTO orchestration_v2_projection_turn_items VALUES
               ('1','t1','file_change','2026-12-04T09:00:00Z','{\"fileName\":\"/repo/a.txt\"}'),
               ('2','t1','file_change','2026-12-01T09:00:00Z','{\"fileName\":\"/repo/old.txt\"}'),
               ('3','t1','command_execution','2026-12-04T09:00:00Z','{\"fileName\":\"/repo/no.txt\"}'),
               ('4','t3','file_change','2026-12-04T09:00:00Z','{\"fileName\":\"/repo/other.txt\"}');
             INSERT INTO orchestration_v2_projection_checkpoints VALUES
               ('c1','t2','ready','2026-12-04T09:10:00Z','{\"files\":[{\"path\":\"b.txt\"},{\"path\":\"c.txt\"}]}'),
               ('c2','t2','error','2026-12-04T09:10:00Z','{\"files\":[{\"path\":\"bad.txt\"}]}');",
        )
        .unwrap();
        drop(conn);
        let files = recent_files(&db, &["t1", "t2"], "2026-12-04T08:00:00Z");
        assert_eq!(files.get("t1"), Some(&vec!["/repo/a.txt".to_owned()]));
        assert_eq!(
            files.get("t2"),
            Some(&vec!["b.txt".to_owned(), "c.txt".to_owned()])
        );
        assert!(!files.contains_key("t3"));
        assert!(recent_files(&tmp.path().join("missing.sqlite"), &["t1"], "x").is_empty());
    }

    #[test]
    fn dirty_lists_uncommitted_files_of_a_real_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().to_str().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C", repo])
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "first"]);
        assert!(dirty(repo).is_empty());
        std::fs::write(tmp.path().join("a b.txt"), "x").unwrap();
        assert_eq!(dirty(repo), vec!["a b.txt".to_owned()]);
        assert!(dirty(tmp.path().join("missing").to_str().unwrap()).is_empty());
    }

    #[test]
    fn a_worktree_counts_what_it_changed_against_the_project_branch() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let wt = tmp.path().join("wt");
        let git = |dir: &std::path::Path, args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
                    .arg(dir)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "{args:?}"
            )
        };
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("old.txt"), "x").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "first"]);
        git(
            &repo,
            &["worktree", "add", "-q", "-b", "side", wt.to_str().unwrap()],
        );
        let (w, r) = (wt.to_str().unwrap(), repo.to_str().unwrap());
        assert!(worktree_changes(w, r).is_empty());
        std::fs::write(wt.join("done.txt"), "x").unwrap();
        git(&wt, &["add", "."]);
        git(&wt, &["commit", "-q", "-m", "work"]);
        std::fs::write(wt.join("wip.txt"), "x").unwrap();
        // The project branch moving on does not count as the worktree's work.
        std::fs::write(repo.join("main-only.txt"), "x").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "main moves"]);
        assert_eq!(
            worktree_changes(w, r),
            vec!["done.txt".to_owned(), "wip.txt".to_owned()]
        );
    }
}
