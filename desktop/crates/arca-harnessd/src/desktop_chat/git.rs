//! Git operations are scoped to the chat's checkout. The engine owns staging, pushes and PRs.
use super::*;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Action {
    Commit {
        branch: String,
        /// Empty lets the engine's text model write the message (T3's commit dialog).
        message: String,
        files: Vec<String>,
        #[serde(rename = "featureBranch")]
        feature_branch: bool,
        /// Also push, or push and open a pull request, in the same engine action.
        #[serde(default)]
        then: Option<Then>,
    },
    Push {
        branch: String,
    },
    Pull {
        branch: String,
    },
    SwitchBranch {
        branch: String,
        name: String,
    },
    CreateBranch {
        branch: String,
        name: String,
    },
    CreatePr {
        branch: String,
        title: String,
        body: String,
    },
    /// Creates a hosted repository for a folder with no remote and pushes the branch (T3 publish).
    Publish {
        branch: String,
        repository: String,
        #[serde(default)]
        public: bool,
    },
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Then {
    Push,
    Pr,
}

pub(super) fn patched_engine(binary: &std::path::Path) -> bool {
    std::fs::read_to_string(binary.with_file_name("ARCA_GIT_CARD"))
        .is_ok_and(|version| version.trim() == "1")
}

async fn git_output(cwd: &str, args: &[&str]) -> Result<Vec<u8>> {
    let out = tokio::process::Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .await?;
    if !out.status.success() {
        return Err(Failure("could not inspect git checkout"));
    }
    Ok(out.stdout)
}

async fn repo_prefix(cwd: &str) -> Result<String> {
    let bytes = git_output(cwd, &["rev-parse", "--show-prefix"]).await?;
    let path = String::from_utf8(bytes).map_err(|_| Failure("invalid git prefix"))?;
    Ok(path.strip_suffix('\n').unwrap_or(&path).to_owned())
}

async fn other_files_staged(cwd: &str, files: &[Value]) -> Result<bool> {
    let staged = git_output(
        cwd,
        &[
            "-c",
            "diff.relative=false",
            "diff",
            "--cached",
            "--no-renames",
            "--name-only",
            "-z",
        ],
    )
    .await?;
    let selected: std::collections::HashSet<_> = files
        .iter()
        .filter_map(Value::as_str)
        .map(str::as_bytes)
        .collect();
    Ok(staged
        .split(|&b| b == 0)
        .any(|p| !p.is_empty() && !selected.contains(p)))
}

fn web_url(v: &Value) -> Option<&str> {
    let text = v.as_str()?;
    let url = url::Url::parse(text).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(text)
}

async fn read(rpc: &T3Client, cwd: &str, local_only: bool) -> Result<Value> {
    Ok(rpc
        .unary(
            "vcs.refreshStatus",
            &json!({"cwd":cwd,"localOnly":local_only}),
        )
        .await?)
}

pub(super) async fn status(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let v = read(&s.rpc().await?, &cwd, false).await?;
    if v["isRepo"] == false {
        return Ok(Json(Value::Null));
    }
    if v["isRepo"] != true {
        return Err(Failure("invalid git status"));
    }
    let prefix = repo_prefix(&cwd).await?;
    let head = short_head(&cwd).await;
    Ok(Json(status_view(&v, &prefix, head, s.git_card_engine)))
}

async fn short_head(cwd: &str) -> Option<String> {
    tokio::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(cwd)
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
}

/// The card's view of an engine status (`vcs.refreshStatus` or a merged live status).
fn status_view(v: &Value, prefix: &str, head: Option<String>, pr_text: bool) -> Value {
    json!({"branch":v["refName"],"head":head,"remote":v["hasPrimaryRemote"],"isDefault":v["isDefaultRef"],
        "upstream":v["hasUpstream"],"ahead":v["aheadCount"],"behind":v["behindCount"],
        "prText":pr_text,
        "files":v["workingTree"]["files"].as_array().into_iter().flatten().filter_map(|f|f["path"].as_str()?.strip_prefix(prefix)).collect::<Vec<_>>(),
        "pr":(v["pr"]["state"] == "open").then(||web_url(&v["pr"]["url"])).flatten()})
}

/// Folds one `subscribeVcsStatus` event into the full status. Remote fields stay until the
/// engine reports them again; a status is complete once a snapshot arrived.
fn merge_live(state: &mut Value, event: &Value) -> bool {
    let fold = |state: &mut Value, part: &Value| {
        if let (Some(into), Some(from)) = (state.as_object_mut(), part.as_object()) {
            for (k, v) in from {
                into.insert(k.clone(), v.clone());
            }
        }
    };
    let remote = |state: &mut Value, part: &Value| {
        if part.is_null() {
            fold(
                state,
                &json!({"hasUpstream":false,"aheadCount":0,"behindCount":0,"pr":null}),
            );
        } else {
            fold(state, part);
        }
    };
    match event["_tag"].as_str() {
        Some("snapshot") => {
            *state = json!({});
            fold(state, &event["local"]);
            remote(state, &event["remote"]);
        }
        Some("localUpdated") if state.get("isRepo").is_some() => fold(state, &event["local"]),
        Some("remoteUpdated") if state.get("isRepo").is_some() => remote(state, &event["remote"]),
        _ => return false,
    }
    true
}

/// `GET /v3/chat/threads/{id}/git/live`: the card's status as Server-Sent Events, pushed by the
/// engine's own watcher (T3 `subscribeVcsStatus`) instead of read on each turn.
pub(super) async fn live(State(s): State<App>, Path(id): Path<String>) -> Result<Response> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let prefix = repo_prefix(&cwd).await.unwrap_or_default();
    let pr_text = s.git_card_engine;
    let mut rpc = s
        .rpc()
        .await?
        .stream("subscribeVcsStatus", &json!({"cwd":cwd}))
        .await?;
    let (tx, rx) =
        tokio::sync::mpsc::channel::<std::result::Result<Event, std::convert::Infallible>>(16);
    tokio::spawn(async move {
        let mut state = json!({});
        loop {
            let Some(item) = super::terminal::next_attached(&tx, rpc.next()).await else {
                return;
            };
            let frame = match item {
                Ok(event) if merge_live(&mut state, &event) => {
                    let view = if state["isRepo"] == true {
                        status_view(&state, &prefix, short_head(&cwd).await, pr_text)
                    } else {
                        Value::Null
                    };
                    Event::default().event("status").data(view.to_string())
                }
                Ok(_) => continue,
                Err(_) => Event::default()
                    .event("failure")
                    .data("\"git status stream failed\""),
            };
            if tx.send(Ok(frame)).await.is_err() {
                return;
            }
        }
    });
    Ok(Sse::new(tokio_stream::wrappers::ReceiverStream::new(rx))
        .keep_alive(KeepAlive::default())
        .into_response())
}

