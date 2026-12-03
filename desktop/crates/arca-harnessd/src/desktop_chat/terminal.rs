//! The thread's terminal: the engine's own PTY sessions (terminal.attach/write/resize), relayed
//! to the renderer as Server-Sent Events. Up to eight PTYs in the thread's folder.
use super::*;
use axum::extract::Query;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// Fixed slots bound the number of PTYs even across concurrent clients and daemon restarts.
fn terminal_id(slot: u8) -> Result<String> {
    match slot {
        0 => Ok("arca".into()), // Reattach terminals from older clients.
        1..=7 => Ok(format!("arca-{slot}")),
        _ => Err(Failure("invalid terminal tab")),
    }
}
/// Terminals opened with no chat open run in the scratch folder under this engine thread id.
const SCRATCH: &str = "scratch";

/// The engine thread id and folder for a terminal: the chat thread's folder, or Scratch.
async fn place(s: &App, id: &str) -> Result<(String, String)> {
    if id == SCRATCH || id.starts_with("project:") {
        let project_id = if let Some(project) = id.strip_prefix("project:") {
            json!(project)
        } else {
            s.rpc()
                .await?
                .unary("projects.ensureScratch", &json!({}))
                .await?["projectId"]
                .clone()
        };
        let shell = s.engine().await?.read("/api/orchestration/shell").await?;
        let root = shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == project_id)
            .and_then(|p| p["workspaceRoot"].as_str())
            .ok_or(Failure("project folder unavailable"))?
            .to_owned();
        return Ok((format!("arca-{id}"), root));
    }
    let p = s.detail(id).await?;
    Ok((id.to_owned(), projects::folder(s, &p).await?))
}

#[derive(Deserialize)]
pub(super) struct Size {
    #[serde(default)]
    slot: u8,
    #[serde(default)]
    resume: bool,
    cols: u16,
    rows: u16,
}

pub(super) async fn stream(
    State(s): State<App>,
    Path(id): Path<String>,
    Query(size): Query<Size>,
) -> Result<Response> {
    let terminal = terminal_id(size.slot)?;
    let (thread, cwd) = place(&s, &id).await?;
    let mut rpc = s
        .rpc()
        .await?
        .stream(
            "terminal.attach",
            &json!({"threadId":thread,"terminalId":terminal,"cwd":cwd,"cols":size.cols.clamp(20, 400),"rows":size.rows.clamp(5, 200),"resume":size.resume,"restartIfNotRunning":!size.resume}),
        )
        .await?;
    let (tx, rx) = mpsc::channel::<std::result::Result<Event, Infallible>>(256);
    tokio::spawn(async move {
        loop {
            let Some(item) = next_attached(&tx, rpc.next()).await else {
                return;
            };
            let frame = match item {
                Ok(v) => Event::default().event("terminal").data(v.to_string()),
                Err(_) => Event::default()
                    .event("failure")
                    .data("\"terminal stream failed\""),
            };
            // The renderer went away: dropping the stream interrupts the attach.
            if tx.send(Ok(frame)).await.is_err() {
                return;
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(rx))
        .keep_alive(KeepAlive::default())
        .into_response())
}

pub(super) async fn next_attached<T, U>(
    tx: &mpsc::Sender<T>,
    next: impl Future<Output = Option<U>>,
) -> Option<U> {
    tokio::select! {
        _ = tx.closed() => None,
        item = next => item,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_have_eight_distinct_slots_including_the_legacy_pty() {
        let ids: std::collections::HashSet<_> =
            (0..=u8::MAX).filter_map(|n| terminal_id(n).ok()).collect();
        assert_eq!(ids.len(), 8);
        assert!(ids.contains("arca"));
        assert!(terminal_id(8).is_err());
    }

    #[tokio::test]
    async fn closing_a_quiet_terminal_releases_the_forwarder() {
        let (tx, rx) = mpsc::channel::<()>(1);
        let join = tokio::spawn(async move {
            next_attached(&tx, std::future::pending::<Option<Value>>()).await
        });
        tokio::task::yield_now().await;
        assert!(!join.is_finished());
        drop(rx);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), join)
                .await
                .unwrap()
                .unwrap()
                .is_none()
        );
    }
}

