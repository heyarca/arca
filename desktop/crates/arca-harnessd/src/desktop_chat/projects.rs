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

fn rows(shell: &Value, scratch: &Value) -> Vec<Value> {
    let mut rows = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["id"] != *scratch && p["archivedAt"].is_null())
        .map(|p| json!({"id":p["id"],"title":p["title"],"workspaceRoot":p["workspaceRoot"],"createdAt":p["createdAt"]}))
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
    Ok(Json(
        json!({"id":p["id"],"title":p["title"],"workspaceRoot":p["workspaceRoot"],"createdAt":p["createdAt"]}),
    ))
}

/// The project a new chat runs in and how: the project folder itself, or a new worktree of it
/// off its current branch. Without a project the chat runs in the scratch folder.
pub(super) async fn workspace(
    s: &App,
    rpc: &T3Client,
    project: Option<&str>,
    worktree: bool,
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
    let branch = std::process::Command::new("git")
        .args(["-C", root, "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty() && b != "HEAD")
        .ok_or(Failure("a worktree needs a Git folder on a branch"))?;
    Ok((p["id"].clone(), json!({"type":"worktree","baseRef":branch})))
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

fn last_turn(p: &Value) -> Option<u64> {
    p["checkpoints"]
        .as_array()?
        .iter()
        .filter_map(|c| c["appRunOrdinal"].as_u64())
        .max()
}

/// The thread's whole patch, from the engine's checkpoints.
pub(super) async fn diff(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let Some(to) = last_turn(&p) else {
        return Ok(Json(json!({"diff":"","repositories":[]})));
    };
    let d = s
        .rpc()
        .await?
        .unary(
            "orchestration.getFullThreadDiff",
            &json!({"threadId":id,"toTurnCount":to}),
        )
        .await?;
    Ok(Json(
        json!({"diff":d["diff"],"repositories":d.get("repositories").cloned().unwrap_or_else(|| json!([]))}),
    ))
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
    fn changes_sum_ready_checkpoints_and_rows_skip_scratch() {
        let p = json!({"checkpoints":[
            {"status":"ready","appRunOrdinal":1,"files":[{"path":"a.rs","additions":3,"deletions":1}]},
            {"status":"ready","appRunOrdinal":2,"files":[{"path":"a.rs","additions":2,"deletions":0},{"path":"b.rs","additions":1,"deletions":4}]},
            {"status":"error","appRunOrdinal":3,"files":[{"path":"c.rs","additions":9,"deletions":9}]}]});
        assert_eq!(
            changes(&p),
            json!([{"path":"a.rs","additions":5,"deletions":1},{"path":"b.rs","additions":1,"deletions":4}])
        );
        assert_eq!(last_turn(&p), Some(3));
        let shell = json!({"projects":[
            {"id":"s","title":"Scratch","workspaceRoot":"/s","archivedAt":null,"createdAt":"2026-12-01T00:00:00Z"},
            {"id":"r","title":"repo","workspaceRoot":"/r","archivedAt":null,"createdAt":"2026-12-01T01:00:00Z"},
            {"id":"x","title":"old","workspaceRoot":"/x","archivedAt":"2026-12-01T02:00:00Z","createdAt":"2026-11-01T00:00:00Z"}]});
        let r = rows(&shell, &json!("s"));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["id"], "r");
    }
}