fn input(
    action: Action,
    state: &Value,
    prefix: &str,
    patched: bool,
) -> std::result::Result<Value, &'static str> {
    let branch = match &action {
        Action::Commit { branch, .. }
        | Action::Push { branch }
        | Action::CreatePr { branch, .. } => branch,
        // Handled by `act` through the engine's own pull, switch and branch calls.
        Action::Pull { .. }
        | Action::SwitchBranch { .. }
        | Action::CreateBranch { .. }
        | Action::Publish { .. } => {
            return Err("failed");
        }
    };
    if state["isRepo"] != true || branch.is_empty() || state["refName"] != branch.as_str() {
        return Err("branchChanged");
    }
    let mut input = json!({"expectedBranch":branch});
    match action {
        Action::Commit {
            message,
            files,
            feature_branch,
            then,
            ..
        } => {
            let live: std::collections::HashSet<_> = state["workingTree"]["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f["path"].as_str())
                .collect();
            if live.is_empty() {
                return Err("nothing");
            }
            let files: Vec<_> = files.iter().map(|path| format!("{prefix}{path}")).collect();
            if files.is_empty() || files.iter().any(|f| !live.contains(f.as_str())) {
                return Err("filesChanged");
            }
            if message.chars().count() > 10000 {
                return Err("message");
            }
            input["action"] = json!(match then {
                None => "commit",
                Some(Then::Push) => "commit_push",
                Some(Then::Pr) => "commit_push_pr",
            });
            if !message.trim().is_empty() {
                input["commitMessage"] = json!(message.trim());
            }
            input["filePaths"] = json!(files);
            input["featureBranch"] = json!(feature_branch);
        }
        Action::Push { .. } => {
            input["action"] = json!("push");
        }
        Action::Pull { .. }
        | Action::SwitchBranch { .. }
        | Action::CreateBranch { .. }
        | Action::Publish { .. } => {
            return Err("failed");
        }
        Action::CreatePr { title, body, .. } => {
            if !patched {
                return Err("updateRequired");
            }
            if title.trim().is_empty()
                || title.chars().count() > 256
                || body.chars().count() > 60000
            {
                return Err("title");
            }
            input["action"] = json!("create_pr");
            input["pullRequestText"] = json!({"title":title.trim(),"body":body});
        }
    }
    if input["action"] != "commit" && state["hasPrimaryRemote"] == false {
        return Err("noRemote");
    }
    Ok(input)
}

fn issue(message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| m.contains(k));
    if has(&["branch changed", "detached head"]) {
        "branchChanged"
    } else if has(&[
        "github cli is not installed",
        "github cli not installed",
        "gh: command not found",
        "gh: not found",
        "spawn gh enoent",
        "githubclimissingerror",
        "install the github cli",
        "gh is not installed",
    ]) {
        "ghMissing"
    } else if has(&[
        "authentication failed",
        "could not read username",
        "publickey",
    ]) {
        "credentials"
    } else if has(&[
        "not logged",
        "gh auth",
        "not authenticated",
        "login required",
        "not signed",
        "unauthorized",
        "bad credentials",
        "no github credential",
        "githubnotsignedin",
    ]) {
        "auth"
    } else if has(&[
        "non_fast_forward",
        "non-fast-forward",
        "remote rejected",
        "push rejected",
    ]) {
        "rejected"
    } else if has(&[
        "no remote",
        "remote is configured",
        "remote configured",
        "no push target",
    ]) {
        "noRemote"
    } else if has(&["nothing to commit", "no changes to commit"]) {
        "nothing"
    } else {
        "failed"
    }
}

fn action_result(event: &Value) -> Value {
    let result = &event["result"];
    let created =
        result["commit"]["status"] == "created" && result["commit"]["commitSha"].is_string();
    match result["action"].as_str() {
        Some("commit_push" | "commit_push_pr") if created => {
            let pushed = matches!(
                result["push"]["status"].as_str(),
                Some("pushed" | "skipped_up_to_date")
            );
            let pr = matches!(
                result["pr"]["status"].as_str(),
                Some("created" | "opened_existing")
            );
            json!({"kind":"committed","sha":result["commit"]["commitSha"],"pushed":pushed,
                "branch":result["branch"]["name"],"pr":pr.then(|| web_url(&result["pr"]["url"])).flatten()})
        }
        Some("commit_push" | "commit_push_pr")
            if result["commit"]["status"] == "skipped_no_changes" =>
        {
            json!({"error":"nothing"})
        }
        Some("commit") if result["commit"]["status"] == "skipped_no_changes" => {
            json!({"error":"nothing"})
        }
        Some("commit")
            if result["commit"]["status"] == "created"
                && result["commit"]["commitSha"].is_string() =>
        {
            json!({"kind":"committed","sha":result["commit"]["commitSha"]})
        }
        Some("push")
            if result["push"]["status"] == "pushed"
                || result["push"]["status"] == "skipped_up_to_date" =>
        {
            json!({"kind":"pushed"})
        }
        Some("create_pr")
            if result["pr"]["status"] == "created"
                || result["pr"]["status"] == "opened_existing" =>
        {
            json!({"kind":"pr","status":result["pr"]["status"],"url":web_url(&result["pr"]["url"])})
        }
        _ => json!({"error":"failed"}),
    }
}

