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

/// The turns the chat offers "View diff" and "Undo" for. A turn whose snapshot was read and is
/// empty (a reply that touched nothing) has nothing to show or restore; one whose snapshot is
/// missing stays, because files may have changed. Each turn also carries a capped file summary.
pub(super) fn turns(p: &Value) -> Value {
    let mut turns: Vec<_> = root_turns(p)
        .filter(|c| c["status"] != "ready" || c["files"].as_array().is_some_and(|f| !f.is_empty()))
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

async fn patch(s: &App, id: &str, run: Option<&str>) -> Result<Json<Value>> {
    let (p, _) = scoped(s, id).await?;
    let (method, args) = if let Some(run) = run {
        let n = selected(&p, run)?["appRunOrdinal"]
            .as_u64()
            .ok_or(Failure("missing turn"))?;
        (
            "orchestration.getTurnDiff",
            json!({"threadId":id,"fromTurnCount":n-1,"toTurnCount":n,"ignoreWhitespace":false}),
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
            json!({"threadId":id,"toTurnCount":n,"ignoreWhitespace":false}),
        )
    };
    let d = s.rpc().await?.unary(method, &args).await?;
    Ok(Json(
        json!({"diff":d["diff"],"repositories":d.get("repositories").cloned().unwrap_or_else(||json!([]))}),
    ))
}

pub(super) async fn diff(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    patch(&s, &id, None).await
}
pub(super) async fn turn_diff(
    State(s): State<App>,
    Path((id, run)): Path<(String, String)>,
) -> Result<Json<Value>> {
    patch(&s, &id, Some(&run)).await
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
    files: BTreeSet<String>,
    #[serde(default)]
    possibly_cleaned: BTreeSet<String>,
}

fn target<'a>(p: &'a Value, run: &str) -> Result<&'a Value> {
    require_settled(p)?;
    if rows(p, "runs").any(turns::in_progress) {
        return Err(Failure("thread is busy"));
    }
    if p["thread"]["worktreePath"].as_str().is_none() {
        return Err(Failure("file restore needs an isolated worktree"));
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

// Match the pinned engine's sparse repositoryRewindCheckpoint selection.
fn repository_target<'a>(p: &'a Value, scope: &Value, ordinal: u64) -> Option<&'a Value> {
    let candidates = || rows(p, "checkpoints").filter(|c| c["scopeId"] == scope["id"]);
    let first = candidates()
        .filter(|c| {
            c["status"] == "ready"
                && c["ordinalWithinScope"]
                    .as_u64()
                    .is_some_and(|n| n >= ordinal)
        })
        .min_by_key(|c| c["ordinalWithinScope"].as_u64())?;
    let end = first["ordinalWithinScope"].as_u64()?;
    if end != ordinal && !first["runId"].is_null() {
        return None;
    }
    (!candidates().any(|c| {
        !c["runId"].is_null()
            && matches!(c["status"].as_str(), Some("missing" | "error"))
            && c["ordinalWithinScope"]
                .as_u64()
                .is_some_and(|n| n > ordinal && n < end)
    }))
    .then_some(first)
}

async fn paths(cwd: &FsPath, args: &[&str], scope: &[String]) -> Result<Vec<String>> {
    let out = tokio::process::Command::new("git")
        .current_dir(cwd)
        .args(args)
        .arg("--")
        .arg(".")
        .args(scope)
        .output()
        .await?;
    if !out.status.success() {
        return Err(Failure("could not compare checkpoint to workspace"));
    }
    let names =
        String::from_utf8(out.stdout).map_err(|_| Failure("file name cannot be displayed"))?;
    Ok(names.split_terminator('\0').map(str::to_owned).collect())
}