#[derive(Deserialize)]
pub(super) struct Write {
    #[serde(default)]
    slot: u8,
    data: String,
}

pub(super) async fn write(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Write>,
) -> Result<Json<Value>> {
    if input.data.is_empty() || input.data.len() > 64 * 1024 {
        return Err(Failure("invalid terminal input"));
    }
    let terminal = terminal_id(input.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.write",
            &json!({"threadId":thread,"terminalId":terminal,"data":input.data}),
        )
        .await?;
    Ok(Json(Value::Null))
}

pub(super) async fn resize(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(size): Json<Size>,
) -> Result<Json<Value>> {
    let terminal = terminal_id(size.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.resize",
            &json!({"threadId":thread,"terminalId":terminal,"cols":size.cols.clamp(20, 400),"rows":size.rows.clamp(5, 200)}),
        )
        .await?;
    Ok(Json(Value::Null))
}

#[derive(Deserialize)]
pub(super) struct Close {
    slot: u8,
}

/// Clears a tab's scrollback in the engine (T3 `terminal.clear`); attached viewers get `cleared`.
pub(super) async fn clear(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Close>,
) -> Result<Json<Value>> {
    let terminal = terminal_id(input.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.clear",
            &json!({"threadId":thread,"terminalId":terminal}),
        )
        .await?;
    Ok(Json(Value::Null))
}

pub(super) async fn close(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Close>,
) -> Result<Json<Value>> {
    let terminal = terminal_id(input.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.close",
            &json!({
                "threadId":thread,"terminalId":terminal,"deleteHistory":true
            }),
        )
        .await?;
    Ok(Json(Value::Null))
}

/// Project actions (T3's `scripts`): the ones saved for the project, which the engine also runs
/// itself on a new worktree (`runOnWorktreeCreate`), and the ones its `t3.json` offers to import.
/// A run sends only the action's id; its command always comes from the saved list.
const ICONS: [&str; 6] = ["play", "test", "lint", "configure", "build", "debug"];
/// T3 `MAX_SCRIPT_ID_LENGTH` and `t3.json` limits.
const SCRIPT_ID_MAX: usize = 24;
const FILE_SCRIPTS_MAX: usize = 50;
const COMMAND_MAX: usize = 4096;

/// The project behind a terminal key: a thread's project, `project:<id>`, or none for Scratch.
async fn project_of(s: &App, id: &str) -> Result<Option<Value>> {
    let project_id = if id == SCRATCH {
        return Ok(None);
    } else if let Some(project) = id.strip_prefix("project:") {
        json!(project)
    } else {
        s.detail(id).await?["thread"]["projectId"].clone()
    };
    let scratch = s
        .rpc()
        .await?
        .unary("projects.ensureScratch", &json!({}))
        .await?;
    if scratch["projectId"] == project_id {
        return Ok(None);
    }
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    Ok(shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == project_id && p["archivedAt"].is_null())
        .cloned())
}

/// The engine's `resolveProjectScripts`: the project override, else the machine default once
/// settings are folded, else the legacy per-project list or the project's own scripts.
pub(super) fn saved_scripts<'a>(settings: &'a Value, project: &'a Value) -> &'a Value {
    let id = project["id"].as_str().unwrap_or_default();
    let defaults = &settings["defaultProjectScripts"];
    if let Some(over) = settings["projectSettingsOverrides"][id]
        .get("defaultProjectScripts")
        .filter(|v| v.is_array())
    {
        return over;
    }
    if settings["projectSettingsFolded"] == true {
        return defaults;
    }
    match settings["projectScriptOverrides"].get(id) {
        Some(Value::Null) => defaults,
        Some(v) if v.is_array() => v,
        _ if project["scripts"].as_array().is_some_and(|a| !a.is_empty()) => &project["scripts"],
        _ => defaults,
    }
}

