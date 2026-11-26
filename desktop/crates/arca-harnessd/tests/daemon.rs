//! Daemon tests: strict config validation, the per-user socket location safety, an
//! end-to-end pass over a transitional TCP listener with the fake orchestrator, and an
//! end-to-end pass through the real T3 adapter against an in-process fake T3 WebSocket
//! server. Every secret is test-only. The serving transport is transitional: the daemon
//! will serve local_router on the per-user Unix socket once arca-harness-http lands
//! serve_unix, and the flows move to HarnessClient::local then.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arca_core::harness::{HarnessClient, HarnessClientError, SecretToken, StreamItem};
use arca_core::transport::Url;
use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::orchestrator::{FakeOrchestrator, OrchestratorUpdate, SourcePosition};
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::{
    Authenticator, CreateRunRequest, DEFAULT_SOCKET_PATH, HarnessError, HarnessService,
    IdempotencyKey, ProjectId, RunEventKind, RunId, RunState, RunSummary, ThreadId, UserId,
};
use arca_harnessd::config::{DaemonConfig, T3AuthKind};
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::policy::ConfigProjectPolicy;
use arca_harnessd::serve_t3_with;
use arca_t3::T3Auth;
use async_trait::async_trait;
use futures_util::StreamExt;
mod support;

use serde_json::{Value, json};

const TEST_TOKEN: &str = "e2e-caller-secret";

/// Transitional bearer authenticator for the TCP listener; deleted together with the TCP
/// serving when HarnessClient::local takes over the flows.
struct TestBearerAuth(UserId);

#[async_trait]
impl Authenticator for TestBearerAuth {
    async fn authenticate(&self, bearer_token: &str) -> Result<UserId, HarnessError> {
        if bearer_token == TEST_TOKEN {
            Ok(self.0.clone())
        } else {
            Err(HarnessError::Unauthorized)
        }
    }
}

/// Transitional TCP serving; the daemon itself will serve the Unix socket.
async fn serve_test_core(
    listener: tokio::net::TcpListener,
    core: Arc<HarnessCore>,
    authenticator: Arc<dyn Authenticator>,
) -> std::io::Result<()> {
    let service: Arc<dyn HarnessService> = core;
    axum::serve(listener, arca_harness_http::router(service, authenticator)).await
}

fn config_json(dir: &std::path::Path, overrides: Value) -> String {
    let mut base = json!({
        "databasePath": dir.join("harness.db"),
        "issuer": "https://arca.example",
        "userId": "user-1",
        "t3": Value::Null,
        "projects": [{"id": "p1", "repoPath": dir}],
    });
    let Value::Object(fields) = overrides else {
        panic!("overrides must be an object");
    };
    for (key, value) in fields {
        base[key] = value;
    }
    base.to_string()
}

/// The t3 section of a config file: defaults plus `overrides` merged in.
fn t3_section(dir: &std::path::Path, overrides: Value) -> Value {
    let mut base = json!({
        "url": "ws://127.0.0.1:4734",
        "auth": {"type": "bearer"},
        "backendInstance": "t3-1",
        "stateDir": dir.join("t3-state"),
    });
    let Value::Object(fields) = overrides else {
        panic!("overrides must be an object");
    };
    for (key, value) in fields {
        base[key] = value;
    }
    base
}

/// A project with every t3 field the adapter needs.
fn complete_project(dir: &std::path::Path) -> Value {
    json!({
        "id": "p1",
        "repoPath": dir,
        "t3ProjectId": "t3-project-1",
        "model": {"instanceId": "codex-default", "model": "gpt-6.2"},
        "runtimeMode": "approval-required",
        "testCommands": ["cargo test"],
    })
}

fn valid_config(dir: &std::path::Path) -> String {
    config_json(dir, json!({}))
}

// ---------- config validation ----------

#[test]
fn config_rejects_a_relative_socket_path() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(dir.path(), json!({ "socketPath": "relative/harness.sock" }));
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("socketPath must be an absolute path"),
        "{error}"
    );
}

#[test]
fn config_defaults_the_socket_path_to_the_home_contract_path() {
    let dir = tempfile::tempdir().unwrap();
    let config = DaemonConfig::from_json(&valid_config(dir.path())).unwrap();
    assert!(config.socket_path.is_absolute(), "{:?}", config.socket_path);
    assert!(config.socket_path.ends_with(DEFAULT_SOCKET_PATH));
    assert_eq!(config.issuer, "https://arca.example");
}

#[test]
fn config_requires_a_non_empty_issuer() {
    let dir = tempfile::tempdir().unwrap();
    let raw = json!({
        "databasePath": dir.path().join("harness.db"),
        "userId": "user-1",
        "projects": [{"id": "p1", "repoPath": dir.path()}],
    })
    .to_string();
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error.to_string().contains("missing field `issuer`"),
        "{error}"
    );

    let raw = config_json(dir.path(), json!({ "issuer": " " }));
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error.to_string().contains("issuer must not be empty"),
        "{error}"
    );
}

