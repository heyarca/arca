use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

const THREADS: &str = "/v3/chat/threads";
const RUNS: &str = "/v3/chat/captain/runs";
const BEARER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const LIMIT: Duration = Duration::from_secs(20);

struct Fixture {
    _profile: tempfile::TempDir,
    daemon: Child,
    state: PathBuf,
    http: Client,
    origin: String,
    engine: String,
}

impl Fixture {
    async fn new(plans: Value) -> Self {
        let profile = tempfile::tempdir().unwrap();
        let state = profile.path().canonicalize().unwrap();
        let repo = state.join("repo");
        let home = state.join("home");
        let reused = state.join("reused");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-m",
                "Fixture",
            ],
        );
        git(
            &repo,
            &["worktree", "add", "-b", "reused", reused.to_str().unwrap()],
        );
        std::os::unix::fs::symlink(&reused, state.join("alias")).unwrap();
        std::fs::write(state.join("launch-plans.json"), plans.to_string()).unwrap();
        let engine =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/isolation-engine.py");
        let mut daemon = Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
            .env("HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "--desktop-chat",
                state.to_str().unwrap(),
                engine.to_str().unwrap(),
                "fixture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = daemon.stdin.take().unwrap();
        input.write_all(BEARER.as_bytes()).await.unwrap();
        drop(input);
        let port = tokio::time::timeout(
            LIMIT,
            BufReader::new(daemon.stdout.take().unwrap())
                .lines()
                .next_line(),
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        let mut fixture = Self {
            _profile: profile,
            daemon,
            state,
            http: Client::builder().no_proxy().timeout(LIMIT).build().unwrap(),
            origin: format!(
                "http://127.0.0.1:{}",
                port.strip_prefix("listening ").unwrap()
            ),
            engine: String::new(),
        };
        let providers = ok(fixture.get("/v3/chat/providers")).await;
        assert_eq!(providers["providers"][0]["instanceId"], "fixture");
        let port = std::fs::read_to_string(fixture.state.join("engine-port")).unwrap();
        fixture.engine = format!("http://127.0.0.1:{port}");
        fixture
    }

    fn get(&self, path: &str) -> RequestBuilder {
        self.http
            .get(format!("{}{path}", self.origin))
            .bearer_auth(BEARER)
    }

    fn post(&self, path: &str, body: Value) -> RequestBuilder {
        self.http
            .post(format!("{}{path}", self.origin))
            .bearer_auth(BEARER)
            .json(&body)
    }

    fn start_split(&self) -> JoinHandle<reqwest::Result<Response>> {
        tokio::spawn(self.post(RUNS, json!({
            "id":"fixture-split", "mainThreadId":BEARER, "title":"Split",
            "tasks":[{"title":"First", "task":"Do the first part", "projectId":"fixture-project"},
                     {"title":"Second", "task":"Do the second part", "projectId":"fixture-project"}]
        })).send())
    }

    fn events(&self, tag: &str) -> Vec<Value> {
        std::fs::read_to_string(self.state.join("engine-requests.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|entry| entry["tag"] == tag)
            .collect()
    }

    fn record(&self, id: &str) -> std::io::Result<String> {
        std::fs::read_to_string(self.state.join("isolated-threads").join(id))
    }

    async fn running(&self, index: usize) -> String {
        let id = ok(self
            .http
            .get(format!("{}/fixture/ready/{index}", self.engine)))
        .await;
        id.as_str().unwrap().to_owned()
    }

    async fn finish(&self, index: usize, phase: &str) {
        ok(self
            .http
            .post(format!("{}/fixture/finish/{index}", self.engine))
            .json(phase))
        .await;
    }

    async fn set_path(&self, id: &str, path: Value) {
        ok(self
            .http
            .post(format!("{}/fixture/path/{id}", self.engine))
            .json(&path))
        .await;
    }

    async fn hidden(&self, id: &str, reason: &str) {
        let detail = self.get(&format!("{THREADS}/{id}")).send().await.unwrap();
        assert_eq!(
            detail.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "isolated thread remained readable: {:?}",
            detail.text().await
        );
        assert_eq!(detail.json::<Value>().await.unwrap()["message"], reason);
        let list = ok(self.get(THREADS)).await;
        assert!(
            !list.as_array().unwrap().iter().any(|t| t["id"] == id),
            "isolated thread remained in sidebar: {list}"
        );
        let folder = self
            .get(&format!("{THREADS}/{id}/workspace"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            folder.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "workspace route accepted a detached thread: {:?}",
            folder.text().await
        );
        let send = self
            .post(
                &format!("{THREADS}/{id}/messages"),
                json!({"text":"Do not send", "messageId":"d85f1de6-4db8-4c38-82df-1cfbab59c5b9"}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(
            send.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "dispatch accepted an unbound thread"
        );
        self.no_dispatch();
    }

    fn no_dispatch(&self) {
        let commands = self.events("orchestration.dispatchCommand");
        assert!(
            commands
                .iter()
                .all(|entry| entry["payload"]["type"] != "message.dispatch"),
            "unexpected message dispatch: {commands:?}"
        );
    }

    fn quarantined(&self, ids: &[&str]) {
        for (index, launch) in self.events("orchestration.launchThread").iter().enumerate() {
            assert_eq!(launch["payload"]["threadId"], ids[index]);
            assert_eq!(
                launch["record"], "",
                "record must already be pending at launch"
            );
        }
        let cancels = self.events("worktreeSetup.cancel");
        let commands = self.events("orchestration.dispatchCommand");
        for id in ids {
            assert_eq!(
                self.record(id).unwrap(),
                "",
                "record for {id} is not pending"
            );
            assert!(
                cancels
                    .iter()
                    .any(|event| event["payload"]["threadId"] == *id),
                "no cancel for {id}"
            );
            assert!(
                commands
                    .iter()
                    .any(|event| event["payload"]["threadId"] == *id
                        && event["payload"]["type"] == "thread.delete"),
                "no delete for {id}"
            );
        }
        assert_eq!(
            cancels[0]["records"],
            json!(vec![""; ids.len()]),
            "all attempted threads must be pending before cleanup starts"
        );
        self.no_dispatch();
    }

    fn no_run(&self) {
        let runs = std::fs::read_to_string(self.state.join("captain.json"))
            .ok()
            .map(|book| serde_json::from_str::<Value>(&book).unwrap());
        assert!(
            runs.is_none_or(|book| book["runs"] == json!([])),
            "a failed split was persisted"
        );
    }

    fn launch_body(&self, strategy: &str) -> Value {
        let mut body = json!({"projectId":"fixture-project", "workspace":strategy});
        if strategy == "existing_worktree" {
            body["workspace"] = json!("worktree");
            body["worktreePath"] = json!(self.state.join("reused"));
        }
        body
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon.id() {
            // Let the daemon reap the engine even when an assertion failed.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
    }
}

fn git(repo: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn ok(request: RequestBuilder) -> Value {
    let response = request.send().await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "unexpected response: {:?}",
        response.text().await
    );
    response.json().await.unwrap()
}

async fn rejected(response: Response) -> Value {
    assert_eq!(
        response.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "launch was not refused: {:?}",
        response.text().await
    );
    response.json().await.unwrap()
}

async fn waits_for_setup(
    f: &Fixture,
    pending: &mut JoinHandle<reqwest::Result<Response>>,
    index: usize,
) -> String {
    tokio::select! {
        id = f.running(index) => id,
        response = pending => {
            let response = response.unwrap().unwrap();
            panic!("launch returned {} before setup part {} was released: {}", response.status(), index + 1, response.text().await.unwrap());
        }
    }
}

#[tokio::test]
async fn captain_quarantines_first_attempt_when_running_setup_fails() {
    // A split card has at least two parts; only its first launch should be attempted here.
    let f = Fixture::new(json!([{"cleanupError":true}])).await;
    let mut pending = f.start_split();
    let first = waits_for_setup(&f, &mut pending, 0).await;
    assert!(f.state.join("checkout-0").is_dir());
    assert!(
        !pending.is_finished(),
        "visible path is not a setup completion signal"
    );
    f.no_dispatch();
    f.finish(0, "failed").await;
    assert_eq!(
        rejected(pending.await.unwrap().unwrap()).await["message"],
        "worktree setup failed"
    );
    assert_eq!(f.events("orchestration.launchThread").len(), 1);
    f.no_run();
    f.quarantined(&[&first]);
    f.hidden(&first, "worktree setup did not complete").await;
}

#[tokio::test]
async fn captain_quarantines_both_attempts_before_cleanup_when_second_setup_fails() {
    for cleanup_error in [false, true] {
        let f =
            Fixture::new(json!([{"cleanupError":cleanup_error}, {"cleanupError":cleanup_error}]))
                .await;
        let mut pending = f.start_split();
        let first = waits_for_setup(&f, &mut pending, 0).await;
        f.finish(0, "done").await;
        let second = waits_for_setup(&f, &mut pending, 1).await;
        assert!(!pending.is_finished());
        f.no_dispatch();
        f.finish(1, "failed").await;
        assert_eq!(
            rejected(pending.await.unwrap().unwrap()).await["message"],
            "worktree setup failed"
        );
        f.no_run();
        f.quarantined(&[&first, &second]);
        let reason = if cleanup_error {
            "worktree setup did not complete"
        } else {
            "engine read refused"
        };
        for id in [&first, &second] {
            f.hidden(id, reason).await;
        }
    }
}

#[tokio::test]
async fn captain_retires_a_rejected_launch_that_created_a_projection() {
    let f = Fixture::new(json!([{"cleanupError":true}, {"launchError":true, "cleanupError":true}]))
        .await;
    let mut pending = f.start_split();
    // On the baseline there is no setup subscription. Keep checking the rejection's cleanup.
    tokio::select! {
        _ = f.running(0) => f.finish(0, "done").await,
        response = &mut pending => {
            rejected(response.unwrap().unwrap()).await;
            assert!(!f.events("worktreeSetup.cancel").is_empty(), "launch rejection left both engine projections without retirement");
            return;
        }
    }
    assert_eq!(
        rejected(pending.await.unwrap().unwrap()).await["message"],
        "fixture launch acknowledgement failed"
    );
    f.no_run();
    let launches = f.events("orchestration.launchThread");
    let first = launches[0]["payload"]["threadId"].as_str().unwrap();
    let second = launches[1]["payload"]["threadId"].as_str().unwrap();
    f.quarantined(&[first, second]);
    f.hidden(second, "worktree setup did not complete").await;
}

#[tokio::test]
async fn reuse_records_the_exact_projection_path_for_a_canonical_alias() {
    let f = Fixture::new(json!([{"projectedPath":"alias"}])).await;
    let alias = f.state.join("alias");
    let mut body = f.launch_body("existing_worktree");
    body["worktreePath"] = json!(&alias);
    let value = ok(f.post(THREADS, body)).await;
    let id = value["id"].as_str().unwrap();
    assert_eq!(
        f.events("orchestration.launchThread")[0]["record"],
        "",
        "reuse must be pending before launch"
    );
    assert_eq!(f.record(id).unwrap(), alias.to_str().unwrap());
    assert!(f.events("subscribeWorktreeSetup").is_empty());
    assert_eq!(
        ok(f.get(&format!("{THREADS}/{id}/workspace"))).await["folder"],
        json!(f.state.join("reused"))
    );
}

#[tokio::test]
async fn reuse_refuses_detached_projection_without_falling_back_to_project_root() {
    let f = Fixture::new(json!([{}])).await;
    let value = ok(f.post(THREADS, f.launch_body("existing_worktree"))).await;
    let id = value["id"].as_str().unwrap();
    f.set_path(id, Value::Null).await;
    f.hidden(id, "the isolated worktree is unavailable").await;
}

#[tokio::test]
async fn reuse_refuses_removed_directory() {
    let f = Fixture::new(json!([{}])).await;
    let value = ok(f.post(THREADS, f.launch_body("existing_worktree"))).await;
    let id = value["id"].as_str().unwrap();
    std::fs::remove_dir_all(f.state.join("reused")).unwrap();
    f.hidden(id, "the isolated worktree is unavailable").await;
}

#[tokio::test]
async fn reuse_refuses_missing_and_wrong_launch_projections_without_removing_the_checkout() {
    let f = Fixture::new(json!([
        {"missingProjection":true,"cleanupError":true},
        {"projectedPath":null,"cleanupError":true},
        {"projectedPath":"repo","cleanupError":true},
        {"projectedPath":"missing","cleanupError":true},
        {"launchError":true}
    ]))
    .await;
    for i in 0..5 {
        rejected(
            f.post(THREADS, f.launch_body("existing_worktree"))
                .send()
                .await
                .unwrap(),
        )
        .await;
        let launches = f.events("orchestration.launchThread");
        assert_eq!(launches[i]["record"], "");
        let id = launches[i]["payload"]["threadId"].as_str().unwrap();
        assert_eq!(f.record(id).unwrap(), "");
        let reason = if i == 4 {
            "engine read refused"
        } else {
            "worktree setup did not complete"
        };
        f.hidden(id, reason).await;
        assert!(
            f.state.join("reused/.git").is_file(),
            "cleanup removed a user's checkout"
        );
    }
    assert_eq!(f.events("worktreeSetup.cancel").len(), 5);
    assert_eq!(
        f.events("orchestration.dispatchCommand")
            .iter()
            .filter(|event| event["payload"]["type"] == "thread.delete")
            .count(),
        5
    );
}

#[tokio::test]
async fn create_new_worktree_waits_for_done_and_quarantines_setup_errors() {
    let f = Fixture::new(
        json!([{}, {"cleanupError":true}, {"cleanupError":true}, {"cleanupError":true}]),
    )
    .await;
    for (index, phase) in ["done", "failed", "cancelled", "close"]
        .into_iter()
        .enumerate()
    {
        let mut pending = tokio::spawn(f.post(THREADS, f.launch_body("worktree")).send());
        let id = waits_for_setup(&f, &mut pending, index).await;
        assert_eq!(f.record(&id).unwrap(), "");
        f.hidden(&id, "worktree setup did not complete").await;
        assert!(!pending.is_finished());
        f.finish(index, phase).await;
        let response = pending.await.unwrap().unwrap();
        if phase == "done" {
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.json::<Value>().await.unwrap()["id"], id);
            assert_eq!(
                f.record(&id).unwrap(),
                f.state.join("checkout-0").to_str().unwrap()
            );
        } else {
            let message = if phase == "close" {
                "worktree setup stream closed"
            } else {
                "worktree setup failed"
            };
            assert_eq!(rejected(response).await["message"], message);
            assert_eq!(f.record(&id).unwrap(), "");
            f.hidden(&id, "worktree setup did not complete").await;
            assert_eq!(
                f.events("worktreeSetup.cancel")[index - 1]["payload"]["threadId"],
                id
            );
            assert_eq!(
                f.events("orchestration.dispatchCommand")[index - 1]["payload"]["type"],
                "thread.delete"
            );
        }
    }
}

#[tokio::test]
async fn create_root_launch_needs_neither_setup_nor_an_isolation_record() {
    let f = Fixture::new(json!([{}, {}])).await;
    for body in [f.launch_body("root"), json!({})] {
        let value = ok(f.post(THREADS, body)).await;
        let id = value["id"].as_str().unwrap();
        assert_eq!(
            f.record(id).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(ok(f.get(&format!("{THREADS}/{id}"))).await["id"], id);
    }
    let launches = f.events("orchestration.launchThread");
    assert_eq!(
        launches[0]["payload"]["workspaceStrategy"],
        json!({"type":"root"})
    );
    assert_eq!(launches[1]["payload"]["projectId"], "scratch");
    assert!(f.events("subscribeWorktreeSetup").is_empty());
}
