//! Projects: real folders the chat can work in, through the engine's own project records.
use super::*;

/// Projects the person added, newest first. The scratch project behind plain chats is not one.
pub(super) async fn list(State(s): State<App>) -> Result<Json<Value>> {
    let scratch = s
        .rpc()
        .await?
        .unary("projects.ensureScratch", &json!({}))
        .await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    Ok(Json(json!(rows(&shell, &scratch["projectId"]))))
}

fn project_row(p: &Value) -> Value {
    let can_worktree = p["workspaceRoot"]
        .as_str()
        .and_then(worktree_branch)
        .is_some();
    json!({"id":p["id"],"title":p["title"],"workspaceRoot":p["workspaceRoot"],"createdAt":p["createdAt"],"canWorktree":can_worktree})
}

fn worktree_branch(root: &str) -> Option<String> {
    std::process::Command::new("git")
        .args(["-C", root, "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty() && b != "HEAD")
}

fn rows(shell: &Value, scratch: &Value) -> Vec<Value> {
    let mut rows = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["id"] != *scratch && p["archivedAt"].is_null())
        .map(project_row)
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
    rows
}

#[derive(Deserialize)]
pub(super) struct Add {
    path: String,
}

/// Adds a folder as a project, or returns the project that already has that folder.
pub(super) async fn add(State(s): State<App>, Json(input): Json<Add>) -> Result<Json<Value>> {
    let path = std::path::Path::new(&input.path);
    if !path.is_absolute() || !path.is_dir() {
        return Err(Failure("choose an existing folder"));
    }
    let root = path.canonicalize()?.to_string_lossy().into_owned();
    let rpc = s.rpc().await?;
    let scratch = rpc.unary("projects.ensureScratch", &json!({})).await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    if let Some(found) = rows(&shell, &scratch["projectId"])
        .into_iter()
        .find(|p| p["workspaceRoot"] == root)
    {
        return Ok(Json(found));
    }
    let title = path
        .file_name()
        .map_or_else(|| root.clone(), |n| n.to_string_lossy().into_owned());
    let p = rpc
        .unary(
            "projects.mutate",
            &json!({"type":"project.create","commandId":random_id(),"projectId":random_id(),
                "title":title,"workspaceRoot":root,"defaultModelSelection":null}),
        )
        .await?;
    Ok(Json(project_row(&p)))
}

/// The project a new chat runs in and how: the project folder itself, or a new worktree of it
/// off a local branch (the checked-out one unless `base_ref` names another). Without a project
/// the chat runs in the scratch folder.
pub(super) async fn workspace(
    s: &App,
    rpc: &T3Client,
    project: Option<&str>,
    worktree: bool,
    base_ref: Option<&str>,
) -> Result<(Value, Value)> {
    let Some(id) = project else {
        let scratch = rpc.unary("projects.ensureScratch", &json!({})).await?;
        return Ok((scratch["projectId"].clone(), json!({"type":"root"})));
    };
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let p = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id)
        .ok_or(Failure("unknown project"))?;
    if !worktree {
        return Ok((p["id"].clone(), json!({"type":"root"})));
    }
    let root = p["workspaceRoot"]
        .as_str()
        .ok_or(Failure("unknown project"))?;
    let branch = match base_ref {
        None => {
            worktree_branch(root).ok_or(Failure("a worktree needs a Git folder on a branch"))?
        }
        Some(want) => {
            let refs = super::git::local_refs(rpc, root).await?;
            listed_branch(&refs, want)
                .ok_or(Failure("choose a local branch of this project"))?
                .to_owned()
        }
    };
    Ok((p["id"].clone(), json!({"type":"worktree","baseRef":branch})))
}

// An empty record quarantines a launch even if either process restarts mid-setup.
// A completed record binds workspace access to the path the engine confirmed.
fn worktree_record(state: &std::path::Path, id: &str) -> PathBuf {
    state.join("isolated-threads").join(id)
}

