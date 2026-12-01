//! Git operations are scoped to the chat's checkout. The engine owns staging, pushes and PRs.
use super::*;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Action {
    Commit {
        branch: String,
        message: String,
        files: Vec<String>,
        #[serde(rename = "featureBranch")]
        feature_branch: bool,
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
    CreatePr {
        branch: String,
        title: String,
        body: String,
    },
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
    let head = tokio::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(&cwd)
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned());
    Ok(Json(
        json!({"branch":v["refName"],"head":head,"remote":v["hasPrimaryRemote"],"isDefault":v["isDefaultRef"],
        "upstream":v["hasUpstream"],"ahead":v["aheadCount"],"behind":v["behindCount"],
        "prText":s.git_card_engine,
        "files":v["workingTree"]["files"].as_array().into_iter().flatten().filter_map(|f|f["path"].as_str()?.strip_prefix(&prefix)).collect::<Vec<_>>(),
        "pr":(v["pr"]["state"] == "open").then(||web_url(&v["pr"]["url"])).flatten()}),
    ))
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
        // Handled by `act` through the engine's own pull and switch calls.
        Action::Pull { .. } | Action::SwitchBranch { .. } => return Err("failed"),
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
            if message.trim().is_empty() || message.chars().count() > 10000 {
                return Err("message");
            }
            input["action"] = json!("commit");
            input["commitMessage"] = json!(message.trim());
            input["filePaths"] = json!(files);
            input["featureBranch"] = json!(feature_branch);
        }
        Action::Push { .. } => {
            input["action"] = json!("push");
        }
        Action::Pull { .. } | Action::SwitchBranch { .. } => return Err("failed"),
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
    match result["action"].as_str() {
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

/// `{current, branches}` from an engine ref list; no branches outside a repository.
pub(super) fn branch_list(refs: &Value) -> Value {
    let current = refs["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["current"] == true)
        .map(|r| r["name"].clone());
    json!({"current":current,"branches":if refs["isRepo"] == true { local_names(refs) } else { vec![] }})
}

pub(super) async fn branches(State(s): State<App>, Path(id): Path<String>) -> Result<Json<Value>> {
    let p = s.detail(&id).await?;
    let cwd = projects::folder(&s, &p).await?;
    let refs = local_refs(&s.rpc().await?, &cwd).await?;
    Ok(Json(branch_list(&refs)))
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
        Some(name) if refs.is_some_and(|r| local_names(r).contains(&name)) => {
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
        Some(_) => Some(local_refs(rpc, cwd).await?),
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
    fn pull_and_switch_only_run_on_the_displayed_branch_and_a_listed_local_branch() {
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
        for bad in ["origin/main", "--detach", "gone"] {
            assert_eq!(
                local_call(&state, "work", Some(&refs), Some(bad)),
                Err("branchChanged")
            );
        }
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