pub(super) async fn local_refs(rpc: &T3Client, cwd: &str) -> Result<Value> {
    Ok(rpc
        .unary(
            "vcs.listRefs",
            &json!({"cwd":cwd,"refKind":"local","limit":200}),
        )
        .await?)
}

pub(super) fn local_names(refs: &Value) -> Vec<&str> {
    refs["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["isRemote"] != true)
        .filter_map(|r| r["name"].as_str())
        .collect()
}

/// Remote branches with no local branch of the same name (the engine dedupes them).
fn remote_names(refs: &Value) -> Vec<&str> {
    refs["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["isRemote"] == true)
        .filter_map(|r| r["name"].as_str())
        .filter(|n| !n.ends_with("/HEAD"))
        .collect()
}

/// A new branch name git would accept (`git check-ref-format --branch`), checked here so the
/// caller's text never reaches git as anything but a validated name.
fn branch_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.ends_with(".lock")
        && name != "@"
        && name != "HEAD"
        && !name.contains("..")
        && !name.contains("//")
        && !name.contains("@{")
        && !name.contains("/.")
        && !name.split('/').any(|part| part.ends_with(".lock"))
        && !name
            .chars()
            .any(|c| c.is_ascii_control() || c == ' ' || "~^:?*[\\".contains(c))
}

/// `{current, branches}` from an engine ref list; no branches outside a repository.
pub(super) fn branch_list(refs: &Value) -> Value {
    let current = refs["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["current"] == true)
        .map(|r| r["name"].clone());
    let repo = refs["isRepo"] == true;
    json!({"current":current,"branches":if repo { local_names(refs) } else { vec![] },
        "remotes":if repo { remote_names(refs) } else { vec![] }})
}

pub(super) async fn branches(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let refs = all_refs(&s.rpc().await?, &cwd).await?;
    Ok(Json(branch_list(&refs)))
}

async fn all_refs(rpc: &T3Client, cwd: &str) -> Result<Value> {
    Ok(rpc
        .unary(
            "vcs.listRefs",
            &json!({"cwd":cwd,"refKind":"all","limit":200}),
        )
        .await?)
}

/// The engine call for a pull (`target` None) or a switch, after checking the UI's view is still current.
fn local_call(
    state: &Value,
    branch: &str,
    refs: Option<&Value>,
    target: Option<&str>,
) -> std::result::Result<(&'static str, Value), &'static str> {
    if state["isRepo"] != true || branch.is_empty() || state["refName"] != branch {
        return Err("branchChanged");
    }
    match target {
        None if state["hasPrimaryRemote"] == false => Err("noRemote"),
        None => Ok(("vcs.pull", json!({}))),
        Some(name)
            if refs.is_some_and(|r| {
                local_names(r).contains(&name) || remote_names(r).contains(&name)
            }) =>
        {
            Ok(("vcs.switchRef", json!({"refName":name})))
        }
        Some(_) => Err("branchChanged"),
    }
}

/// The engine's own words for a refused pull or switch (dirty tree, conflicts), never a generic failure.
fn engine_failure(e: &T3Error) -> Value {
    let T3Error::Rejected { summary, .. } = e else {
        return json!({"error":"failed"});
    };
    let text = e
        .first_error_payload()
        .and_then(|p| p["detail"].as_str())
        .unwrap_or(summary);
    let text: String = text.trim().chars().take(400).collect();
    if text.is_empty() {
        json!({"error":"failed"})
    } else {
        json!({"error":"failed","message":text})
    }
}

/// The engine only says "git pull failed" when a fast-forward is impossible or a dirty file would be
/// overwritten. Say which, from the checkout's own state, so the card never shows a bare failure.
fn pull_refusal(state: &Value, upstream_changed: &[&str]) -> Option<&'static str> {
    let count = |key: &str| state[key].as_u64().unwrap_or(0);
    if count("aheadCount") > 0 && count("behindCount") > 0 {
        return Some(
            "This branch has commits the remote does not, and the remote has new commits, so it cannot be fast-forwarded. Push or rebase it first.",
        );
    }
    let overlaps = state["workingTree"]["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["path"].as_str())
        .any(|path| upstream_changed.contains(&path));
    overlaps.then_some(
        "Your local changes would be overwritten by the pull. Commit, stash, or discard them, then pull again.",
    )
}

fn local_result(call: &str, done: &Value, name: Option<&str>) -> Value {
    match (call, done["status"].as_str()) {
        ("vcs.pull", Some(status @ ("pulled" | "skipped_up_to_date"))) => {
            json!({"kind":"pulled","upToDate":status == "skipped_up_to_date"})
        }
        ("vcs.switchRef", _) => {
            json!({"kind":"switched","branch":done["refName"].as_str().or(name)})
        }
        ("vcs.createRef", _) => {
            json!({"kind":"switched","branch":done["refName"].as_str().or(name)})
        }
        _ => json!({"error":"failed"}),
    }
}

async fn local(
    rpc: &T3Client,
    cwd: &str,
    state: &Value,
    branch: &str,
    target: Option<&str>,
) -> Result<Value> {
    let refs = match target {
        Some(_) => Some(all_refs(rpc, cwd).await?),
        None => None,
    };
    let (call, mut payload) = match local_call(state, branch, refs.as_ref(), target) {
        Ok(v) => v,
        Err(code) => return Ok(json!({"error":code})),
    };
    payload["cwd"] = json!(cwd);
    match rpc.unary(call, &payload).await {
        Ok(done) => Ok(local_result(call, &done, target)),
        Err(e @ T3Error::Rejected { .. }) => {
            let mut failure = engine_failure(&e);
            if call == "vcs.pull" && failure["message"] == "git pull failed" {
                let changed = git_output(
                    cwd,
                    &[
                        "-c",
                        "diff.relative=false",
                        "diff",
                        "--name-only",
                        "-z",
                        "HEAD",
                        "@{upstream}",
                    ],
                )
                .await
                .unwrap_or_default();
                let changed: Vec<_> = changed
                    .split(|&b| b == 0)
                    .filter_map(|p| std::str::from_utf8(p).ok())
                    .collect();
                if let Some(why) = pull_refusal(state, &changed) {
                    failure["message"] = json!(why);
                }
            }
            Ok(failure)
        }
        Err(e) => Err(e.into()),
    }
}

/// `name` or `owner/name` as GitHub accepts it, so caller text reaches the engine only as a name.
fn repository_name_ok(name: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p != "."
            && p != ".."
            && !p.starts_with('-')
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    match name.split_once('/') {
        Some((owner, repo)) => part(owner) && part(repo),
        None => part(name),
    }
}

/// Publishing is offered only for a checkout on a branch with no remote yet; private unless asked.
fn publish_call(
    state: &Value,
    branch: &str,
    repository: &str,
    public: bool,
) -> std::result::Result<Value, &'static str> {
    if state["isRepo"] != true || branch.is_empty() || state["refName"] != branch {
        return Err("branchChanged");
    }
    if state["hasPrimaryRemote"] != false {
        return Err("hasRemote");
    }
    if !repository_name_ok(repository) {
        return Err("repositoryName");
    }
    Ok(json!({"provider":"github","repository":repository,
        "visibility":if public { "public" } else { "private" }}))
}

/// A new branch off the checked-out one, switched to at once (T3's "Create branch").
fn create_call(
    state: &Value,
    branch: &str,
    refs: &Value,
    name: &str,
) -> std::result::Result<Value, &'static str> {
    if state["isRepo"] != true || branch.is_empty() || state["refName"] != branch {
        return Err("branchChanged");
    }
    if !branch_name_ok(name) {
        return Err("branchName");
    }
    if local_names(refs).contains(&name) {
        return Err("branchExists");
    }
    Ok(json!({"refName":name,"switchRef":true}))
}

async fn create_branch(
    rpc: &T3Client,
    cwd: &str,
    state: &Value,
    branch: &str,
    name: &str,
) -> Result<Value> {
    let refs = local_refs(rpc, cwd).await?;
    let mut payload = match create_call(state, branch, &refs, name) {
        Ok(v) => v,
        Err(code) => return Ok(json!({"error":code})),
    };
    payload["cwd"] = json!(cwd);
    match rpc.unary("vcs.createRef", &payload).await {
        Ok(done) => Ok(local_result("vcs.createRef", &done, Some(name))),
        Err(e @ T3Error::Rejected { .. }) => Ok(engine_failure(&e)),
        Err(e) => Err(e.into()),
    }
}

pub(super) async fn act(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(action): Json<Action>,
) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    if matches!(turn_status(&p["thread"], &p), "running" | "starting") {
        return Ok(Json(json!({"error":"busy"})));
    }
    let cwd = projects::folder(&s, &p).await?;
    let rpc = s.rpc().await?;
    let state = read(&rpc, &cwd, true).await?;
    let action = match action {
        Action::Pull { branch } => {
            return Ok(Json(local(&rpc, &cwd, &state, &branch, None).await?));
        }
        Action::SwitchBranch { branch, name } => {
            return Ok(Json(local(&rpc, &cwd, &state, &branch, Some(&name)).await?));
        }
        Action::CreateBranch { branch, name } => {
            return Ok(Json(
                create_branch(&rpc, &cwd, &state, &branch, name.trim()).await?,
            ));
        }
        Action::Publish {
            branch,
            repository,
            public,
        } => {
            let payload = match publish_call(&state, &branch, repository.trim(), public) {
                Ok(mut v) => {
                    v["cwd"] = json!(cwd);
                    v
                }
                Err(code) => return Ok(Json(json!({"error":code}))),
            };
            return Ok(Json(
                match rpc.unary("sourceControl.publishRepository", &payload).await {
                    Ok(done) => {
                        json!({"kind":"published","url":web_url(&done["repository"]["url"]),
                        "repository":done["repository"]["nameWithOwner"]})
                    }
                    Err(e @ T3Error::Rejected { .. }) => {
                        let mut failure = engine_failure(&e);
                        failure["error"] = json!(issue(failure["message"].as_str().unwrap_or("")));
                        failure
                    }
                    Err(e) => return Err(e.into()),
                },
            ));
        }
        other => other,
    };
    let prefix = if matches!(action, Action::Commit { .. }) && state["isRepo"] == true {
        repo_prefix(&cwd).await?
    } else {
        String::new()
    };
    let mut payload = match input(action, &state, &prefix, s.git_card_engine) {
        Ok(v) => v,
        Err(code) => return Ok(Json(json!({"error":code}))),
    };
    if !s.git_card_engine
        && let Some(files) = payload["filePaths"].as_array()
        && other_files_staged(&cwd, files).await?
    {
        return Ok(Json(json!({"error":"otherStaged"})));
    }
    payload["cwd"] = json!(cwd);
    payload["actionId"] = json!(random_id());
    payload["threadId"] = json!(id);
    payload["projectId"] = p["thread"]["projectId"].clone();
    let mut stream = rpc.stream("git.runStackedAction", &payload).await?;
    let mut outcome = None;
    while let Some(item) = stream.next().await {
        match item {
            Ok(v) if v["kind"] == "action_finished" => outcome = Some(action_result(&v)),
            Ok(v) if v["kind"] == "action_failed" => {
                outcome = Some(json!({"error":issue(v["message"].as_str().unwrap_or(""))}))
            }
            Err(e) => {
                if outcome.is_none() || outcome.as_ref().is_some_and(|v| v["error"] == "failed") {
                    let detail = e
                        .first_error_payload()
                        .map(Value::to_string)
                        .unwrap_or_default();
                    outcome = Some(json!({"error":issue(&detail)}));
                }
                break;
            }
            _ => {}
        }
    }
    Ok(Json(outcome.unwrap_or_else(|| json!({"error":"failed"}))))
}