fn text(v: &Value, max: usize) -> Option<String> {
    let t = v.as_str()?.trim();
    (!t.is_empty() && t.chars().count() <= max).then(|| t.to_owned())
}

/// One action as the terminal shows it; anything unreadable is left out.
fn action_row(v: &Value, id: Option<&str>) -> Option<Value> {
    let name = text(&v["name"], 120)?;
    let command = text(&v["command"], COMMAND_MAX)?;
    let icon = v["icon"]
        .as_str()
        .filter(|i| ICONS.contains(i))
        .unwrap_or("play");
    let preview = text(&v["previewUrl"], 2048);
    Some(json!({"id":id,"name":name,"command":command,"icon":icon,
        "runOnWorktreeCreate":v["runOnWorktreeCreate"] == true,
        "previewUrl":preview,"autoOpenPreview":preview.is_some() && v["autoOpenPreview"] == true}))
}

/// `t3.json` scripts: `None` when the file is unreadable as JSON (T3 ignores it whole).
fn file_scripts(contents: &str) -> Option<Vec<Value>> {
    let file: Value = serde_json::from_str(contents).ok()?;
    let scripts = match &file["scripts"] {
        Value::Null => return Some(vec![]),
        Value::Array(a) if a.len() <= FILE_SCRIPTS_MAX => a,
        _ => return None,
    };
    scripts.iter().map(|s| action_row(s, None)).collect()
}

/// T3 `nextProjectScriptId`: a slug of the name, unique among `taken`.
fn script_id(name: &str, taken: &[String]) -> String {
    let mut base = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let mut base = base.trim_matches('-').to_owned();
    if base.is_empty() {
        base = "script".into();
    }
    base.truncate(SCRIPT_ID_MAX);
    let base = base.trim_end_matches('-').to_owned();
    if !taken.contains(&base) {
        return base;
    }
    (2..10_000)
        .map(|n| {
            let tail = format!("-{n}");
            format!(
                "{}{tail}",
                &base[..base.len().min(SCRIPT_ID_MAX - tail.len())]
            )
        })
        .find(|c| !taken.contains(c))
        .unwrap_or(base)
}

/// The project's saved actions, `t3.json`'s state and the file actions not saved yet.
async fn actions_of(s: &App, project: &Value) -> Result<(Value, Value, Value)> {
    let rpc = s.rpc().await?;
    let settings = rpc.unary("server.getConfig", &json!({})).await?["settings"].take();
    let saved = saved_scripts(&settings, project).clone();
    let root = project["workspaceRoot"]
        .as_str()
        .ok_or(Failure("unknown project"))?;
    let file = rpc
        .unary(
            "projects.readFile",
            &json!({"cwd":root,"relativePath":"t3.json","allowMissing":true}),
        )
        .await;
    let (state, offered) = match file {
        Ok(f) if f["exists"] == false => ("missing", vec![]),
        Ok(f) if f["truncated"] == true => ("invalid", vec![]),
        Ok(f) => match f["contents"].as_str().and_then(file_scripts) {
            Some(rows) => ("valid", rows),
            None => ("invalid", vec![]),
        },
        Err(_) => ("missing", vec![]),
    };
    let have = |row: &Value| {
        saved.as_array().into_iter().flatten().any(|s| {
            s["command"] == row["command"]
                || s["name"].as_str().map(str::to_lowercase)
                    == row["name"].as_str().map(str::to_lowercase)
        })
    };
    let offered: Vec<_> = offered.into_iter().filter(|r| !have(r)).collect();
    Ok((saved, json!(state), json!(offered)))
}

/// `GET /v3/chat/terminal/{id}/actions`.
pub(super) async fn actions(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let Some(project) = project_of(&s, &id).await? else {
        return Ok(Json(json!({"actions":[],"file":"missing","importable":[]})));
    };
    let (saved, file, importable) = actions_of(&s, &project).await?;
    let rows: Vec<_> = saved
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| action_row(v, v["id"].as_str()))
        .collect();
    Ok(Json(
        json!({"actions":rows,"file":file,"importable":importable}),
    ))
}