pub(super) fn record_worktree(state: &std::path::Path, id: &str, path: &str) -> Result<()> {
    use std::io::Write;

    let directory = state.join("isolated-threads");
    std::fs::create_dir_all(&directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(&directory)?;
    temp.write_all(path.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(worktree_record(state, id))
        .map_err(|e| e.error)?;
    std::fs::File::open(&directory)?.sync_all()?;
    std::fs::File::open(state)?.sync_all()?;
    Ok(())
}

pub(super) fn require_worktree(state: &std::path::Path, id: &str, thread: &Value) -> Result<()> {
    if !valid_thread_id(id) {
        return Err(Failure("unknown chat thread"));
    }
    match std::fs::read_to_string(worktree_record(state, id)) {
        Ok(path) if path.is_empty() => Err(Failure("worktree setup did not complete")),
        Ok(path) if thread["worktreePath"] != path || !std::path::Path::new(&path).is_dir() => {
            Err(Failure("the isolated worktree is unavailable"))
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// The engine accepts a launch before checkout and workspace setup finish. Hold the
/// first send until the engine reports success and the isolated path is bound.
pub(super) async fn await_worktree(s: &App, rpc: &T3Client, id: &str) -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(120), async {
        let mut stream = rpc
            .stream("subscribeWorktreeSetup", &json!({"threadId":id}))
            .await?;
        while let Some(setup) = stream.next().await {
            let setup = setup?;
            match setup["phase"].as_str() {
                Some("done") => {
                    let projection = s.projection(id).await?;
                    let path = setup["worktreePath"]
                        .as_str()
                        .filter(|path| !path.is_empty())
                        .ok_or(Failure("worktree setup finished without a checkout"))?;
                    if projection["thread"]["worktreePath"] != path
                        || !std::path::Path::new(path).is_dir()
                    {
                        return Err(Failure("worktree is not attached to the thread"));
                    }
                    return Ok(projection);
                }
                Some("failed" | "cancelled") => return Err(Failure("worktree setup failed")),
                _ => {}
            }
        }
        Err(Failure("worktree setup stream closed"))
    })
    .await
    .map_err(|_| Failure("worktree setup timed out"))?
}

pub(super) async fn retire_unprepared(rpc: &T3Client, id: &str) {
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        let _ = rpc
            .unary("worktreeSetup.cancel", &json!({"threadId":id}))
            .await;
        let _ = rpc
            .unary(
                "orchestration.dispatchCommand",
                &json!({"type":"thread.delete","commandId":random_id(),"threadId":id}),
            )
            .await;
    })
    .await;
}

/// `want` only if the engine listed it as a local branch, so caller text never reaches git.
fn listed_branch<'a>(refs: &'a Value, want: &str) -> Option<&'a str> {
    super::git::local_names(refs)
        .into_iter()
        .find(|name| *name == want)
}

/// The local branches a new worktree can start from, and the checked-out one.
pub(super) async fn branches(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let root = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id)
        .and_then(|p| p["workspaceRoot"].as_str())
        .ok_or(Failure("unknown project"))?;
    let refs = super::git::local_refs(&s.rpc().await?, root).await?;
    Ok(Json(super::git::branch_list(&refs)))
}

/// Whether `git status` shows nothing to lose in the worktree. Unreadable counts as not clean.
fn worktree_clean(path: &str) -> bool {
    std::process::Command::new("git")
        .args(["-C", path, "status", "--porcelain", "--untracked-files=all"])
        .output()
        .is_ok_and(|o| o.status.success() && o.stdout.is_empty())
}

/// After a thread is deleted: takes down the worktree it owned unless it holds uncommitted work
/// or another thread still uses it. Returns the path when the worktree stays.
pub(super) async fn drop_worktree(
    s: &App,
    rpc: &T3Client,
    project: &Value,
    path: &str,
) -> Option<String> {
    let keep = || Some(path.to_owned());
    if !std::path::Path::new(path).exists() {
        return None;
    }
    let shell = match s.engine().await {
        Ok(engine) => engine.read("/api/orchestration/shell").await.ok(),
        Err(_) => None,
    };
    let Some(shell) = shell else {
        return keep();
    };
    let in_use = shell["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["worktreePath"] == path);
    let root = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == *project)
        .and_then(|p| p["workspaceRoot"].as_str());
    let (Some(root), false) = (root, in_use) else {
        return keep();
    };
    if root == path || !worktree_clean(path) {
        return keep();
    }
    match rpc
        .unary("vcs.removeWorktree", &json!({"cwd":root,"path":path}))
        .await
    {
        Ok(_) => None,
        Err(_) => keep(),
    }
}

