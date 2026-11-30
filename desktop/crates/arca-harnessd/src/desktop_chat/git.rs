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
    CreatePr {
        branch: String,
        title: String,
        body: String,
    },
}

async fn checkout(s: &App, id: &str) -> Result<(T3Client, String, Value)> {
    let p = s.detail(id).await?;
    let cwd = projects::folder(s, &p).await?;
    Ok((s.rpc().await?, cwd, p["thread"]["projectId"].clone()))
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
    let (rpc, cwd, _) = checkout(&s, &id).await?;
    let v = read(&rpc, &cwd, false).await?;
    if v["isRepo"] == false {
        return Ok(Json(Value::Null));
    }
    if v["isRepo"] != true {
        return Err(Failure("invalid git status"));
    }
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
        "files":v["workingTree"]["files"].as_array().into_iter().flatten().filter_map(|f|f["path"].as_str()).collect::<Vec<_>>(),
        "pr":(v["pr"]["state"] == "open").then(||web_url(&v["pr"]["url"])).flatten()}),
    ))
}

fn input(action: Action, state: &Value) -> std::result::Result<Value, &'static str> {
    let branch = match &action {
        Action::Commit { branch, .. }
        | Action::Push { branch }
        | Action::CreatePr { branch, .. } => branch,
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
        Action::CreatePr { title, body, .. } => {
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
    if has(&["branch changed", "base branch", "detached head"]) {
        "branchChanged"
    } else if has(&[
        "authentication",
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
        "fetch first",
        "rejected",
        "remote contains work",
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
            json!({"kind":"pr","url":web_url(&result["pr"]["url"])})
        }
        _ => json!({"error":"failed"}),
    }
}

pub(super) async fn act(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(action): Json<Action>,
) -> Result<Json<Value>> {
    let (rpc, cwd, project) = checkout(&s, &id).await?;
    let state = read(&rpc, &cwd, true).await?;
    let mut payload = match input(action, &state) {
        Ok(v) => v,
        Err(code) => return Ok(Json(json!({"error":code}))),
    };
    payload["cwd"] = json!(cwd);
    payload["actionId"] = json!(random_id());
    payload["threadId"] = json!(id);
    payload["projectId"] = project;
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
        let p = input(commit("work", "visible"), &state).unwrap();
        assert_eq!(p["filePaths"], json!(["visible"]));
        assert_eq!(p["commitMessage"], "Fix menu");
        assert_eq!(
            input(commit("main", "visible"), &state),
            Err("branchChanged")
        );
        assert_eq!(input(commit("work", "gone"), &state), Err("filesChanged"));
        assert_eq!(
            input(
                commit("work", "visible"),
                &json!({"isRepo":true,"refName":"work"})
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
        assert_eq!(input(request(), &status), Err("noRemote"));
        status["hasPrimaryRemote"] = json!(true);
        assert_eq!(
            input(request(), &status).unwrap()["pullRequestText"],
            json!({"title":"Fix menu","body":"Line one\nLine two"})
        );
        assert_eq!(issue("GitHub CLI not authenticated: gh auth login"), "auth");
        assert_eq!(issue("push_rejected_non_fast_forward"), "rejected");
        assert_eq!(
            action_result(
                &json!({"result":{"action":"create_pr","pr":{"status":"created","url":"file:///tmp/x"}}})
            ),
            json!({"kind":"pr","url":null})
        );
    }
}