/// `POST /v3/chat/terminal/{id}/actions/import`: saves `t3.json`'s actions for this project,
/// the way T3's "Import from t3.json" does. Nothing in the file runs until it is saved.
pub(super) async fn import_actions(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let project = project_of(&s, &id)
        .await?
        .ok_or(Failure("this folder has no project actions"))?;
    let (saved, _, importable) = actions_of(&s, &project).await?;
    let rpc = s.rpc().await?;
    let settings = rpc.unary("server.getConfig", &json!({})).await?["settings"].take();
    let pid = project["id"].as_str().ok_or(Failure("unknown project"))?;
    let next = merged_scripts(&saved, &importable);
    // One home for a project's actions: `project.scripts`, which Project Settings edits too.
    rpc.unary(
        "projects.mutate",
        &json!({"type":"project.update","commandId":random_id(),"projectId":pid,"scripts":next}),
    )
    .await?;
    super::admin::drop_script_override(&rpc, &settings, pid).await?;
    actions(State(s), Path(id)).await
}

/// The saved list with the file's actions appended as engine `ProjectScript`s.
fn merged_scripts(saved: &Value, importable: &Value) -> Value {
    let mut next: Vec<Value> = saved.as_array().cloned().unwrap_or_default();
    let mut taken: Vec<String> = next
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    for row in importable.as_array().into_iter().flatten() {
        let id = script_id(row["name"].as_str().unwrap_or_default(), &taken);
        taken.push(id.clone());
        let mut script = json!({"id":id,"name":row["name"],"command":row["command"],"icon":row["icon"],
            "runOnWorktreeCreate":row["runOnWorktreeCreate"]});
        if let Some(url) = row["previewUrl"].as_str() {
            script["previewUrl"] = json!(url);
            script["autoOpenPreview"] = row["autoOpenPreview"].clone();
        }
        next.push(script);
    }
    json!(next)
}

#[derive(Deserialize)]
pub(super) struct Run {
    slot: u8,
    action: String,
}

/// `POST /v3/chat/terminal/{id}/run`: types a saved action into a terminal tab, as T3 does
/// (a leading space keeps it out of shell history).
pub(super) async fn run(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Run>,
) -> Result<Json<Value>> {
    let terminal = terminal_id(input.slot)?;
    let project = project_of(&s, &id)
        .await?
        .ok_or(Failure("unknown project action"))?;
    let (saved, ..) = actions_of(&s, &project).await?;
    let command = saved
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["id"] == input.action.as_str())
        .and_then(|v| action_row(v, None))
        .ok_or(Failure("unknown project action"))?["command"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.write",
            &json!({"threadId":thread,"terminalId":terminal,"data":format!(" {command}\r")}),
        )
        .await?;
    Ok(Json(Value::Null))
}

#[cfg(test)]
mod action_tests {
    use super::*;

    #[test]
    fn saved_actions_follow_the_engine_precedence() {
        let project = json!({"id":"p","scripts":[{"id":"own"}]});
        let defaults = json!([{"id":"machine"}]);
        let mut s = json!({"defaultProjectScripts":defaults,"projectSettingsOverrides":{},"projectScriptOverrides":{},"projectSettingsFolded":false});
        assert_eq!(saved_scripts(&s, &project), &json!([{"id":"own"}]));
        s["projectScriptOverrides"]["p"] = Value::Null;
        assert_eq!(saved_scripts(&s, &project), &defaults);
        s["projectSettingsFolded"] = json!(true);
        assert_eq!(saved_scripts(&s, &project), &defaults);
        s["projectSettingsOverrides"]["p"] = json!({"defaultProjectScripts":[{"id":"over"}]});
        assert_eq!(saved_scripts(&s, &project), &json!([{"id":"over"}]));
    }