/// Files the agent changed in this thread, summed over its checkpoints.
// ponytail: per-checkpoint summaries summed; a file edited back and forth over-counts. Use the
// full-thread diff numstat if exact totals matter.
pub(super) fn changes(p: &Value) -> Value {
    let mut files: Vec<(String, u64, u64)> = vec![];
    for c in p["checkpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["status"] == "ready")
    {
        for f in c["files"].as_array().into_iter().flatten() {
            let Some(path) = f["path"].as_str() else {
                continue;
            };
            let (a, d) = (
                f["additions"].as_u64().unwrap_or(0),
                f["deletions"].as_u64().unwrap_or(0),
            );
            match files.iter_mut().find(|(p, ..)| p == path) {
                Some(row) => {
                    row.1 += a;
                    row.2 += d;
                }
                None => files.push((path.to_owned(), a, d)),
            }
        }
    }
    json!(
        files
            .into_iter()
            .map(|(path, a, d)| json!({"path":path,"additions":a,"deletions":d}))
            .collect::<Vec<_>>()
    )
}

pub(super) fn last_turn(p: &Value) -> Option<u64> {
    let completed: std::collections::HashSet<_> = p["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["status"] == "completed")
        .filter_map(|r| r["id"].as_str())
        .collect();
    p["checkpoints"]
        .as_array()?
        .iter()
        .filter(|c| {
            c["status"] == "ready" && c["runId"].as_str().is_some_and(|id| completed.contains(id))
        })
        .filter_map(|c| c["appRunOrdinal"].as_u64())
        .max()
}

/// Whether the thread lives in the scratch project behind plain chats (`scratch` is the engine's
/// `projects.ensureScratch` answer, or None when it could not be read).
pub(super) fn in_scratch(p: &Value, scratch: Option<&Value>) -> bool {
    scratch.is_some_and(|s| !s["projectId"].is_null() && s["projectId"] == p["thread"]["projectId"])
}

pub(super) fn missing_changes(p: &Value) -> bool {
    let ready = last_turn(p);
    p["checkpoints"].as_array().into_iter().flatten().any(|c| {
        c["status"] != "stale"
            && c["appRunOrdinal"]
                .as_u64()
                .is_some_and(|n| ready.is_none_or(|last| n > last))
    })
}

/// The folder the thread works in: its worktree, or its project's folder.
pub(super) async fn folder(s: &App, p: &Value) -> Result<String> {
    if let Some(w) = p["thread"]["worktreePath"].as_str() {
        return Ok(w.to_owned());
    }
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == p["thread"]["projectId"])
        .and_then(|x| x["workspaceRoot"].as_str())
        .map(str::to_owned)
        .ok_or(Failure("unknown project"))
}

/// Opens the thread's folder in the first editor the engine finds on this Mac.
pub(super) async fn open_editor(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let cwd = folder(&s, &p).await?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let editor = cfg["availableEditors"][0]
        .as_str()
        .ok_or(Failure("no editor found on this Mac"))?;
    rpc.unary(
        "shell.openInEditor",
        &json!({"cwd":cwd,"editor":editor,"position":{}}),
    )
    .await?;
    Ok(Json(json!({"editor":editor})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_branch_must_be_one_the_engine_listed_as_local() {
        let refs = json!({"refs":[
            {"name":"work","current":true},{"name":"main","current":false},
            {"name":"origin/main","isRemote":true,"current":false}]});
        assert_eq!(listed_branch(&refs, "main"), Some("main"));
        assert_eq!(listed_branch(&refs, "work"), Some("work"));
        for bad in ["origin/main", "--detach", "gone", "main;ls", "", "HEAD"] {
            assert_eq!(listed_branch(&refs, bad), None, "{bad}");
        }
    }

    #[test]
    fn a_worktree_with_changes_is_not_clean() {
        let git = |dir: &std::path::Path, args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
                .arg(dir)
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "{args:?}");
        };
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let wt = tmp.path().join("wt");
        git(
            &repo,
            &["worktree", "add", "-q", "-b", "side", wt.to_str().unwrap()],
        );
        let path = wt.to_str().unwrap();
        assert!(worktree_clean(path));
        std::fs::write(wt.join("new.txt"), "unsaved").unwrap();
        assert!(!worktree_clean(path), "untracked file");
        git(&wt, &["add", "new.txt"]);
        assert!(!worktree_clean(path), "staged file");
        git(&wt, &["commit", "-q", "-m", "save"]);
        assert!(worktree_clean(path), "committed work is safe");
        assert!(!worktree_clean(
            tmp.path().join("missing").to_str().unwrap()
        ));
    }

    #[test]
    fn plain_chats_are_recognised_by_the_scratch_project() {
        let p = json!({"thread":{"projectId":"s"}});
        assert!(in_scratch(&p, Some(&json!({"projectId":"s"}))));
        assert!(!in_scratch(&p, Some(&json!({"projectId":"r"}))));
        assert!(!in_scratch(&p, None));
        assert!(!in_scratch(&json!({"thread":{}}), Some(&json!({}))));
    }

    #[test]
    fn changes_sum_ready_checkpoints_and_rows_skip_scratch() {
        let p = json!({"runs":[{"id":"first","status":"completed"},{"id":"second","status":"completed"},{"id":"stopped","status":"interrupted"}],"checkpoints":[
            {"status":"ready","runId":"first","appRunOrdinal":1,"files":[{"path":"a.rs","additions":3,"deletions":1}]},
            {"status":"ready","runId":"second","appRunOrdinal":2,"files":[{"path":"a.rs","additions":2,"deletions":0},{"path":"b.rs","additions":1,"deletions":4}]},
            {"status":"ready","runId":"stopped","appRunOrdinal":4,"files":[]},
            {"status":"error","appRunOrdinal":3,"files":[{"path":"c.rs","additions":9,"deletions":9}]}]});
        assert_eq!(
            changes(&p),
            json!([{"path":"a.rs","additions":5,"deletions":1},{"path":"b.rs","additions":1,"deletions":4}])
        );
        assert_eq!(last_turn(&p), Some(2));
        assert!(missing_changes(&p));
        let shell = json!({"projects":[
            {"id":"s","title":"Scratch","workspaceRoot":"/s","archivedAt":null,"createdAt":"2026-12-01T00:00:00Z"},
            {"id":"r","title":"repo","workspaceRoot":"/r","archivedAt":null,"createdAt":"2026-12-01T01:00:00Z"},
            {"id":"x","title":"old","workspaceRoot":"/x","archivedAt":"2026-12-01T02:00:00Z","createdAt":"2026-11-01T00:00:00Z"}]});
        let r = rows(&shell, &json!("s"));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["id"], "r");
    }
}