#[test]
fn config_rejects_relative_and_missing_repo_paths() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(
        dir.path(),
        json!({ "projects": [{"id": "p1", "repoPath": "relative/path"}] }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("absolute"), "{error}");

    let raw = config_json(
        dir.path(),
        json!({ "projects": [{"id": "p1", "repoPath": "/definitely/not/a/repo"}] }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("existing directory"), "{error}");
}

#[test]
fn config_rejects_unknown_fields() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(dir.path(), json!({ "extra": true }));
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("unknown field"), "{error}");
}

#[test]
fn config_rejects_unknown_fields_anywhere() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(dir.path(), json!({ "cursorsDir": dir.path() }));
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("unknown field"), "{error}");

    let raw = config_json(
        dir.path(),
        json!({
            "projects": [{"id": "p1", "repoPath": dir.path(), "t3Extra": true}],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("unknown field"), "{error}");
}

#[test]
fn config_null_t3_rejects_project_t3_fields() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(
        dir.path(),
        json!({
            "projects": [{
                "id": "p1",
                "repoPath": dir.path(),
                "t3ProjectId": "t3-project-1",
            }],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("t3 section is null"), "{error}");
}

#[test]
fn config_t3_requires_complete_project_fields() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({})),
            "projects": [{
                "id": "p1",
                "repoPath": dir.path(),
                "t3ProjectId": "t3-project-1",
            }],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("requires t3ProjectId, model and runtimeMode"),
        "{error}"
    );
}

#[test]
fn config_validates_the_t3_section() {
    let dir = tempfile::tempdir().unwrap();

    let raw = config_json(
        dir.path(),
        json!({ "t3": {"url": "ws://127.0.0.1:4734", "auth": {"type": "bearer"}, "backendInstance": "t3-1"} }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("missing field"), "{error}");

    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({"backendInstance": ""})),
            "projects": [complete_project(dir.path())],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("backendInstance must not be empty"),
        "{error}"
    );

    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({"stateDir": "relative/state"})),
            "projects": [complete_project(dir.path())],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("stateDir must be an absolute path"),
        "{error}"
    );

    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({"url": "not a url"})),
            "projects": [complete_project(dir.path())],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error.to_string().contains("t3.url is not a valid URL"),
        "{error}"
    );

    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({"auth": {"type": "bogus"}})),
            "projects": [complete_project(dir.path())],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("unknown variant"), "{error}");
}

#[test]
fn config_accepts_a_complete_t3_file() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({})),
            "projects": [{
                "id": "p1",
                "repoPath": dir.path(),
                "t3ProjectId": "t3-project-1",
                "model": {"instanceId": "codex-default", "model": "gpt-6.2"},
                "runtimeMode": "approval-required",
                "testCommands": ["cargo test"],
            }],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    let t3 = config.t3.as_ref().unwrap();
    assert_eq!(t3.backend_instance, "t3-1");
    assert_eq!(t3.auth.kind, T3AuthKind::Bearer);
    assert_eq!(t3.state_dir, dir.path().join("t3-state"));
    let project = &config.projects[0];
    assert_eq!(project.t3_project_id.as_deref(), Some("t3-project-1"));
    assert_eq!(project.test_commands, vec!["cargo test".to_owned()]);
}

