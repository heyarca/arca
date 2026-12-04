//! Checkpoint reads take only thread and run IDs. Restore targets and paths always come
//! from the current engine projection and the thread's canonical workspace.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path as FsPath;

fn rows<'a>(p: &'a Value, field: &str) -> impl DoubleEndedIterator<Item = &'a Value> {
    p[field].as_array().into_iter().flatten()
}

fn root_turns(p: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    rows(p, "checkpoints").filter(|c| {
        matches!(c["status"].as_str(), Some("ready" | "missing"))
            && c["appRunOrdinal"].as_u64().is_some_and(|n| n > 0)
            && rows(p, "checkpointScopes")
                .any(|s| s["kind"] == "root_run" && s["id"] == c["scopeId"])
            && rows(p, "runs").any(|r| r["status"] == "completed" && r["id"] == c["runId"])
    })
}

/// Files listed per turn for read-only summaries (the paired phone). `fileCount` keeps the total.
pub(super) const SUMMARY_FILES: usize = 50;

/// The turns the chat offers "View diff" and "Undo" for: only snapshots that were read and list
/// files. An empty one touched nothing; a `missing` one is a folder Git doesn't track (the engine's
/// word for "no repository"), so there is nothing to show or restore. Each turn carries a capped
/// file summary.
pub(super) fn turns(p: &Value) -> Value {
    let mut turns: Vec<_> = root_turns(p)
        .filter(|c| c["status"] == "ready" && c["files"].as_array().is_some_and(|f| !f.is_empty()))
        .collect();
    turns.sort_by_key(|c| c["appRunOrdinal"].as_u64());
    json!(
        turns
            .into_iter()
            .map(|c| {
                let all: Vec<_> = rows(c, "files").filter(|f| f["path"].is_string()).collect();
                let files: Vec<_> = all
                    .iter()
                    .take(SUMMARY_FILES)
                    .map(|f| json!({"path":f["path"].as_str().unwrap_or_default().chars().take(512).collect::<String>(),"additions":f["additions"].as_u64().unwrap_or(0),"deletions":f["deletions"].as_u64().unwrap_or(0)}))
                    .collect();
                json!({"runId":c["runId"],"ordinal":c["appRunOrdinal"],"fileCount":all.len(),"files":files})
            })
            .collect::<Vec<_>>()
    )
}

fn selected<'a>(p: &'a Value, run: &str) -> Result<&'a Value> {
    root_turns(p)
        .find(|c| c["runId"] == run)
        .ok_or(Failure("checkpoint unavailable"))
}

fn checked_root(p: &Value, folder: &str) -> Result<PathBuf> {
    let root = FsPath::new(folder).canonicalize()?;
    for scope in rows(p, "checkpointScopes")
        .filter(|s| s["kind"] == "root_run" || !s["repositoryPath"].is_null())
    {
        let cwd = FsPath::new(
            scope["cwd"]
                .as_str()
                .ok_or(Failure("missing checkpoint folder"))?,
        )
        .canonicalize()?;
        if !cwd.starts_with(&root)
            || (scope["kind"] == "root_run" && cwd != root)
            || scope["threadId"] != p["thread"]["id"]
        {
            return Err(Failure("checkpoint outside thread workspace"));
        }
    }
    Ok(root)
}

async fn scoped(s: &App, id: &str) -> Result<(Value, PathBuf)> {
    s.require_visible(id)?;
    let p = s.detail(id).await?;
    let root = checked_root(&p, &projects::folder(s, &p).await?)?;
    Ok((p, root))
}

#[derive(Deserialize, Default)]
pub(super) struct DiffQuery {
    #[serde(default, rename = "ignoreWhitespace")]
    ignore_whitespace: bool,
}