    #[test]
    fn t3_json_scripts_are_read_like_t3_and_imported_with_unique_ids() {
        let file = r#"{"scripts":[
            {"name":"Setup","command":"pnpm install","icon":"configure","runOnWorktreeCreate":true},
            {"name":"Dev","command":"pnpm dev","previewUrl":"http://localhost:3000","autoOpenPreview":true},
            {"name":"Odd","command":"x","icon":"rocket"}]}"#;
        let rows = file_scripts(file).unwrap();
        assert_eq!(rows[0]["runOnWorktreeCreate"], true);
        assert_eq!(rows[1]["previewUrl"], "http://localhost:3000");
        assert_eq!(rows[1]["autoOpenPreview"], true);
        assert_eq!(rows[2]["icon"], "play");
        assert!(file_scripts("{not json").is_none());
        assert!(file_scripts(r#"{"scripts":[{"name":" ","command":"x"}]}"#).is_none());
        assert_eq!(file_scripts("{}").unwrap(), Vec::<Value>::new());
        let saved = json!([{"id":"dev","name":"Old dev","command":"npm run dev","icon":"play","runOnWorktreeCreate":false}]);
        let next = merged_scripts(&saved, &json!(rows));
        let ids: Vec<_> = next
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["dev", "setup", "dev-2", "odd"]);
        assert_eq!(next[2]["previewUrl"], "http://localhost:3000");
        assert!(next[1].get("previewUrl").is_none());
        assert_eq!(
            script_id("Build & Test: Everything Right Now!", &[]),
            "build-test-everything-ri"
        );
        assert_eq!(script_id("!!!", &[]), "script");
    }
}

/// A local dev server the engine found listening (T3 `subscribeDiscoveredLocalServers`), kept
/// only when it is a loopback http(s) URL the preview may load.
fn local_servers(list: &Value) -> Vec<Value> {
    list["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let url = url::Url::parse(s["url"].as_str()?).ok()?;
            let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
            (matches!(url.scheme(), "http" | "https") && loopback && url.port().is_some()).then(
                || {
                    json!({"url":url.as_str(),"port":s["port"],"processName":s["processName"],
                    "fromTerminal":!s["terminal"].is_null(),"fromAgent":s["agent"].is_object()})
                },
            )
        })
        .collect()
}

/// `GET /v3/chat/preview/servers`: the engine's current scan of local dev servers.
pub(super) async fn servers(State(s): State<App>) -> Result<Json<Value>> {
    let mut stream = s
        .rpc()
        .await?
        .stream("subscribeDiscoveredLocalServers", &json!({}))
        .await?;
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .map_err(|_| Failure("local server scan timed out"))?
        .ok_or(Failure("local server scan ended"))??;
    Ok(Json(json!({"servers":local_servers(&first)})))
}

#[cfg(test)]
mod server_tests {
    use super::*;

    #[test]
    fn only_loopback_dev_servers_reach_the_preview() {
        let list = json!({"scannedAt":"t","servers":[
            {"host":"127.0.0.1","port":5173,"url":"http://127.0.0.1:5173/","processName":"node","pid":1,"terminal":{"threadId":"t","terminalId":"arca"}},
            {"host":"localhost","port":3000,"url":"http://localhost:3000/","processName":null,"pid":null,"terminal":null,"agent":{"threadId":"t"}},
            {"host":"0.0.0.0","port":8080,"url":"http://192.168.0.2:8080/","processName":"x","pid":2,"terminal":null},
            {"host":"localhost","port":1,"url":"file:///etc/passwd","processName":null,"pid":null,"terminal":null}]});
        assert_eq!(
            local_servers(&list),
            vec![
                json!({"url":"http://127.0.0.1:5173/","port":5173,"processName":"node","fromTerminal":true,"fromAgent":false}),
                json!({"url":"http://localhost:3000/","port":3000,"processName":null,"fromTerminal":false,"fromAgent":true}),
            ]
        );
    }
}