#[test]
fn config_accepts_a_valid_file() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(
        dir.path(),
        json!({ "socketPath": dir.path().join("Harness/harness.sock") }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    assert_eq!(config.socket_path, dir.path().join("Harness/harness.sock"));
    assert_eq!(config.user_id, "user-1");
    assert!(config.t3.is_none());
}

// ---------- local caller authentication ----------

// ---------- end to end over a loopback socket ----------

#[tokio::test]
async fn daemon_serves_the_harness_api_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let db_path: PathBuf = dir.path().join("harness.db");
    let raw = config_json(dir.path(), json!({}));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let policy = Arc::new(ConfigProjectPolicy::new(
        UserId("user-1".into()),
        config.projects.clone(),
    ));
    let core = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        policy,
    )
    .await
    .unwrap();
    // The same delivery-worker startup the daemon performs after open.
    core.spawn_delivery_worker();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve_test_core(
        listener,
        core.clone(),
        Arc::new(TestBearerAuth(UserId("user-1".into()))),
    ));

    let client = HarnessClient::new(
        Url::parse(&format!("http://{address}")).unwrap(),
        SecretToken::new(TEST_TOKEN),
    )
    .unwrap();

    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "fix the daemon".into(),
            idempotency_key: IdempotencyKey("key-1".into()),
        })
        .await
        .unwrap();
    let run_id = created.run_id.clone();
    assert_eq!(created.state, RunState::Accepted);
    assert_eq!(created.thread_id, None);

    // Intake only enqueues; the delivery worker dispatches to the orchestrator and
    // moves the run to `queued`.
    let queued = wait_for_state(&client, &run_id, RunState::Queued).await;
    assert_eq!(queued.thread_id, Some(ThreadId("thread-1".into())));

    let list = client.list_runs().await.unwrap();
    assert_eq!(list.runs.len(), 1);
    assert_eq!(list.runs[0].run.run_id, run_id);
    assert_eq!(list.runs[0].run.state, RunState::Queued);
    assert_eq!(list.runs[0].title.as_deref(), Some("fix the daemon"));

    let rejected = HarnessClient::new(
        Url::parse(&format!("http://{address}")).unwrap(),
        SecretToken::new("wrong-token"),
    )
    .unwrap();
    assert!(matches!(
        rejected
            .create_run(CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "x".into(),
                idempotency_key: IdempotencyKey("key-2".into()),
            })
            .await,
        Err(HarnessClientError::Unauthorized)
    ));

    assert!(matches!(
        client
            .create_run(CreateRunRequest {
                project_id: ProjectId("ghost".into()),
                text: "x".into(),
                idempotency_key: IdempotencyKey("key-3".into()),
            })
            .await,
        Err(HarnessClientError::Forbidden)
    ));

    let stream_client = client.clone();
    let stream_run_id = run_id.clone();
    let thread_id = queued.thread_id.unwrap();
    let position = |sequence: u64| SourcePosition {
        backend_instance: "fake".into(),
        thread_id: thread_id.clone(),
        sequence,
    };
    let stream = tokio::spawn(async move {
        let mut stream = stream_client.events(stream_run_id, None);
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item.expect("event stream failed"));
        }
        items
    });

    core.apply_update(&run_id, position(1), OrchestratorUpdate::Started)
        .await
        .unwrap();
    core.apply_update(
        &run_id,
        position(2),
        OrchestratorUpdate::AgentMessage {
            text: "working".into(),
        },
    )
    .await
    .unwrap();
    core.apply_update(&run_id, position(3), OrchestratorUpdate::Completed)
        .await
        .unwrap();
    let watermark = core.source_watermark(&run_id).await.unwrap();
    assert_eq!(watermark, Some(position(3)));

    let items = tokio::time::timeout(Duration::from_secs(10), stream)
        .await
        .expect("the event stream did not end")
        .unwrap();
    let sequences: Vec<u64> = items
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(event) => Some(event.sequence),
            StreamItem::Snapshot { .. } => None,
        })
        .collect();
    assert_eq!(sequences, vec![1, 2, 3, 4, 5]);
    let states: Vec<(RunState, RunState)> = items
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(event) => match event.kind {
                RunEventKind::StateChanged { from, to } => Some((from, to)),
                _ => None,
            },
            StreamItem::Snapshot { .. } => None,
        })
        .collect();
    assert_eq!(
        states,
        vec![
            (RunState::Accepted, RunState::Queued),
            (RunState::Queued, RunState::Running),
            (RunState::Running, RunState::Succeeded),
        ]
    );

    let summary = client.get_run(&run_id).await.unwrap();
    assert_eq!(summary.state, RunState::Succeeded);

    // A cursor newer than the run is past the retained history: the stream recovers
    // through one snapshot of the terminal run and then ends.
    let snapshots = collect_stream_items(client.clone(), run_id.clone(), Some(999)).await;
    assert_eq!(snapshots.len(), 1);
    match &snapshots[0] {
        StreamItem::Snapshot { run, events } => {
            assert_eq!(run.state, RunState::Succeeded);
            assert_eq!(run.last_event_sequence, 5);
            assert_eq!(events.len(), 5);
        }
        StreamItem::Event(_) => panic!("expected a snapshot item"),
    }

    // Resuming at the terminal tip has nothing left to deliver: the stream ends on the
    // final `end` event without replaying anything.
    let tip = collect_stream_items(client, run_id, Some(5)).await;
    assert!(tip.is_empty());

    server.abort();
}

/// Polls the run until it reaches `target`; proves background delivery without any manual
/// delivery call in the test.
async fn wait_for_state(client: &HarnessClient, run_id: &RunId, target: RunState) -> RunSummary {
    let mut last = None;
    for _ in 0..100 {
        let run = client.get_run(run_id).await.unwrap();
        if run.state == target {
            return run;
        }
        last = Some(run.state);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the run did not reach {target:?} through the delivery worker; last state was {last:?}");
}

/// Collects every item of one events stream; the stream ends only on the final `end`
/// event of the server.
async fn collect_stream_items(
    client: HarnessClient,
    run_id: RunId,
    last_event_id: Option<u64>,
) -> Vec<StreamItem> {
    let mut stream = client.events(run_id, last_event_id);
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item.expect("event stream failed"));
    }
    items
}