async fn patch(s: &App, id: &str, run: Option<&str>, q: DiffQuery) -> Result<Json<Value>> {
    let (p, _) = scoped(s, id).await?;
    let ws = q.ignore_whitespace;
    let (method, args) = if let Some(run) = run {
        let n = selected(&p, run)?["appRunOrdinal"]
            .as_u64()
            .ok_or(Failure("missing turn"))?;
        (
            "orchestration.getTurnDiff",
            json!({"threadId":id,"fromTurnCount":n-1,"toTurnCount":n,"ignoreWhitespace":ws}),
        )
    } else {
        let Some(n) = root_turns(&p)
            .filter_map(|c| c["appRunOrdinal"].as_u64())
            .max()
        else {
            return Ok(Json(json!({"diff":"","repositories":[]})));
        };
        (
            "orchestration.getFullThreadDiff",
            json!({"threadId":id,"toTurnCount":n,"ignoreWhitespace":ws}),
        )
    };
    let d = s.rpc().await?.unary(method, &args).await?;
    Ok(Json(
        json!({"diff":d["diff"],"repositories":d.get("repositories").cloned().unwrap_or_else(||json!([]))}),
    ))
}

pub(super) async fn diff(
    State(s): State<App>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<DiffQuery>,
) -> Result<Json<Value>> {
    patch(&s, &id, None, q).await
}
pub(super) async fn turn_diff(
    State(s): State<App>,
    Path((id, run)): Path<(String, String)>,
    axum::extract::Query(q): axum::extract::Query<DiffQuery>,
) -> Result<Json<Value>> {
    patch(&s, &id, Some(&run), q).await
}

pub(super) struct Admission(App, String);
impl Drop for Admission {
    fn drop(&mut self) {
        self.0.checkpoint_writes.lock().unwrap().remove(&self.1);
    }
}
pub(super) fn admit(s: &App, id: &str) -> Result<Admission> {
    if !s.checkpoint_writes.lock().unwrap().insert(id.to_owned()) {
        return Err(Failure("thread is busy"));
    }
    Ok(Admission(s.clone(), id.to_owned()))
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Preview {
    checkpoint_id: String,
    latest_run_id: String,
    snapshot: String,
    files: BTreeSet<String>,
    #[serde(default)]
    possibly_cleaned: BTreeSet<String>,
}

/// The checkpoint a turn rewinds to: the one before it. Needs no worktree when only the
/// conversation is rewound.
fn rewind_target<'a>(p: &'a Value, run: &str) -> Result<&'a Value> {
    require_settled(p)?;
    if rows(p, "runs").any(turns::in_progress) {
        return Err(Failure("thread is busy"));
    }
    let chosen = selected(p, run)?;
    rows(p, "checkpoints")
        .find(|c| {
            c["id"].is_string()
                && c["id"] == chosen["parentCheckpointId"]
                && c["threadId"] == p["thread"]["id"]
                && c["scopeId"] == chosen["scopeId"]
                && matches!(c["status"].as_str(), Some("ready" | "missing"))
        })
        .ok_or(Failure("preceding checkpoint unavailable"))
}

fn target<'a>(p: &'a Value, run: &str) -> Result<&'a Value> {
    if p["thread"]["worktreePath"].as_str().is_none() {
        return Err(Failure("file restore needs an isolated worktree"));
    }
    rewind_target(p, run)
}

/// `checkpoint.rollback`. With `restore_before` the files go back to that turn's start; without it
/// only the conversation rewinds and the files stay as they are.
fn rollback(request: &str, thread: &str, before: &Value, restore_before: Option<&str>) -> Value {
    let mut command = json!({"type":"checkpoint.rollback","commandId":request,"threadId":thread,
        "scopeId":before["scopeId"],"checkpointId":before["id"],"restoreFiles":restore_before.is_some()});
    if let Some(run) = restore_before {
        command["restoreBeforeRunId"] = json!(run);
    }
    command
}

fn turn_start_ref<'a>(p: &'a Value, run: &str) -> Result<&'a str> {
    selected(p, run)?["turnStartRef"]
        .as_str()
        .filter(|reference| reference.starts_with("refs/t3/"))
        .ok_or(Failure("turn-start workspace snapshot unavailable"))
}

async fn paths(cwd: &FsPath, args: &[&str]) -> Result<Vec<String>> {
    let mut git = tokio::process::Command::new("git");
    git.current_dir(cwd).args(args).args(["--", "."]);
    path_output(git).await
}