#[derive(Deserialize)]
pub(super) struct FileQuery {
    path: String,
    #[serde(rename = "threadId")]
    thread: String,
}

async fn resolve(s: &App, q: &FileQuery, kinds: &[&str]) -> Result<PathBuf> {
    let p = s.detail(&q.thread).await?;
    let root = folder(s, &p).await?;
    workspace_file(std::path::Path::new(&root), &q.path, kinds)
}

fn workspace_file(root: &std::path::Path, name: &str, kinds: &[&str]) -> Result<PathBuf> {
    let root = root.canonicalize()?;
    let path = root
        .join(name)
        .canonicalize()
        .map_err(|_| Failure("unknown file"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !path.starts_with(&root)
        || !path.is_file()
        || !ext.is_some_and(|e| kinds.contains(&e.as_str()))
    {
        return Err(Failure("unknown workspace file"));
    }
    Ok(path)
}

/// Finder only reveals the server-resolved thread directory.
pub(super) async fn workspace_folder(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let projection = s.detail(&id).await?;
    let root = PathBuf::from(folder(&s, &projection).await?).canonicalize()?;
    if !root.is_dir() {
        return Err(Failure("unknown workspace"));
    }
    Ok(Json(json!({"folder":root})))
}

/// A Markdown file, for the side-panel viewer. `mtimeMs` lets the viewer reload on change.
pub(super) async fn read_markdown(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<FileQuery>,
) -> Result<Json<Value>> {
    let path = resolve(&s, &q, &["md", "markdown"]).await?;
    let meta = std::fs::metadata(&path)?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err(Failure("file is too large to show"));
    }
    let mtime = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let markdown =
        String::from_utf8(std::fs::read(&path)?).map_err(|_| Failure("file is not text"))?;
    Ok(Json(
        json!({"path":path,"markdown":markdown,"mtimeMs":mtime}),
    ))
}

/// An image a Markdown file shows.
pub(super) async fn read_image(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<FileQuery>,
) -> Result<Response> {
    let path = resolve(&s, &q, &["png", "jpg", "jpeg", "gif", "webp", "svg"]).await?;
    if std::fs::metadata(&path)?.len() > 10 * 1024 * 1024 {
        return Err(Failure("image is too large"));
    }
    let kind = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        // SVG is sandboxed by the CSP header below; it renders as an image, never as a document.
        Some("svg") => "image/svg+xml",
        _ => "image/jpeg",
    };
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, kind),
            (
                axum::http::header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            ),
        ],
        std::fs::read(&path)?,
    )
        .into_response())
}