/// A full Git object id; never an option or a ref name, since the engine passes it to git.
fn object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Deserialize)]
pub(super) struct ReviewQuery {
    /// "working-tree" (Uncommitted), "branch-range" (Changes vs the base branch) or "commit".
    source: String,
    commit: Option<String>,
    #[serde(default, rename = "ignoreWhitespace")]
    ignore_whitespace: bool,
}

/// The `review.getDiffPreview` payload for one source of the thread's checkout (T3's diff picker).
fn review_input(cwd: &str, q: &ReviewQuery) -> std::result::Result<Value, &'static str> {
    let mut input = json!({"cwd":cwd,"ignoreWhitespace":q.ignore_whitespace});
    match (q.source.as_str(), q.commit.as_deref()) {
        (kind @ ("working-tree" | "branch-range"), None) => input["sourceKind"] = json!(kind),
        ("commit", Some(sha)) if object_id(sha) => input["commitSha"] = json!(sha),
        _ => return Err("unknown diff source"),
    }
    Ok(input)
}

/// One source of a preview as the diff panel reads it. Outside a repository there is none.
fn review_source(v: &Value, kind: &str) -> Value {
    let Some(s) = v["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["kind"] == kind)
    else {
        return json!({"diff":"","repositories":[],"truncated":false,"title":null,"baseRef":null});
    };
    json!({"diff":s["diff"].as_str().unwrap_or_default(),"repositories":[],"truncated":s["truncated"] == true,
        "title":s["commitSubject"].as_str().or(s["title"].as_str()),"baseRef":s["baseRef"]})
}

/// `GET /v3/chat/threads/{id}/review`: Uncommitted, Changes vs base, or one commit of the thread's folder.
pub(super) async fn review(
    State(s): State<App>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<ReviewQuery>,
) -> Result<Json<Value>> {
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let input = review_input(&cwd, &q).map_err(Failure)?;
    let v = s
        .rpc()
        .await?
        .unary("review.getDiffPreview", &input)
        .await?;
    let kind = if q.source == "commit" {
        "commit"
    } else {
        q.source.as_str()
    };
    Ok(Json(review_source(&v, kind)))
}

/// The branch's own commits, newest first, as the engine lists them (at most 100).
fn commit_rows(v: &Value) -> Value {
    let commits: Vec<_> = v["commits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["sha"].as_str().is_some_and(object_id))
        .map(|c| json!({"sha":c["sha"],"subject":c["subject"].as_str().unwrap_or_default(),"committedAt":c["committedAt"]}))
        .collect();
    json!({"commits":commits,"truncated":v["truncated"] == true})
}

/// `GET /v3/chat/threads/{id}/review/commits`: the Commits source of the diff panel.
pub(super) async fn review_commits(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let v = s
        .rpc()
        .await?
        .unary("review.getBranchCommits", &json!({"cwd":cwd}))
        .await?;
    Ok(Json(commit_rows(&v)))
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn live_events_fold_into_the_status_the_card_reads() {
        let mut state = json!({});
        let local = |files: Value| {
            json!({"isRepo":true,"hasPrimaryRemote":true,"isDefaultRef":false,"refName":"work",
            "hasWorkingTreeChanges":true,"workingTree":{"files":files,"insertions":1,"deletions":0}})
        };
        assert!(!merge_live(
            &mut state,
            &json!({"_tag":"localUpdated","local":local(json!([]))})
        ));
        assert!(merge_live(
            &mut state,
            &json!({"_tag":"snapshot","local":local(json!([{"path":"sub/a.rs"}])),
            "remote":{"hasUpstream":true,"aheadCount":2,"behindCount":0,"pr":{"state":"open","url":"https://github.com/o/r/pull/1"}}})
        ));
        let view = status_view(&state, "sub/", Some("abc".into()), true);
        assert_eq!(view["files"], json!(["a.rs"]));
        assert_eq!(view["ahead"], 2);
        assert_eq!(view["pr"], "https://github.com/o/r/pull/1");
        assert!(merge_live(
            &mut state,
            &json!({"_tag":"localUpdated","local":local(json!([{"path":"sub/b.rs"},{"path":"top.rs"}]))})
        ));
        let view = status_view(&state, "sub/", None, true);
        assert_eq!(view["files"], json!(["b.rs"]));
        assert_eq!(view["ahead"], 2, "remote fields survive a local update");
        assert!(merge_live(
            &mut state,
            &json!({"_tag":"remoteUpdated","remote":null})
        ));
        assert_eq!(status_view(&state, "", None, true)["upstream"], false);
        assert!(!merge_live(&mut state, &json!({"_tag":"other"})));
    }

    #[test]
    fn review_sources_take_only_known_kinds_and_full_object_ids() {
        let q = |source: &str, commit: Option<&str>| ReviewQuery {
            source: source.into(),
            commit: commit.map(Into::into),
            ignore_whitespace: true,
        };
        assert_eq!(
            review_input("/w", &q("working-tree", None)).unwrap(),
            json!({"cwd":"/w","ignoreWhitespace":true,"sourceKind":"working-tree"})
        );
        assert_eq!(
            review_input("/w", &q("branch-range", None)).unwrap()["sourceKind"],
            "branch-range"
        );
        let sha = "a".repeat(40);
        assert_eq!(
            review_input("/w", &q("commit", Some(&sha))).unwrap()["commitSha"],
            sha
        );
        for (source, commit) in [
            ("commit", Some("HEAD")),
            ("commit", Some("--output=/tmp/x")),
            ("commit", Some("ABCDEF")),
            ("commit", None),
            ("working-tree", Some(sha.as_str())),
            ("everything", None),
        ] {
            assert!(
                review_input("/w", &q(source, commit)).is_err(),
                "{source} {commit:?}"
            );
        }
    }

    #[test]
    fn a_preview_source_and_commit_list_reach_the_panel_without_extra_fields() {
        let preview = json!({"sources":[
            {"kind":"working-tree","title":"Uncommitted","diff":"diff --git a/x b/x","truncated":false,"baseRef":"HEAD","diffHash":"h"},
            {"kind":"branch-range","title":"Changes vs main","diff":"","truncated":true,"baseRef":"main"}]});
        assert_eq!(
            review_source(&preview, "branch-range"),
            json!({"diff":"","repositories":[],"truncated":true,"title":"Changes vs main","baseRef":"main"})
        );
        assert_eq!(review_source(&json!({"sources":[]}), "commit")["diff"], "");
        let commit = json!({"sources":[{"kind":"commit","title":"Commit abc","commitSubject":"Fix menu","diff":"d","truncated":false,"baseRef":"p"}]});
        assert_eq!(review_source(&commit, "commit")["title"], "Fix menu");
        let sha = "b".repeat(40);
        assert_eq!(
            commit_rows(&json!({"commits":[
                {"sha":sha,"subject":"One","committedAt":"2026-12-01T00:00:00Z"},
                {"sha":"-x","subject":"bad","committedAt":"t"}],"truncated":true})),
            json!({"commits":[{"sha":sha,"subject":"One","committedAt":"2026-12-01T00:00:00Z"}],"truncated":true})
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_displayed_branch_and_files_can_be_committed() {
        let state = json!({"isRepo":true,"refName":"work","workingTree":{"files":[{"path":"visible"},{"path":"other"}]}});
        let commit = |branch: &str, path: &str| Action::Commit {
            branch: branch.into(),
            message: "  Fix menu  ".into(),
            files: vec![path.into()],
            feature_branch: false,
            then: None,
        };
        let p = input(commit("work", "visible"), &state, "", true).unwrap();
        assert_eq!(p["filePaths"], json!(["visible"]));
        assert_eq!(p["commitMessage"], "Fix menu");
        assert_eq!(
            input(commit("main", "visible"), &state, "", true),
            Err("branchChanged")
        );
        assert_eq!(
            input(commit("work", "gone"), &state, "", true),
            Err("filesChanged")
        );
        assert_eq!(
            input(
                commit("work", "visible"),
                &json!({"isRepo":true,"refName":"work"}),
                "",
                true
            ),
            Err("nothing")
        );
    }
    #[test]
    fn an_empty_message_lets_the_engine_write_it_and_then_pushes_or_opens_a_pr() {
        let state = json!({"isRepo":true,"refName":"work","hasPrimaryRemote":true,"workingTree":{"files":[{"path":"a"},{"path":"b"}]}});
        let commit = |message: &str, then| Action::Commit {
            branch: "work".into(),
            message: message.into(),
            files: vec!["b".into()],
            feature_branch: false,
            then,
        };
        let generated = input(commit("  ", None), &state, "", true).unwrap();
        assert!(generated.get("commitMessage").is_none());
        assert_eq!(generated["filePaths"], json!(["b"]));
        assert_eq!(generated["action"], "commit");
        assert_eq!(
            input(commit("Fix", Some(Then::Push)), &state, "", true).unwrap()["action"],
            "commit_push"
        );
        assert_eq!(
            input(commit("", Some(Then::Pr)), &state, "", false).unwrap()["action"],
            "commit_push_pr"
        );
        let mut local = state.clone();
        local["hasPrimaryRemote"] = json!(false);
        assert_eq!(
            input(commit("Fix", Some(Then::Push)), &local, "", true),
            Err("noRemote")
        );
        assert_eq!(
            input(commit("Fix", None), &local, "", true).unwrap()["action"],
            "commit"
        );
        let done = json!({"result":{"action":"commit_push_pr","branch":{"status":"skipped_not_requested"},
            "commit":{"status":"created","commitSha":"abc123"},"push":{"status":"pushed"},
            "pr":{"status":"created","url":"https://github.com/o/r/pull/9"}}});
        assert_eq!(
            action_result(&done),
            json!({"kind":"committed","sha":"abc123","pushed":true,"branch":null,"pr":"https://github.com/o/r/pull/9"})
        );
    }

    #[test]
    fn publishing_needs_a_remote_less_branch_and_a_plain_repository_name() {
        let state = json!({"isRepo":true,"refName":"main","hasPrimaryRemote":false});
        assert_eq!(
            publish_call(&state, "main", "me/app", false).unwrap(),
            json!({"provider":"github","repository":"me/app","visibility":"private"})
        );
        assert_eq!(
            publish_call(&state, "main", "app.js", true).unwrap()["visibility"],
            "public"
        );
        let mut remote = state.clone();
        remote["hasPrimaryRemote"] = json!(true);
        assert_eq!(
            publish_call(&remote, "main", "app", false),
            Err("hasRemote")
        );
        assert_eq!(
            publish_call(&state, "other", "app", false),
            Err("branchChanged")
        );
        for bad in ["", "a/b/c", "--x", "a b", "../x", ".", "me/..", "x;rm", "ü"] {
            assert_eq!(
                publish_call(&state, "main", bad, false),
                Err("repositoryName"),
                "{bad}"
            );
        }
    }

    #[test]
    fn new_branches_take_only_valid_unused_names_and_remote_branches_can_be_switched_to() {
        let state = json!({"isRepo":true,"refName":"work","hasPrimaryRemote":true});
        let refs = json!({"isRepo":true,"refs":[
            {"name":"work","current":true},{"name":"main","current":false},
            {"name":"origin/feature","isRemote":true,"current":false},
            {"name":"origin/HEAD","isRemote":true,"current":false}]});
        assert_eq!(
            create_call(&state, "work", &refs, "fix/menu").unwrap(),
            json!({"refName":"fix/menu","switchRef":true})
        );
        assert_eq!(
            create_call(&state, "work", &refs, "main"),
            Err("branchExists")
        );
        assert_eq!(
            create_call(&state, "old", &refs, "fix"),
            Err("branchChanged")
        );
        for bad in [
            "", "-f", "a b", "a..b", "a~1", "a^", "a:b", "x.lock", "/x", "x/", ".x", "a/.b", "@",
            "HEAD", "a@{1}", "a\\b", "a\u{7f}",
        ] {
            assert_eq!(
                create_call(&state, "work", &refs, bad),
                Err("branchName"),
                "{bad:?}"
            );
        }
        assert_eq!(
            local_call(&state, "work", Some(&refs), Some("origin/feature")).unwrap(),
            ("vcs.switchRef", json!({"refName":"origin/feature"}))
        );
        assert_eq!(
            branch_list(&refs),
            json!({"current":"work","branches":["work","main"],"remotes":["origin/feature"]})
        );
    }

    #[test]
    fn pr_text_and_known_failures_cross_the_route_without_command_output() {
        let request = || Action::CreatePr {
            branch: "work".into(),
            title: "Fix menu".into(),
            body: "Line one\nLine two".into(),
        };
        let mut status = json!({"isRepo":true,"refName":"work","hasPrimaryRemote":false});
        assert_eq!(input(request(), &status, "", true), Err("noRemote"));
        assert_eq!(input(request(), &status, "", false), Err("updateRequired"));
        status["hasPrimaryRemote"] = json!(true);
        assert_eq!(
            input(request(), &status, "", true).unwrap()["pullRequestText"],
            json!({"title":"Fix menu","body":"Line one\nLine two"})
        );
        assert_eq!(issue("GitHub CLI not authenticated: gh auth login"), "auth");
        assert_eq!(issue("push_rejected_non_fast_forward"), "rejected");
        assert_eq!(
            action_result(
                &json!({"result":{"action":"create_pr","pr":{"status":"created","url":"file:///tmp/x"}}})
            ),
            json!({"kind":"pr","status":"created","url":null})
        );
    }
    #[test]
    fn pull_and_switch_only_run_on_the_displayed_branch_and_a_listed_branch() {
        let state = json!({"isRepo":true,"refName":"work","hasPrimaryRemote":true});
        let refs = json!({"refs":[
            {"name":"work","current":true},{"name":"main","current":false},
            {"name":"origin/main","isRemote":true,"current":false}]});
        assert_eq!(
            local_call(&state, "work", None, None).unwrap().0,
            "vcs.pull"
        );
        assert_eq!(local_call(&state, "main", None, None), Err("branchChanged"));
        let no_remote = json!({"isRepo":true,"refName":"work","hasPrimaryRemote":false});
        assert_eq!(local_call(&no_remote, "work", None, None), Err("noRemote"));
        let (call, payload) = local_call(&state, "work", Some(&refs), Some("main")).unwrap();
        assert_eq!(
            (call, payload),
            ("vcs.switchRef", json!({"refName":"main"}))
        );
        for bad in ["--detach", "gone", "origin/gone"] {
            assert_eq!(
                local_call(&state, "work", Some(&refs), Some(bad)),
                Err("branchChanged")
            );
        }
        // A listed remote branch checks out as a local tracking branch (T3's switcher).
        assert!(local_call(&state, "work", Some(&refs), Some("origin/main")).is_ok());
        assert_eq!(
            local_call(&state, "stale", Some(&refs), Some("main")),
            Err("branchChanged")
        );
    }

    #[test]
    fn pull_and_switch_results_and_engine_text_reach_the_card() {
        let done = |s: &str| json!({"status":s,"refName":"work"});
        assert_eq!(
            local_result("vcs.pull", &done("pulled"), None),
            json!({"kind":"pulled","upToDate":false})
        );
        assert_eq!(
            local_result("vcs.pull", &done("skipped_up_to_date"), None),
            json!({"kind":"pulled","upToDate":true})
        );
        assert_eq!(
            local_result("vcs.pull", &done("other"), None),
            json!({"error":"failed"})
        );
        assert_eq!(
            local_result("vcs.switchRef", &json!({"refName":"main"}), Some("main")),
            json!({"kind":"switched","branch":"main"})
        );
        let failure = T3Error::Rejected {
            summary: "summary".into(),
            failure: Default::default(),
        };
        assert_eq!(
            engine_failure(&failure),
            json!({"error":"failed","message":"summary"})
        );
        assert_eq!(
            engine_failure(&T3Error::Closed("x".into())),
            json!({"error":"failed"})
        );
    }

    #[test]
    fn a_refused_pull_says_why_instead_of_git_pull_failed() {
        let diverged = json!({"aheadCount":1,"behindCount":2,"workingTree":{"files":[]}});
        assert!(
            pull_refusal(&diverged, &[])
                .unwrap()
                .contains("fast-forwarded")
        );
        let dirty = json!({"aheadCount":0,"behindCount":2,"workingTree":{"files":[{"path":"a.txt"},{"path":"wip.txt"}]}});
        assert!(
            pull_refusal(&dirty, &["a.txt", "new.txt"])
                .unwrap()
                .contains("overwritten")
        );
        assert_eq!(pull_refusal(&dirty, &["new.txt"]), None);
    }

    #[test]
    fn provider_rejection_is_not_a_push_rejection() {
        assert_eq!(issue("Provider rejected generation"), "failed");
        assert_eq!(issue("Cannot find PR base branch"), "failed");
        assert_eq!(issue("remote rejected the update"), "rejected");
        assert_eq!(issue("push rejected"), "rejected");
        assert_eq!(
            issue("fatal: Authentication failed for https://example.com"),
            "credentials"
        );
        assert_eq!(
            issue(
                "No GitHub credential on the server. Set GH_TOKEN, or install the GitHub CLI and run `gh auth login`."
            ),
            "ghMissing"
        );
    }

    #[tokio::test]
    async fn nested_checkpoint_selects_only_the_file_in_the_project() {
        let repo = tempfile::tempdir().unwrap();
        let nested = repo.path().join("sub");
        std::fs::create_dir(&nested).unwrap();
        let cwd = nested.to_str().unwrap();
        git_output(repo.path().to_str().unwrap(), &["init", "-q"])
            .await
            .unwrap();
        std::fs::write(nested.join("main.rs"), "selected").unwrap();
        std::fs::write(repo.path().join("other"), "staged").unwrap();
        git_output(repo.path().to_str().unwrap(), &["add", "other"])
            .await
            .unwrap();
        let prefix = repo_prefix(cwd).await.unwrap();
        let state = json!({"isRepo":true,"refName":"work","workingTree":{"files":[{"path":"sub/main.rs"}]}});
        let action = Action::Commit {
            branch: "work".into(),
            message: "Fix".into(),
            files: vec!["main.rs".into()],
            feature_branch: false,
            then: None,
        };
        let payload = input(action, &state, &prefix, false).unwrap();
        assert_eq!(payload["filePaths"], json!(["sub/main.rs"]));
        let files = payload["filePaths"].as_array().unwrap();
        assert!(other_files_staged(cwd, files).await.unwrap());
        git_output(repo.path().to_str().unwrap(), &["rm", "--cached", "other"])
            .await
            .unwrap();
        git_output(cwd, &["add", "main.rs"]).await.unwrap();
        assert!(!other_files_staged(cwd, files).await.unwrap());
    }

    #[test]
    fn bundled_marker_must_match_the_supported_version() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("t3");
        let marker = dir.path().join("ARCA_GIT_CARD");
        assert!(!patched_engine(&binary));
        std::fs::write(&marker, "0\n").unwrap();
        assert!(!patched_engine(&binary));
        std::fs::write(marker, "1\n").unwrap();
        assert!(patched_engine(&binary));
    }
}

/// `owner/name` and the number from a pull request URL the engine reported for this branch.
fn pr_ref(url: &str) -> Option<(String, u64)> {
    let url = url::Url::parse(url).ok()?;
    let parts: Vec<_> = url.path_segments()?.collect();
    let [owner, repo, "pull", n, ..] = parts.as_slice() else {
        return None;
    };
    let ok = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (url.scheme() == "https" && ok(owner) && ok(repo))
        .then(|| n.parse().ok().filter(|n| *n > 0))
        .flatten()
        .map(|n| (format!("{owner}/{repo}"), n))
}

/// The PR view: what the card needs from `pullRequests.detail` and `activity`, nothing more.
fn pr_view(detail: &Value, activity: &Value) -> Value {
    let actor = |a: &Value| a["login"].clone();
    let clip = |v: &Value, n: usize| {
        json!(
            v.as_str()
                .unwrap_or_default()
                .chars()
                .take(n)
                .collect::<String>()
        )
    };
    let checks: Vec<_> = detail["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["placeholder"] != true)
        .map(|c| json!({"name":clip(&c["name"], 200),"status":c["status"],"url":web_url(&c["url"]),"required":c["required"] == true}))
        .collect();
    let comments: Vec<_> = activity["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .take(30)
        .map(|c| json!({"author":actor(&c["author"]),"body":clip(&c["body"], 4000),"createdAt":c["createdAt"],
            "path":c["path"],"reviewState":c["reviewState"],"url":web_url(&c["url"])}))
        .collect();
    json!({"number":detail["number"],"repository":detail["repository"],"title":clip(&detail["title"], 300),
        "body":clip(&detail["body"], 20000),"url":web_url(&detail["url"]),"state":detail["state"],"isDraft":detail["isDraft"] == true,
        "author":actor(&detail["author"]),"mergeability":detail["mergeability"],"additions":detail["additions"],
        "deletions":detail["deletions"],"changedFiles":detail["changedFiles"],"headBranch":detail["headBranch"],
        "baseBranch":detail["baseBranch"],"reviewers":detail["reviewers"].as_array().into_iter().flatten().map(actor).collect::<Vec<_>>(),
        "checks":checks,"comments":comments,"commentCount":activity["commentCount"]})
}

/// `GET /v3/chat/threads/{id}/pr`: the open pull request of the thread's branch, read-only.
pub(super) async fn pull_request(
    State(s): State<App>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let rpc = s.rpc().await?;
    let status = read(&rpc, &cwd, false).await?;
    let Some((repository, number)) = status["pr"]["url"].as_str().and_then(pr_ref) else {
        return Ok(Json(Value::Null));
    };
    let pr = json!({"projectId":p["thread"]["projectId"],"repository":repository,"number":number});
    let detail = rpc.unary("pullRequests.detail", &pr).await?;
    let activity = rpc
        .unary("pullRequests.activity", &pr)
        .await
        .unwrap_or(Value::Null);
    Ok(Json(pr_view(&detail, &activity)))
}

#[cfg(test)]
mod pr_tests {
    use super::*;

    #[test]
    fn a_pr_url_names_its_repository_and_number_and_the_view_keeps_only_safe_fields() {
        assert_eq!(
            pr_ref("https://github.com/o/r.js/pull/42/files"),
            Some(("o/r.js".into(), 42))
        );
        for bad in [
            "http://github.com/o/r/pull/1",
            "https://github.com/o/r/issues/1",
            "https://github.com/o/r/pull/0",
            "https://github.com/o/r%20x/pull/1",
            "nope",
        ] {
            assert_eq!(pr_ref(bad), None, "{bad}");
        }
        let detail = json!({"number":4,"repository":"o/r","title":"Fix","body":"b","url":"https://github.com/o/r/pull/4",
            "state":"open","isDraft":false,"author":{"login":"me"},"mergeability":"mergeable","additions":3,"deletions":1,
            "changedFiles":2,"headBranch":"fix","baseBranch":"main","reviewers":[{"login":"you"}],
            "checks":[{"name":"ci","status":"success","url":"javascript:alert(1)"},{"name":"hidden","status":"pending","url":null,"placeholder":true}]});
        let activity = json!({"commentCount":1,"comments":[{"author":{"login":"you"},"body":"LGTM","createdAt":"t","path":null,"reviewState":"APPROVED","url":"https://github.com/o/r/pull/4#c"}]});
        let view = pr_view(&detail, &activity);
        assert_eq!(
            view["checks"],
            json!([{"name":"ci","status":"success","url":null,"required":false}])
        );
        assert_eq!(view["reviewers"], json!(["you"]));
        assert_eq!(view["comments"][0]["reviewState"], "APPROVED");
        assert_eq!(view["url"], "https://github.com/o/r/pull/4");
    }
}