async fn path_output(mut git: tokio::process::Command) -> Result<Vec<String>> {
    let out = git.output().await?;
    if !out.status.success() {
        return Err(Failure("could not compare checkpoint to workspace"));
    }
    let names =
        String::from_utf8(out.stdout).map_err(|_| Failure("file name cannot be displayed"))?;
    names
        .split_terminator('\0')
        .map(|name| {
            if FsPath::new(name)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                Ok(name.to_owned())
            } else {
                Err(Failure("invalid checkpoint file"))
            }
        })
        .collect()
}

async fn plan(p: &Value, root: &FsPath, run: &str) -> Result<Preview> {
    let before = target(p, run)?;
    if rows(p, "checkpointScopes").any(|scope| scope["repositoryPath"].is_string()) {
        return Err(Failure(
            "turn-start snapshots unavailable for tracked repositories",
        ));
    }
    // The engine resets the real index after restore. Refuse to discard staged content.
    if !paths(
        root,
        &["diff", "--cached", "--no-renames", "--name-only", "-z"],
    )
    .await?
    .is_empty()
    {
        return Err(Failure("file restore would discard staged changes"));
    }
    let reference = turn_start_ref(p, run)?;
    let snapshot = tokio::process::Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--verify", &format!("{reference}^{{commit}}")])
        .output()
        .await?;
    if !snapshot.status.success() {
        return Err(Failure("turn-start workspace snapshot unavailable"));
    }
    let snapshot = String::from_utf8(snapshot.stdout)
        .map_err(|_| Failure("invalid turn-start workspace snapshot"))?;
    let latest = rows(p, "runs")
        .filter(|r| r["status"] != "rolled_back" && r["status"] != "cancelled")
        .max_by_key(|r| r["ordinal"].as_u64())
        .and_then(|r| r["id"].as_str())
        .ok_or(Failure("missing run"))?;
    let mut files = BTreeSet::new();
    let mut possibly_cleaned = BTreeSet::new();
    let index = tempfile::tempdir()?;
    let mut git = tokio::process::Command::new("git");
    git.current_dir(root)
        .env("GIT_INDEX_FILE", index.path().join("index"))
        .args(["read-tree", reference]);
    if !git.output().await?.status.success() {
        return Err(Failure("could not read turn-start snapshot"));
    }
    let mut git = tokio::process::Command::new("git");
    git.current_dir(root)
        .env("GIT_INDEX_FILE", index.path().join("index"))
        .args([
            "diff-files",
            "--no-ext-diff",
            "--no-renames",
            "--name-only",
            "-z",
        ]);
    // A new index has no stat cache. Refresh it so unchanged files do not appear in the preview.
    let mut refresh = tokio::process::Command::new("git");
    refresh
        .current_dir(root)
        .env("GIT_INDEX_FILE", index.path().join("index"))
        .args(["update-index", "--refresh"]);
    let refreshed = refresh.output().await?;
    if !matches!(refreshed.status.code(), Some(0 | 1)) {
        return Err(Failure("could not refresh turn-start snapshot"));
    }
    files.extend(path_output(git).await?);
    let mut git = tokio::process::Command::new("git");
    git.current_dir(root)
        .env("GIT_INDEX_FILE", index.path().join("index"))
        .args(["ls-files", "--others", "--exclude-standard", "-z"]);
    files.extend(path_output(git).await?);

    let changed_rules: Vec<_> = files
        .iter()
        .filter_map(|name| {
            let path = FsPath::new(name);
            (path.file_name().is_some_and(|name| name == ".gitignore"))
                .then(|| path.parent())
                .flatten()
        })
        .collect();
    if !changed_rules.is_empty() {
        for path in paths(
            root,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--directory",
                "--exclude-standard",
                "-z",
            ],
        )
        .await?
        {
            if changed_rules
                .iter()
                .any(|parent| FsPath::new(&path).starts_with(parent))
            {
                possibly_cleaned.insert(path);
            }
        }
    }
    Ok(Preview {
        checkpoint_id: before["id"]
            .as_str()
            .ok_or(Failure("missing checkpoint"))?
            .to_owned(),
        latest_run_id: latest.to_owned(),
        snapshot,
        files,
        possibly_cleaned,
    })
}