async fn plan(p: &Value, root: &FsPath, run: &str) -> Result<Preview> {
    let before = target(p, run)?;
    let latest = rows(p, "runs")
        .filter(|r| r["status"] != "rolled_back" && r["status"] != "cancelled")
        .max_by_key(|r| r["ordinal"].as_u64())
        .and_then(|r| r["id"].as_str())
        .ok_or(Failure("missing run"))?;
    let mut files = BTreeSet::new();
    let mut possibly_cleaned = BTreeSet::new();
    let mut targets = 0;
    for scope in rows(p, "checkpointScopes") {
        let snapshot = if scope["id"] == before["scopeId"] {
            (before["status"] == "ready").then_some(before)
        } else if scope["repositoryPath"].is_string() {
            repository_target(p, scope, before["appRunOrdinal"].as_u64().unwrap_or(0))
        } else {
            None
        };
        let Some(snapshot) = snapshot else { continue };
        let cwd = FsPath::new(
            scope["cwd"]
                .as_str()
                .ok_or(Failure("missing checkpoint folder"))?,
        )
        .canonicalize()?;
        let prefix = cwd
            .strip_prefix(root)
            .map_err(|_| Failure("checkpoint outside thread workspace"))?;
        let reference = snapshot["ref"]
            .as_str()
            .filter(|r| r.starts_with("refs/t3/"))
            .ok_or(Failure("invalid checkpoint ref"))?;
        targets += 1;
        let mut exclusions = Vec::new();
        for nested in rows(p, "checkpointScopes").filter(|s| s["repositoryPath"].is_string()) {
            let nested = FsPath::new(
                nested["cwd"]
                    .as_str()
                    .ok_or(Failure("missing checkpoint folder"))?,
            )
            .canonicalize()?;
            if let Ok(relative) = nested.strip_prefix(&cwd)
                && !relative.as_os_str().is_empty()
            {
                exclusions.push(relative.to_string_lossy().into_owned());
            }
        }
        // The engine keeps the outer repository's submodule entry in its restore.
        if !exclusions.is_empty() {
            let modules = std::fs::read_to_string(cwd.join(".gitmodules")).unwrap_or_default();
            for (key, value) in modules.lines().filter_map(|l| l.split_once('=')) {
                if key.trim().eq_ignore_ascii_case("path") {
                    let path = value.trim().replace('"', "").replace('\\', "/");
                    exclusions.retain(|x| x != path.trim_end_matches('/'));
                }
            }
        }
        let specs: Vec<_> = exclusions
            .iter()
            .map(|name| format!(":(exclude,literal){name}"))
            .collect();
        let mut changed_rules = Vec::new();
        // Restore resets staging and cleans untracked files, including later edits.
        for args in [
            &[
                "diff",
                "--no-ext-diff",
                "--no-renames",
                "--relative",
                "--name-only",
                "-z",
                reference,
            ][..],
            &[
                "diff",
                "--cached",
                "--no-renames",
                "--relative",
                "--name-only",
                "-z",
            ],
            &["ls-files", "--others", "--exclude-standard", "-z"],
        ] {
            for path in paths(&cwd, args, &specs).await? {
                let path = FsPath::new(&path);
                if path
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                {
                    return Err(Failure("invalid checkpoint file"));
                }
                if path.file_name().is_some_and(|name| name == ".gitignore")
                    && let Some(parent) = path.parent()
                {
                    changed_rules.push(parent.to_owned());
                }
                files.insert(prefix.join(path).to_string_lossy().into_owned());
            }
        }
        // The engine restores ignore rules before running clean. Git can expose files
        // that are ignored now, so show affected directories separately for confirmation.
        if !changed_rules.is_empty() {
            for path in paths(
                &cwd,
                &[
                    "ls-files",
                    "--others",
                    "--ignored",
                    "--directory",
                    "--exclude-standard",
                    "-z",
                ],
                &specs,
            )
            .await?
            {
                if changed_rules
                    .iter()
                    .any(|parent| FsPath::new(&path).starts_with(parent))
                {
                    possibly_cleaned.insert(prefix.join(path).to_string_lossy().into_owned());
                }
            }
        }
    }
    if targets == 0 {
        return Err(Failure("no file snapshot to restore"));
    }
    Ok(Preview {
        checkpoint_id: before["id"]
            .as_str()
            .ok_or(Failure("missing checkpoint"))?
            .to_owned(),
        latest_run_id: latest.to_owned(),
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
    let command = json!({"type":"checkpoint.rollback","commandId":request,"threadId":id,"scopeId":target(&p,&run)?["scopeId"],"checkpointId":checked.checkpoint_id,"restoreFiles":true});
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
                {"runId":"gone","ordinal":2,"fileCount":0,"files":[]},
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
    fn sparse_repository_uses_its_baseline_and_never_the_next_runs_changes() {
        let scope = json!({"id":"nested"});
        let mut p = json!({"checkpoints":[
            {"scopeId":"nested","ordinalWithinScope":3,"status":"ready","runId":null,"id":"baseline"},
            {"scopeId":"nested","ordinalWithinScope":4,"status":"ready","runId":"four","id":"after"}
        ]});
        assert_eq!(repository_target(&p, &scope, 1).unwrap()["id"], "baseline");
        p["checkpoints"][0]["runId"] = json!("three");
        assert!(repository_target(&p, &scope, 1).is_none());
    }
}