// ---------- project policy ----------

#[test]
fn policy_authorizes_only_the_configured_user_and_projects() {
    let dir = tempfile::tempdir().unwrap();
    let config = DaemonConfig::from_json(&valid_config(dir.path())).unwrap();
    let policy = ConfigProjectPolicy::new(UserId("user-1".into()), config.projects.clone());
    let authorized = policy
        .authorize(&UserId("user-1".into()), &ProjectId("p1".into()))
        .unwrap();
    assert_eq!(authorized.repo_path, dir.path());
    assert_eq!(authorized.base_ref, None);
    assert!(matches!(
        policy.authorize(&UserId("user-1".into()), &ProjectId("ghost".into())),
        Err(HarnessError::Forbidden)
    ));
    assert!(matches!(
        policy.authorize(&UserId("other".into()), &ProjectId("p1".into())),
        Err(HarnessError::Forbidden)
    ));
}

// ---------- end to end through the real T3 adapter over the Unix socket ----------

/// Minimal HTTP/1.1 client for the local Unix socket: one request per connection, closed
/// by the server through `Connection: close`. Replaced by HarnessClient::local when the
/// client lands.
async fn unix_request(socket: &std::path::Path, request: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::UnixStream::connect(socket).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8(buf).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status: u16 = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    (status, body.to_owned())
}

fn unix_get(path: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: arca\r\nConnection: close\r\n\r\n")
}

fn unix_post(path: &str, body: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: arca\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

async fn wait_for_socket(socket: &std::path::Path) {
    for _ in 0..200 {
        if tokio::net::UnixStream::connect(socket).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the daemon socket did not appear");
}

/// Drives one run from intake to `succeeded` through serve_t3_with: the real adapter, the
/// delivery worker, the follow loop, the per-user Unix socket and the local identity.
/// The T3 side is the in-process fake server; no real T3 installation is contacted.
#[tokio::test]
async fn daemon_delivers_a_run_through_the_real_t3_adapter() {
    let dir = tempfile::tempdir().unwrap();
    let fake = support::start_fake_server().await;
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": socket_path,
            "t3": {
                "url": fake.url.clone(),
                "auth": {"type": "bearer"},
                "backendInstance": "t3-daemon-test",
                "stateDir": dir.path().join("t3-state"),
            },
            "projects": [complete_project(dir.path())],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let server = tokio::spawn(serve_t3_with(
        config,
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
    ));

    let responder = tokio::spawn(async move {
        let connection = fake.next_connection().await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.launchThread");
        connection
            .send_exit(
                request["id"].as_str().unwrap(),
                support::launch_result("thread-t3-1"),
            )
            .await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.subscribeThread");
        let request_id = request["id"].as_str().unwrap().to_owned();
        connection
            .send_chunk(
                &request_id,
                vec![
                    support::stream_event(1, "run.updated", json!({"status": "running"})),
                    support::stream_event(
                        2,
                        "message.updated",
                        json!({"id": "m1", "role": "assistant", "text": "working", "streaming": false}),
                    ),
                    support::stream_event(3, "run.updated", json!({"status": "completed"})),
                ],
            )
            .await;
    });

    wait_for_socket(&socket_path).await;

    let (status, body) = unix_request(&socket_path, &unix_get("/v3/identity")).await;
    assert_eq!(status, 200);
    let identity: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(identity["issuer"], "https://arca.example");
    assert_eq!(identity["userId"], "user-1");

    let (status, body) = unix_request(
        &socket_path,
        &unix_post(
            "/v3/runs",
            &json!({
                "projectId": "p1",
                "text": "fix the daemon",
                "idempotencyKey": "key-t3-1"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, 201);
    let created: Value = serde_json::from_str(&body).unwrap();
    let run_id = created["runId"].as_str().unwrap().to_owned();
    assert_eq!(created["state"], "accepted");

    let mut run = None;
    for _ in 0..100 {
        let (status, body) =
            unix_request(&socket_path, &unix_get(&format!("/v3/runs/{run_id}"))).await;
        assert_eq!(status, 200);
        let summary: Value = serde_json::from_str(&body).unwrap();
        if summary["state"] == "succeeded" {
            run = Some(summary);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let run = run.expect("the run did not reach succeeded through the T3 adapter");
    assert_eq!(run["threadId"], "thread-t3-1");

    let (status, body) = unix_request(&socket_path, &unix_get("/v3/runs")).await;
    assert_eq!(status, 200);
    let list: Value = serde_json::from_str(&body).unwrap();
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["run"]["state"], "succeeded");
    assert_eq!(runs[0]["title"], "fix the daemon");

    responder.abort();
    server.abort();
}