pub(super) async fn preview(
    State(s): State<App>,
    Path((id, run)): Path<(String, String)>,
) -> Result<Json<Preview>> {
    let (p, root) = scoped(&s, &id).await?;
    Ok(Json(plan(&p, &root, &run).await?))
}

fn outcome(p: &Value, run: &str, request: &str) -> &'static str {
    let t = &p["thread"];
    if t["rollbackFailure"]["requestId"] == request {
        return "failed";
    }
    if t["rollbackRequestId"] == request
        && rows(p, "runs").any(|r| r["id"] == run && r["status"] == "rolled_back")
    {
        return if t["rollbackUnrestored"]["requestId"] == request {
            "partial"
        } else {
            "restored"
        };
    }
    if t["rollbackRequestId"].is_string() && t["rollbackRequestId"] != request {
        return "superseded";
    }
    "pending"
}

// The engine keeps this request ID in the thread projection while its asynchronous
// effect runs. Both admissions consult it, including after a daemon restart.
pub(super) fn require_settled(p: &Value) -> Result<()> {
    let request = p["thread"]["rollbackRequestId"]
        .as_str()
        .unwrap_or_default();
    if let Some((_, run)) = request
        .strip_prefix("arca-rewind:")
        .and_then(|s| s.split_once(':'))
        && outcome(p, run, request) == "pending"
    {
        return Err(Failure("checkpoint restore in progress"));
    }
    Ok(())
}

pub(super) async fn status(
    State(s): State<App>,
    Path((id, run, request)): Path<(String, String, String)>,
) -> Result<Json<Value>> {
    s.require_visible(&id)?;
    Ok(Json(
        json!({"status":outcome(&s.detail(&id).await?,&run,&request)}),
    ))
}

pub(super) async fn revert(
    State(s): State<App>,
    Path((id, run)): Path<(String, String)>,
    Json(expected): Json<Preview>,
) -> Result<Json<Value>> {
    let _guard = admit(&s, &id)?;
    let _update_guard = s.admit_turn()?;
    let (p, root) = scoped(&s, &id).await?;
    let checked = plan(&p, &root, &run).await?;
    if checked != expected {
        return Err(Failure("workspace changed; review again"));
    }
    let request = format!("arca-rewind:{}:{run}", random_id());
    let command = rollback(&request, &id, target(&p, &run)?, Some(&run));
    s.rpc()
        .await?
        .unary("orchestration.dispatchCommand", &command)
        .await?;
    Ok(Json(json!({"requestId":request})))
}