/// Opens one file from the agent folders in the first editor the engine finds.
pub(super) async fn open_file(
    State(s): State<App>,
    Json(q): Json<FileQuery>,
) -> Result<Json<Value>> {
    let path = resolve(&s, &q, &["md", "markdown"]).await?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let editor = cfg["availableEditors"][0]
        .as_str()
        .ok_or(Failure("no editor found on this Mac"))?;
    rpc.unary(
        "shell.openInEditor",
        &json!({"cwd":path,"editor":editor,"position":{}}),
    )
    .await?;
    Ok(Json(json!({"editor":editor})))
}

#[cfg(test)]
mod file_scope_tests {
    use super::*;

    #[test]
    fn files_are_scoped_to_the_canonical_thread_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("worktree");
        let sibling = temp.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        std::fs::write(root.join("notes.md"), "local").unwrap();
        std::fs::write(sibling.join("notes.md"), "other").unwrap();
        std::os::unix::fs::symlink(&sibling, root.join("linked")).unwrap();
        assert_eq!(
            workspace_file(&root, "notes.md", &["md"]).unwrap(),
            root.canonicalize().unwrap().join("notes.md")
        );
        for outside in [
            sibling.join("notes.md"),
            root.join("../project/notes.md"),
            root.join("linked/notes.md"),
        ] {
            assert!(workspace_file(&root, outside.to_str().unwrap(), &["md"]).is_err());
        }
    }

    #[test]
    fn worktree_needs_a_commit_on_an_attached_branch() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_str().unwrap();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        assert!(worktree_branch(root).is_none());
        git(&["init", "-b", "main"]);
        assert!(worktree_branch(root).is_none());
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "initial",
        ]);
        assert_eq!(worktree_branch(root).as_deref(), Some("main"));
        git(&["checkout", "--detach"]);
        assert!(worktree_branch(root).is_none());
    }

    #[test]
    fn file_requests_require_the_owning_thread() {
        assert!(serde_json::from_value::<FileQuery>(json!({"path":"notes.md"})).is_err());
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;

    #[test]
    fn interrupted_worktree_launch_stays_blocked_on_disk() {
        let state = tempfile::tempdir().unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let id = "a".repeat(64);
        let path = checkout.path().to_str().unwrap();
        let root = json!({"worktreePath":null});
        let attached = json!({"worktreePath":path});

        assert!(require_worktree(state.path(), &id, &root).is_ok());
        record_worktree(state.path(), &id, "").unwrap();
        assert!(require_worktree(state.path(), &id, &root).is_err());
        assert!(require_worktree(state.path(), &id, &attached).is_err());

        record_worktree(state.path(), &id, path).unwrap();
        assert!(require_worktree(state.path(), &id, &root).is_err());
        assert!(require_worktree(state.path(), &id, &attached).is_ok());
        checkout.close().unwrap();
        assert!(require_worktree(state.path(), &id, &attached).is_err());
    }
}