/// Rewinds the conversation to before `run` and leaves every file as it is. Works in a plain
/// project folder too, where no file restore is offered.
pub(super) async fn rewind_keep(
    State(s): State<App>,
    Path((id, run)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let _guard = admit(&s, &id)?;
    let _update_guard = s.admit_turn()?;
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let request = format!("arca-rewind:{}:{run}", random_id());
    let command = rollback(&request, &id, rewind_target(&p, &run)?, None);
    s.rpc()
        .await?
        .unary("orchestration.dispatchCommand", &command)
        .await?;
    Ok(Json(json!({"requestId":request})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_turns_that_changed_files_are_offered_for_diff_and_undo() {
        let run = |id: &str, ordinal: u64, status: &str, files: Value| json!({"status":status,"runId":id,"appRunOrdinal":ordinal,"scopeId":"root","files":files});
        let p = json!({
            "runs":[{"id":"chat","status":"completed"},{"id":"gone","status":"completed"},{"id":"edit","status":"completed"}],
            "checkpointScopes":[{"kind":"root_run","id":"root"}],
            "checkpoints":[
                run("chat", 1, "ready", json!([])),
                run("gone", 2, "missing", json!([])),
                run("edit", 3, "ready", json!([{"path":"a.rs","additions":1,"deletions":0}]))]});
        assert_eq!(
            turns(&p),
            json!([
                {"runId":"edit","ordinal":3,"fileCount":1,"files":[{"path":"a.rs","additions":1,"deletions":0}]}
            ])
        );
    }

    #[test]
    fn turn_file_summaries_are_capped_but_keep_the_total() {
        let many: Vec<_> = (0..SUMMARY_FILES + 7)
            .map(|i| json!({"path":format!("f{i}.rs"),"additions":i,"deletions":1}))
            .collect();
        let p = json!({
            "runs":[{"id":"big","status":"completed"}],
            "checkpointScopes":[{"kind":"root_run","id":"root"}],
            "checkpoints":[{"status":"ready","runId":"big","appRunOrdinal":1,"scopeId":"root","files":many}]});
        let t = &turns(&p)[0];
        assert_eq!(t["fileCount"], SUMMARY_FILES + 7);
        assert_eq!(t["files"].as_array().unwrap().len(), SUMMARY_FILES);
        assert_eq!(
            t["files"][3],
            json!({"path":"f3.rs","additions":3,"deletions":1})
        );
    }

    #[test]
    fn a_persisted_rewind_blocks_new_turns_until_the_engine_settles() {
        let request = "arca-rewind:unique:run:2";
        let mut p = json!({"thread":{"rollbackRequestId":request},"runs":[{"id":"run:2","status":"completed"}]});
        assert!(require_settled(&p).is_err());
        p["thread"]["rollbackFailure"] = json!({"requestId":request});
        assert_eq!(outcome(&p, "run:2", request), "failed");
        assert!(require_settled(&p).is_ok());
        p["thread"]["rollbackFailure"] = Value::Null;
        p["runs"][0]["status"] = json!("rolled_back");
        p["thread"]["rollbackUnrestored"] = json!({"requestId":request});
        assert_eq!(outcome(&p, "run:2", request), "partial");
        assert!(require_settled(&p).is_ok());
    }

    #[test]
    fn keeping_files_rewinds_the_conversation_without_a_worktree() {
        let p = json!({
            "thread":{"id":"t","worktreePath":null},
            "runs":[{"id":"a","status":"completed"},{"id":"b","status":"completed"}],
            "checkpointScopes":[{"kind":"root_run","id":"root"}],
            "checkpoints":[
                {"id":"base","status":"ready","runId":"a","appRunOrdinal":0,"scopeId":"root","threadId":"t"},
                {"id":"c1","status":"ready","runId":"a","appRunOrdinal":1,"scopeId":"root","threadId":"t","parentCheckpointId":"base"},
                {"id":"c2","status":"ready","runId":"b","appRunOrdinal":2,"scopeId":"root","threadId":"t","parentCheckpointId":"c1"}]});
        // File restore still needs the isolated worktree; a plain rewind does not.
        assert!(target(&p, "b").is_err());
        let before = rewind_target(&p, "b").unwrap();
        assert_eq!(
            rollback("req", "t", before, None),
            json!({"type":"checkpoint.rollback","commandId":"req","threadId":"t","scopeId":"root","checkpointId":"c1","restoreFiles":false})
        );
        assert_eq!(
            rollback("req", "t", before, Some("b"))["restoreBeforeRunId"],
            "b"
        );
        assert_eq!(
            rollback("req", "t", before, Some("b"))["restoreFiles"],
            true
        );
        let mut busy = p.clone();
        busy["runs"][1]["status"] = json!("running");
        assert!(rewind_target(&busy, "b").is_err());
    }

    #[test]
    fn refuses_file_restore_without_a_turn_start_snapshot() {
        let mut projection = json!({
            "runs": [{"id":"edit","status":"completed"}],
            "checkpointScopes": [{"kind":"root_run","id":"root"}],
            "checkpoints": [{"status":"ready","runId":"edit","appRunOrdinal":2,"scopeId":"root",
                "ref":"refs/t3/checkpoints/ordinal/2"}],
        });
        assert!(turn_start_ref(&projection, "edit").is_err());
        projection["checkpoints"][0]["turnStartRef"] =
            json!("refs/t3/checkpoints/ordinal/1-turn-start");
        assert_eq!(
            turn_start_ref(&projection, "edit").unwrap(),
            "refs/t3/checkpoints/ordinal/1-turn-start",
        );
    }
}
