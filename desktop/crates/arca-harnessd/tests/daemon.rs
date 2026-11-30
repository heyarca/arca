//! Daemon tests: strict config validation, the per-user socket location safety, an
//! end-to-end pass through the per-user Unix socket with the fake orchestrator, the
//! loopback TCP endpoint of docs/architecture/v3 sharing one router and admission gate
//! with the socket, its caller-secret authentication, its startup and shutdown
//! behavior, and an end-to-end pass through the real T3 adapter against an in-process
//! fake T3 WebSocket server. Every secret is test-only.

use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arca_core::harness::{HarnessClient, HarnessClientError, SecretToken, StreamItem};
use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::orchestrator::{FakeOrchestrator, OrchestratorUpdate, SourcePosition};
use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{
    ApprovalAction, ApprovalDecision, ApprovalId, ApprovalRespondRequest, ApprovalState,
    CreateRunRequest, DEFAULT_SOCKET_PATH, EventsPage, HarnessError, HarnessService,
    IdempotencyKey, PostMessageRequest, ProjectId, RunEvent, RunEventKind, RunId, RunState,
    RunSummary, ServiceIdentity, ThreadId, UserId,
};
use arca_harnessd::Error;
use arca_harnessd::config::{DaemonConfig, T3AuthKind};
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::policy::ConfigProjectPolicy;
use arca_harnessd::server::{AdmissionGate, spawn_delivery_worker, stop_delivery};
use arca_harnessd::{CallerAuthenticator, CallerSecret, TcpEndpoint};
use arca_harnessd::{
    DatabaseLock, WORKER_DEADLINE, prepare_socket_path, serve_core, serve_t3_with,
};
use arca_t3::T3Auth;
use futures_util::StreamExt;
mod support;

use url::Url;

use serde_json::{Value, json};

fn local_client(socket_path: &std::path::Path) -> HarnessClient {
    HarnessClient::local(
        socket_path.to_path_buf(),
        ServiceIdentity {
            issuer: "https://arca.example".into(),
            user_id: UserId("user-1".into()),
        },
    )
    .unwrap()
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
        "baseRef": "main",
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

    let raw = config_json(
        dir.path(),
        json!({
            "projects": [{"id": "p1", "repoPath": dir.path(), "baseRef": "main"}],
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
            .contains("requires t3ProjectId, model, runtimeMode and baseRef"),
        "{error}"
    );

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
                "baseRef": " ",
            }],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error.to_string().contains("baseRef must not be empty"),
        "{error}"
    );

    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({})),
            "projects": [{
                "id": "p1",
                "repoPath": dir.path(),
                "t3ProjectId": "t3-project-1",
                "model": {"instanceId": "codex-default", "model": "gpt-6.2"},
                "runtimeMode": "auto",
                "baseRef": "main",
            }],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("runtimeMode must be approval-required"),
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
fn config_validates_the_t3_secret_file() {
    let dir = tempfile::tempdir().unwrap();
    let secret_file = dir.path().canonicalize().unwrap().join("t3-token");

    let write_secret = |mode: u32| {
        std::fs::write(&secret_file, b"token").unwrap();
        std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(mode)).unwrap();
    };

    // Missing file.
    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({"auth": {"type": "bearer", "secretFile": secret_file}})),
            "projects": [complete_project(dir.path())],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error.to_string().contains("cannot read the t3 secret file"),
        "{error}"
    );

    // Wider mode.
    write_secret(0o644);
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("must have mode 600"), "{error}");

    // Valid file accepted, and a symlinked secret file refused.
    write_secret(0o600);
    DaemonConfig::from_json(&raw).unwrap();
    std::fs::remove_file(&secret_file).unwrap();
    let elsewhere = dir.path().join("elsewhere-token");
    std::fs::write(&elsewhere, b"token").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &secret_file).unwrap();
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("is a symlink"), "{error}");

    // Relative path refused.
    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({"auth": {"type": "bearer", "secretFile": "relative/token"}})),
            "projects": [complete_project(dir.path())],
        }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error.to_string().contains("is a symlink")
            || error.to_string().contains("not a regular file")
            || error.to_string().contains("cannot read"),
        "{error}"
    );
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
                "baseRef": "main",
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
    assert_eq!(project.base_ref.as_deref(), Some("main"));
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
    assert_eq!(config.worker_deadline_ms, 10_000);
    assert_eq!(config.user_id, "user-1");
    assert!(config.t3.is_none());

    let raw = config_json(dir.path(), json!({ "workerDeadlineMs": 600 }));
    let config = DaemonConfig::from_json(&raw).unwrap();
    assert_eq!(config.worker_deadline_ms, 600);

    let raw = config_json(dir.path(), json!({ "workerDeadlineMs": 0 }));
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("workerDeadlineMs must be greater than zero"),
        "{error}"
    );
}

// ---------- tcp endpoint config ----------

#[test]
fn config_defaults_and_gates_the_tcp_endpoint() {
    let dir = tempfile::tempdir().unwrap();
    // Absent or null disables the endpoint, and the socket config stays untouched.
    let config = DaemonConfig::from_json(&valid_config(dir.path())).unwrap();
    assert!(config.tcp.is_none());
    assert!(config.auth.is_none());
    let raw = config_json(
        dir.path(),
        json!({ "tcp": Value::Null, "auth": Value::Null }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    assert!(config.tcp.is_none());
    assert!(config.auth.is_none());

    // The listen default is the architecture port, and loopback addresses are accepted.
    let raw = config_json(dir.path(), json!({ "tcp": {} }));
    let config = DaemonConfig::from_json(&raw).unwrap();
    assert_eq!(
        config.tcp.as_ref().unwrap().listen.to_string(),
        "127.0.0.1:4733"
    );
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": dir.path().join("Harness/harness.sock"),
            "tcp": {"listen": "[::1]:4733"},
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    assert_eq!(
        config.tcp.as_ref().unwrap().listen.to_string(),
        "[::1]:4733"
    );
    assert_eq!(config.socket_path, dir.path().join("Harness/harness.sock"));

    // Anything that is not loopback is refused, naming the address.
    for listen in ["10.0.0.8:4733", "0.0.0.0:4733", "[fe80::1]:4733"] {
        let raw = config_json(dir.path(), json!({ "tcp": {"listen": listen} }));
        let error = DaemonConfig::from_json(&raw).unwrap_err();
        assert!(
            error.to_string().contains(&format!(
                "refusing to serve on non-loopback address {listen}"
            )),
            "{error}"
        );
    }

    // Unknown fields inside the section are rejected.
    let raw = config_json(
        dir.path(),
        json!({ "tcp": {"listen": "127.0.0.1:0", "port": 1} }),
    );
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("unknown field"), "{error}");
}

#[test]
fn load_caller_secret_requires_32_trimmed_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("caller-secret");
    std::fs::write(&path, b"short-secret").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let error = arca_harnessd::load_caller_secret(Some(&path), "user-1").unwrap_err();
    assert!(error.to_string().contains("at least 32 bytes"), "{error}");

    // Padding is trimmed before the length is measured.
    std::fs::write(&path, b"  tcp-caller-secret-0123456789abcdef\n").unwrap();
    arca_harnessd::load_caller_secret(Some(&path), "user-1").unwrap();
}

#[test]
fn config_validates_the_caller_secret_file() {
    let dir = tempfile::tempdir().unwrap();
    let secret_file = dir.path().canonicalize().unwrap().join("caller-secret");

    let write_secret = |mode: u32| {
        std::fs::write(&secret_file, b"secret").unwrap();
        std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let raw = config_json(
        dir.path(),
        json!({ "auth": {"callerSecretFile": secret_file} }),
    );

    // Missing file.
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("cannot read the caller secret file"),
        "{error}"
    );

    // Wider mode.
    write_secret(0o644);
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("must have mode 600"), "{error}");

    // Valid file accepted, and a symlinked secret file refused.
    write_secret(0o600);
    DaemonConfig::from_json(&raw).unwrap();
    std::fs::remove_file(&secret_file).unwrap();
    let elsewhere = dir.path().join("elsewhere-secret");
    std::fs::write(&elsewhere, b"secret").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &secret_file).unwrap();
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("is a symlink"), "{error}");
}

// ---------- local caller authentication ----------

// ---------- end to end over a loopback socket ----------

#[tokio::test]
async fn daemon_serves_the_harness_api_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let db_path: PathBuf = dir.path().join("harness.db");
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": dir.path().canonicalize().unwrap().join("Harness").join("harness.sock"),
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    // Production order: the socket check and the database lock precede the core open.
    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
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
    let socket_path = config.socket_path.clone();
    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(10),
    ));

    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);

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

    // A client provisioned for another account refuses the service before any API call.
    let other_account = HarnessClient::local(
        socket_path.clone(),
        ServiceIdentity {
            issuer: "https://other.example".into(),
            user_id: UserId("user-1".into()),
        },
    )
    .unwrap();
    assert!(matches!(
        other_account
            .create_run(CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "x".into(),
                idempotency_key: IdempotencyKey("key-2".into()),
            })
            .await,
        Err(HarnessClientError::IdentityMismatch)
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
    core.apply_update(
        &run_id,
        position(3),
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await
    .unwrap();
    let watermark = core.source_watermark(&run_id).await.unwrap();
    assert_eq!(watermark, Some(position(3)));

    let items = tokio::time::timeout(Duration::from_secs(10), stream)
        .await
        .expect("the event stream did not end")
        .unwrap();

    // A subscribe without a cursor starts with a snapshot of the current history; merge
    // its events with the ones delivered live afterwards.
    let mut sequences: Vec<u64> = Vec::new();
    let mut states: Vec<(RunState, RunState)> = Vec::new();
    for item in &items {
        let events: &[RunEvent] = match item {
            StreamItem::Event(event) => std::slice::from_ref(event),
            StreamItem::Snapshot { events, .. } => events,
        };
        for event in events {
            if !sequences.contains(&event.sequence) {
                sequences.push(event.sequence);
            }
            if let RunEventKind::StateChanged { from, to } = &event.kind {
                states.push((*from, *to));
            }
        }
    }
    assert_eq!(sequences, vec![1, 2, 3, 4, 5]);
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

    // Graceful shutdown: the signal stops accepting, the ordered stop drains and joins
    // the worker while the lock is held, and only then the lock guard drops.
    shutdown_tx.send(()).unwrap();
    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(result.is_ok());
    assert_eq!(core.deliver_pending().await.unwrap(), 0);
    DatabaseLock::acquire(&database_path).unwrap();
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
    let mut detail = String::new();
    let items = collect_stream_items(client.clone(), run_id.clone(), None).await;
    for item in items {
        if let StreamItem::Event(event) = item {
            detail.push_str(&format!("\n  {}: {:?}", event.sequence, event.kind));
        }
    }
    panic!(
        "the run did not reach {target:?} through the delivery worker; last state was {last:?}; events:{detail}"
    );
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

// ---------- loopback tcp endpoint ----------

/// A 0600 caller secret file inside `dir`; tests must never read or create a Keychain
/// item, so every tcp config carries this file.
fn caller_secret_file(dir: &std::path::Path) -> PathBuf {
    let path = dir.canonicalize().unwrap().join("caller-secret");
    std::fs::write(&path, b"tcp-caller-secret-0123456789abcdef").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    path
}

fn tcp_config(dir: &std::path::Path, socket_path: &std::path::Path, listen: &str) -> String {
    config_json(
        dir,
        json!({
            "socketPath": socket_path,
            "tcp": {"listen": listen},
            "auth": {"callerSecretFile": caller_secret_file(dir)},
        }),
    )
}

/// Binds a free loopback port for the daemon's tcp endpoint.
async fn free_tcp_listener() -> (tokio::net::TcpListener, SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

async fn wait_for_tcp(address: SocketAddr) {
    for _ in 0..200 {
        if tokio::net::TcpStream::connect(address).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the tcp endpoint did not accept connections");
}

/// The plain HTTP client of the tcp tests; bounded so a wedged daemon fails the test
/// instead of hanging it.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

fn tcp_client(address: SocketAddr, secret: &str) -> HarnessClient {
    HarnessClient::new(
        Url::parse(&format!("http://{address}")).unwrap(),
        SecretToken::new(secret),
    )
    .unwrap()
}

/// Serves one core on the socket and a fresh tcp listener with the test caller secret.
/// Returns the tcp address, the tcp client, the socket client, the core, the shutdown
/// sender, the database path, the socket path, and the serving task.
async fn serve_on_both(
    dir: &std::path::Path,
) -> (
    SocketAddr,
    HarnessClient,
    HarnessClient,
    Arc<HarnessCore>,
    tokio::sync::oneshot::Sender<()>,
    std::path::PathBuf,
    std::path::PathBuf,
    tokio::task::JoinHandle<Result<(), Error>>,
) {
    let socket_path = dir
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let raw = tcp_config(dir, &socket_path, "127.0.0.1:0");
    let config = DaemonConfig::from_json(&raw).unwrap();
    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let policy = Arc::new(ConfigProjectPolicy::new(
        UserId("user-1".into()),
        config.projects.clone(),
    ));
    let core = HarnessCore::open(
        &config.database_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        policy,
    )
    .await
    .unwrap();
    let (endpoint, tcp_address) = reserved_endpoint().await;
    let secret = "tcp-caller-secret-0123456789abcdef";
    let database_path = config.database_path.clone();
    let socket_path = config.socket_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        vec![endpoint],
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(10),
    ));
    wait_for_socket(&socket_path).await;
    wait_for_tcp(tcp_address).await;
    let tcp = tcp_client(tcp_address, secret);
    let local = local_client(&socket_path);
    (
        tcp_address,
        tcp,
        local,
        core,
        shutdown_tx,
        database_path,
        socket_path,
        server,
    )
}

#[tokio::test]
async fn the_tcp_endpoint_and_the_socket_share_one_router() {
    let dir = tempfile::tempdir().unwrap();
    let (_tcp_address, tcp, local, _core, shutdown_tx, database_path, _socket_path, server) =
        serve_on_both(dir.path()).await;

    // A run created over the tcp endpoint becomes visible over the socket.
    let created = tcp
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "from tcp".into(),
            idempotency_key: IdempotencyKey("tcp-1".into()),
        })
        .await
        .unwrap();
    let run_id = created.run_id.clone();
    assert_eq!(created.state, RunState::Accepted);
    let queued = wait_for_state(&tcp, &run_id, RunState::Queued).await;
    let seen_over_socket = local.get_run(&run_id).await.unwrap();
    assert_eq!(seen_over_socket.state, RunState::Queued);
    assert_eq!(seen_over_socket.thread_id, queued.thread_id);

    // The other way around: a run created over the socket is visible over tcp.
    let created_over_socket = local
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "from socket".into(),
            idempotency_key: IdempotencyKey("socket-1".into()),
        })
        .await
        .unwrap();
    let seen_over_tcp = tcp.get_run(&created_over_socket.run_id).await.unwrap();
    assert_eq!(seen_over_tcp.state, RunState::Accepted);

    shutdown_tx.send(()).unwrap();
    support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
        .await
        .unwrap()
        .unwrap();
    DatabaseLock::acquire(&database_path).unwrap();
}

#[tokio::test]
async fn the_tcp_endpoint_requires_the_caller_secret_on_every_request() {
    let dir = tempfile::tempdir().unwrap();
    let (tcp_address, _tcp, local, _core, shutdown_tx, _database_path, _socket_path, server) =
        serve_on_both(dir.path()).await;
    let base = format!("http://{tcp_address}");
    let plain = http_client();

    // A missing header is refused before anything else happens.
    let response = plain
        .get(format!("{base}/v3/identity"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["code"], "unauthorized");
    assert_eq!(body["message"], "missing Authorization header");

    // A wrong token is refused with the same error body.
    let response = plain
        .get(format!("{base}/v3/identity"))
        .header(reqwest::header::AUTHORIZATION, "Bearer wrong-token")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["code"], "unauthorized");
    assert_eq!(body["message"], "authentication required");

    // A non bearer scheme is refused with the same error body.
    let response = plain
        .get(format!("{base}/v3/identity"))
        .header(reqwest::header::AUTHORIZATION, "Basic dXNlcg==")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    let body: Value = response.json().await.unwrap();
    assert_eq!(
        body["message"],
        "Authorization header must be a Bearer token"
    );

    // The right token reaches the identity of the served account.
    let response = plain
        .get(format!("{base}/v3/identity"))
        .header(
            reqwest::header::AUTHORIZATION,
            "Bearer tcp-caller-secret-0123456789abcdef",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["issuer"], "https://arca.example");
    assert_eq!(body["userId"], "user-1");

    // A mutation with a wrong token never reaches the core: nothing appears over the
    // socket.
    let create = json!({
        "projectId": "p1",
        "text": "must not be accepted",
        "idempotencyKey": "tcp-refused-1",
    });
    let response = plain
        .post(format!("{base}/v3/runs"))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::AUTHORIZATION, "Bearer wrong-token")
        .body(create.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    let list = local.list_runs().await.unwrap();
    assert!(list.runs.is_empty(), "{:?}", list.runs);

    shutdown_tx.send(()).unwrap();
    support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn the_identity_challenge_proves_the_server_before_any_bearer() {
    let dir = tempfile::tempdir().unwrap();
    let (tcp_address, _tcp, local, _core, shutdown_tx, _database_path, _socket_path, server) =
        serve_on_both(dir.path()).await;
    let base = format!("http://{tcp_address}");
    let plain = http_client();

    // An unauthenticated proof request returns only the proof, never identity details.
    let nonce = "5bd6a85c95e25d7268374e7a9dcaa15e";
    let response = plain
        .get(format!("{base}/v3/identity?challenge={nonce}"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: Value = response.json().await.unwrap();
    assert!(body.get("issuer").is_none(), "{body}");
    assert!(body.get("userId").is_none(), "{body}");
    let proof = body["proof"].as_str().expect("a proof string");
    assert_eq!(proof.len(), 64, "{proof}");
    assert!(
        arca_harnessd::verify_server_proof("tcp-caller-secret-0123456789abcdef", nonce, proof),
        "the proof does not verify against the caller secret"
    );
    assert!(
        !arca_harnessd::verify_server_proof("another-secret", nonce, proof),
        "the proof verifies under a different secret"
    );

    // A different challenge yields a different proof.
    let other_nonce = "0123456789abcdef0123456789abcdef";
    let response = plain
        .get(format!("{base}/v3/identity?challenge={other_nonce}"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: Value = response.json().await.unwrap();
    let other_proof = body["proof"].as_str().expect("a proof string");
    assert_ne!(proof, other_proof);
    assert!(arca_harnessd::verify_server_proof(
        "tcp-caller-secret-0123456789abcdef",
        other_nonce,
        other_proof
    ));

    // Nonces that are not 16 to 64 bytes of hex or base64url are refused.
    for bad in [
        "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff001122",
        "0011223344556677",
        "not a challenge at all",
        "",
    ] {
        let response = plain
            .get(format!("{base}/v3/identity?challenge={bad}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::BAD_REQUEST,
            "challenge {bad:?} was accepted"
        );
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "badRequest", "{body}");
    }

    // A proof challenge never authenticates anything else.
    let create = json!({
        "projectId": "p1",
        "text": "the challenge must not authenticate this",
        "idempotencyKey": "proof-not-auth-1",
    });
    let response = plain
        .post(format!("{base}/v3/runs?challenge={nonce}"))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(create.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    let list = local.list_runs().await.unwrap();
    assert!(list.runs.is_empty(), "{:?}", list.runs);

    shutdown_tx.send(()).unwrap();
    server.await.unwrap().unwrap();
}

/// One held loopback endpoint and its address. While the daemon holds the port before
/// serving, connections to it must be refused, not accepted into a backlog.
async fn reserved_endpoint() -> (TcpEndpoint, SocketAddr) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = socket.local_addr().unwrap();
    let secret = "tcp-caller-secret-0123456789abcdef";
    (
        TcpEndpoint {
            socket,
            authenticator: Arc::new(CallerAuthenticator::new(
                UserId("user-1".into()),
                CallerSecret::new(secret.into()),
            )),
            secret: CallerSecret::new(secret.into()),
        },
        address,
    )
}

#[tokio::test]
async fn a_reserved_tcp_endpoint_refuses_connections_until_it_serves() {
    let (endpoint, address) = reserved_endpoint().await;
    assert!(
        tokio::net::TcpStream::connect(address).await.is_err(),
        "the held port accepted a connection before serve_core listened"
    );

    // Serving the endpoint opens it for HTTP.
    let dir = tempfile::tempdir().unwrap();
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let raw = tcp_config(dir.path(), &socket_path, "127.0.0.1:0");
    let config = DaemonConfig::from_json(&raw).unwrap();
    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let policy = Arc::new(ConfigProjectPolicy::new(
        UserId("user-1".into()),
        config.projects.clone(),
    ));
    let core = HarnessCore::open(
        &config.database_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        policy,
    )
    .await
    .unwrap();
    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core,
        None,
        vec![endpoint],
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(10),
    ));
    wait_for_tcp(address).await;
    shutdown_tx.send(()).unwrap();
    server.await.unwrap().unwrap();
    DatabaseLock::acquire(&database_path).unwrap();
}

#[tokio::test]
async fn the_tcp_endpoint_holds_the_other_loopback_family() {
    let dir = tempfile::tempdir().unwrap();
    let fake = support::start_fake_server().await;
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    // Reserve a free v4 port for the configured family; the daemon must hold the other
    // loopback family on the same port so neither can be squatted.
    let mut chosen = None;
    for _ in 0..30 {
        let reservation = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = reservation.local_addr().unwrap().port();
        drop(reservation);
        let raw = config_json(
            dir.path(),
            json!({
                "socketPath": socket_path,
                "tcp": {"listen": format!("127.0.0.1:{port}")},
                "auth": {"callerSecretFile": caller_secret_file(dir.path())},
                "t3": t3_section(dir.path(), json!({"url": fake.url.clone()})),
                "projects": [complete_project(&repo)],
            }),
        );
        let config = DaemonConfig::from_json(&raw).unwrap();
        let server = tokio::spawn(serve_t3_with(
            config,
            T3Auth::Bearer("fake-t3-token".into()),
            Arc::new(DisabledExecutor),
            Box::pin(std::future::pending()),
            WORKER_DEADLINE,
        ));
        let mut bound = false;
        for _ in 0..40 {
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                bound = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        if bound {
            chosen = Some((server, port));
            break;
        }
        server.abort();
        let _ = server.await;
    }
    let (server, port) = chosen.expect("the daemon never started on a free port");
    wait_for_socket(&socket_path).await;

    let squat = tokio::net::TcpListener::bind(("::1", port)).await;
    assert!(
        squat.is_err(),
        "the IPv6 loopback port was free while the daemon served: {:?}",
        squat
    );

    server.abort();
}

#[tokio::test]
async fn a_taken_other_family_port_stops_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let hold = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
    let hold_port = hold.local_addr().unwrap().port();
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": socket_path,
            "tcp": {"listen": format!("127.0.0.1:{hold_port}")},
            "auth": {"callerSecretFile": caller_secret_file(dir.path())},
            "t3": t3_section(dir.path(), json!({"url": "ws://127.0.0.1:1"})),
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let refused = serve_t3_with(
        config,
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(std::future::pending()),
        WORKER_DEADLINE,
    )
    .await;
    let error = refused.unwrap_err();
    assert!(
        error.to_string().contains(&format!("[::1]:{hold_port}")),
        "{error}"
    );
    assert!(!db_path.exists(), "the database file was opened");
    drop(hold);
}

#[tokio::test]
async fn every_tcp_route_refuses_a_missing_or_wrong_bearer() {
    let dir = tempfile::tempdir().unwrap();
    let (tcp_address, _tcp, local, _core, shutdown_tx, _database_path, _socket_path, server) =
        serve_on_both(dir.path()).await;
    let base = format!("http://{tcp_address}");
    let client = http_client();

    let create = json!({
        "projectId": "p1",
        "text": "must not be accepted",
        "idempotencyKey": "table-1",
    });
    let message = json!({
        "text": "must not be accepted",
        "idempotencyKey": "table-2",
    });
    let stop = json!({"idempotencyKey": "table-3"});
    let respond = json!({"decision": "approve"});
    let routes: Vec<(reqwest::Method, String, Option<String>)> = vec![
        (reqwest::Method::GET, format!("{base}/v3/identity"), None),
        (
            reqwest::Method::GET,
            format!("{base}/v3/connectors/status"),
            None,
        ),
        (
            reqwest::Method::POST,
            format!("{base}/v3/connectors/sync"),
            Some(json!({"kind":"recordings"}).to_string()),
        ),
        (
            reqwest::Method::POST,
            format!("{base}/v3/runs"),
            Some(create.to_string()),
        ),
        (reqwest::Method::GET, format!("{base}/v3/runs/run-x"), None),
        (
            reqwest::Method::GET,
            format!("{base}/v3/runs/run-x/events"),
            None,
        ),
        (
            reqwest::Method::POST,
            format!("{base}/v3/runs/run-x/messages"),
            Some(message.to_string()),
        ),
        (
            reqwest::Method::POST,
            format!("{base}/v3/runs/run-x/stop"),
            Some(stop.to_string()),
        ),
        (
            reqwest::Method::POST,
            format!("{base}/v3/approvals/appr-x/respond"),
            Some(respond.to_string()),
        ),
        (reqwest::Method::GET, format!("{base}/v3/nope"), None),
    ];

    for (method, url, body) in &routes {
        for (label, token) in [
            ("no token", None),
            ("wrong token", Some("wrong-token".to_owned())),
        ] {
            let mut request = client.request(method.clone(), url);
            if let Some(token) = &token {
                request = request.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
            }
            if let Some(body) = body {
                request = request
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(body.clone());
            }
            let response = request.send().await.unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::UNAUTHORIZED,
                "{method} {url} with {label}"
            );
            let body: Value = response.json().await.unwrap();
            assert_eq!(body["code"], "unauthorized", "{method} {url} with {label}");
        }
    }

    // Nothing reached the core: the socket sees no runs.
    let list = local.list_runs().await.unwrap();
    assert!(list.runs.is_empty(), "{:?}", list.runs);

    shutdown_tx.send(()).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_held_tcp_port_stops_the_start_before_the_database_opens() {
    let dir = tempfile::tempdir().unwrap();
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let (held, held_address) = free_tcp_listener().await;
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": socket_path,
            "tcp": {"listen": held_address.to_string()},
            "auth": {"callerSecretFile": caller_secret_file(dir.path())},
            "t3": t3_section(dir.path(), json!({"url": "ws://127.0.0.1:1"})),
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let refused = serve_t3_with(
        config,
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(std::future::pending()),
        WORKER_DEADLINE,
    )
    .await;
    let error = refused.unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("cannot bind the tcp endpoint on {held_address}")),
        "{error}"
    );
    // Nothing was opened on the database before the bind succeeded.
    assert!(!db_path.exists(), "the database file was opened");
    assert!(
        !dir.path()
            .canonicalize()
            .unwrap()
            .join("harness.db.lock")
            .exists(),
        "the database lock file was created"
    );
    drop(held);
}

#[tokio::test]
async fn shutdown_stops_accepting_on_both_listeners_before_the_ordered_stop() {
    let dir = tempfile::tempdir().unwrap();
    let (tcp_address, tcp, _local, _core, shutdown_tx, database_path, socket_path, server) =
        serve_on_both(dir.path()).await;

    // Both listeners accept before the signal: a creation over tcp succeeds.
    let created = tcp
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "before shutdown".into(),
            idempotency_key: IdempotencyKey("tcp-shutdown-1".into()),
        })
        .await
        .unwrap();
    assert_eq!(created.state, RunState::Accepted);

    shutdown_tx.send(()).unwrap();
    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(result.is_ok());

    // TEMP-DIAGNOSTIC: what does the refused connect actually return?
    for attempt in 0..5 {
        match tokio::net::TcpStream::connect(tcp_address).await {
            Ok(stream) => {
                let local = stream
                    .local_addr()
                    .map(|a| a.to_string())
                    .unwrap_or_default();
                println!("TEMP-DIAG connect {attempt}: ok from {local}");
            }
            Err(error) => println!("TEMP-DIAG connect {attempt}: {error}"),
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let port_text = tcp_address.port().to_string();
    let lsof = std::process::Command::new("lsof")
        .args([
            "-iTCP:".to_owned() + &port_text,
            "-P".to_owned(),
            "-n".to_owned(),
        ])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).to_string())
        .unwrap_or_default();
    println!("TEMP-DIAG lsof after serve:\n{lsof}");
    assert!(
        tokio::net::TcpStream::connect(tcp_address).await.is_err(),
        "the tcp listener still accepts after shutdown"
    );
    assert!(
        tokio::net::UnixStream::connect(&socket_path).await.is_err(),
        "the socket still accepts after shutdown"
    );
    // The lock was released only after the drain, the worker join and the follower
    // check finished, which happened after the listeners stopped accepting.
    DatabaseLock::acquire(&database_path).unwrap();
}

// ---------- project policy ----------

#[test]
fn policy_authorizes_only_the_configured_user_and_projects() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let base_commit = init_repo(&repo);
    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({})),
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    let policy = ConfigProjectPolicy::new(UserId("user-1".into()), config.projects.clone());
    let authorized = policy
        .authorize(&UserId("user-1".into()), &ProjectId("p1".into()))
        .unwrap();
    assert_eq!(authorized.repo_path, repo);
    assert_eq!(authorized.base_ref.as_deref(), Some(base_commit.as_str()));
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

/// Waits for the daemon's Unix socket to appear before the first client call.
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
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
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
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_t3_with(
        config,
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(10),
    ));

    let worktree = repo.join(".worktrees").join("run-1");
    let responder = tokio::spawn(async move {
        let connection = fake.next_connection().await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.launchThread");
        let launch_message_id = request["payload"]["initialMessage"]["messageId"]
            .as_str()
            .expect("the launch pins its intake message id")
            .to_owned();
        connection
            .send_exit(
                request["id"].as_str().unwrap(),
                support::launch_result("thread-t3-1", &worktree),
            )
            .await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.subscribeThread");
        let request_id = request["id"].as_str().unwrap().to_owned();
        connection
            .send_chunk(
                &request_id,
                vec![
                    support::stream_event(
                        1,
                        "run.updated",
                        json!({
                            "status": "running",
                            "userMessageId": launch_message_id,
                        }),
                    ),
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
    let client = local_client(&socket_path);

    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "fix the daemon".into(),
            idempotency_key: IdempotencyKey("key-t3-1".into()),
        })
        .await
        .unwrap();
    let run_id = created.run_id.clone();
    assert_eq!(created.state, RunState::Accepted);

    // The delivery worker dispatches through the real adapter, the follow loop applies
    // the fake server's thread events, and the run ends `succeeded`.
    let run = wait_for_state(&client, &run_id, RunState::Succeeded).await;
    assert_eq!(run.thread_id, Some(ThreadId("thread-t3-1".into())));

    let list = client.list_runs().await.unwrap();
    assert_eq!(list.runs.len(), 1);
    assert_eq!(list.runs[0].run.state, RunState::Succeeded);
    assert_eq!(list.runs[0].title.as_deref(), Some("fix the daemon"));

    responder.abort();
    shutdown_tx.send(()).unwrap();
    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(result.is_ok());
}

// ---------- base ref pinning ----------

/// `git -C <repo> ...` output helper; the fixture commits carry the owner's identity.
fn git_in(repo: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("-c")
        .arg("user.name=Junho Yeo")
        .arg("-c")
        .arg("user.email=i@junho.io")
        .arg("-c")
        .arg("commit.gpgsign=false")
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn init_repo(path: &std::path::Path) -> String {
    std::fs::create_dir_all(path).unwrap();
    git_in(path, &["init", "-b", "main"]);
    git_in(path, &["commit", "--allow-empty", "-m", "fixture base"]);
    git_in(path, &["rev-parse", "main"])
}

#[test]
fn policy_pins_the_resolved_commit_of_the_base_ref() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let first_commit = init_repo(&repo);

    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({})),
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    let policy = ConfigProjectPolicy::new(UserId("user-1".into()), config.projects.clone());

    // The branch name resolves to the commit it names right now.
    let authorized = policy
        .authorize(&UserId("user-1".into()), &ProjectId("p1".into()))
        .unwrap();
    assert_eq!(authorized.base_ref.as_deref(), Some(first_commit.as_str()));

    // A moved branch pins the new commit at the next intake, never the old one.
    git_in(&repo, &["commit", "--allow-empty", "-m", "fixture moved"]);
    let second_commit = git_in(&repo, &["rev-parse", "main"]);
    assert_ne!(second_commit, first_commit);
    let authorized = policy
        .authorize(&UserId("user-1".into()), &ProjectId("p1".into()))
        .unwrap();
    assert_eq!(authorized.base_ref.as_deref(), Some(second_commit.as_str()));
}

#[test]
fn policy_refuses_an_unresolvable_base_ref() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    let raw = config_json(
        dir.path(),
        json!({
            "t3": t3_section(dir.path(), json!({})),
            "projects": [complete_project(&repo)],
        }),
    );
    let mut config = DaemonConfig::from_json(&raw).unwrap();
    config.projects[0].base_ref = Some("no-such-ref".into());
    let policy = ConfigProjectPolicy::new(UserId("user-1".into()), config.projects.clone());
    let error = policy
        .authorize(&UserId("user-1".into()), &ProjectId("p1".into()))
        .unwrap_err();
    assert!(
        error.to_string().contains("does not resolve to a commit"),
        "{error}"
    );

    // A repoPath that is not a repository cannot resolve anything.
    let elsewhere = tempfile::tempdir().unwrap();
    let raw = config_json(
        elsewhere.path(),
        json!({
            "t3": t3_section(elsewhere.path(), json!({})),
            "projects": [complete_project(elsewhere.path())],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();
    let policy = ConfigProjectPolicy::new(UserId("user-1".into()), config.projects.clone());
    let error = policy
        .authorize(&UserId("user-1".into()), &ProjectId("p1".into()))
        .unwrap_err();
    assert!(error.to_string().contains("does not resolve"), "{error}");
}

/// Reopens the database after a daemon stopped in-process: the old follower tasks can
/// hold SQLite busy for a moment after the serving future returned, so the open retries
/// briefly on `database is locked`.
async fn reopen_core(
    db_path: &std::path::Path,
    repo: &std::path::Path,
    clock: Arc<dyn arca_harness::clock::Clock>,
) -> Arc<HarnessCore> {
    let mut opened = None;
    for _ in 0..50 {
        match HarnessCore::open(
            db_path,
            Arc::new(FakeOrchestrator::new()),
            Arc::new(DisabledExecutor),
            clock.clone(),
            Arc::new(ConfigProjectPolicy::new(
                UserId("user-1".into()),
                DaemonConfig::from_json(&config_json(repo, json!({})))
                    .unwrap()
                    .projects
                    .clone(),
            )),
        )
        .await
        {
            Ok(core) => {
                opened = Some(core);
                break;
            }
            Err(error) => {
                eprintln!("REOPEN: {error}");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    opened.expect("the database never stopped being locked")
}

// ---------- duplicate start ----------

/// A second daemon against the same config refuses while the first serves, and it must
/// refuse before it opens and recovers the database: the seeded `running` run would be
/// reconciled by any recovery pass, and the database digest must not change.
#[tokio::test]
async fn a_second_daemon_refuses_while_the_first_serves() {
    let dir = tempfile::tempdir().unwrap();
    let fake = support::start_fake_server().await;
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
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
            "projects": [complete_project(&repo)],
        }),
    );

    // Seed a run in `running` so a recovery pass would leave a visible trace.
    let seed_config = DaemonConfig::from_json(&raw).unwrap();
    let seed_core = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            seed_config.projects.clone(),
        )),
    )
    .await
    .unwrap();
    let (seeded, _) = seed_core
        .create_run(
            &UserId("user-1".into()),
            CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "already running".into(),
                idempotency_key: IdempotencyKey("seed-1".into()),
            },
        )
        .await
        .unwrap();
    seed_core.deliver_pending().await.unwrap();
    seed_core
        .apply_update(
            &seeded.run_id,
            SourcePosition {
                backend_instance: "seed".into(),
                thread_id: ThreadId("thread-1".into()),
                sequence: 1,
            },
            OrchestratorUpdate::Started,
        )
        .await
        .unwrap();
    drop(seed_core);

    let first = tokio::spawn(serve_t3_with(
        DaemonConfig::from_json(&raw).unwrap(),
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(std::future::pending()),
        WORKER_DEADLINE,
    ));
    wait_for_socket(&socket_path).await;
    let digest_before = database_digest(&db_path);

    let second = serve_t3_with(
        DaemonConfig::from_json(&raw).unwrap(),
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(std::future::pending()),
        WORKER_DEADLINE,
    )
    .await;
    let error = second.unwrap_err();
    assert!(
        error.to_string().contains("another harness is serving"),
        "{error}"
    );
    assert_eq!(database_digest(&db_path), digest_before);

    first.abort();
}

/// The database digest covers the SQLite file and its WAL sidecars.
fn database_digest(db_path: &std::path::Path) -> [u8; 32] {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    for suffix in ["", "-wal", "-shm"] {
        let mut path = db_path.as_os_str().to_owned();
        path.push(suffix);
        hasher.update(path.as_os_str().to_str().unwrap_or("").as_bytes());
        match std::fs::read(&path) {
            Ok(bytes) => hasher.update(bytes),
            Err(_) => hasher.update([0u8; 8]),
        }
    }
    hasher.finalize().into()
}
/// The lock is the authoritative single-writer guard: with the lock held by another
/// process and no live socket, the daemon refuses before it opens the database.
#[tokio::test]
async fn a_daemon_refuses_when_another_process_holds_the_database_lock() {
    let dir = tempfile::tempdir().unwrap();
    let fake = support::start_fake_server().await;
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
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
    let held = DatabaseLock::acquire(&config.database_path).unwrap();
    let digest_before = database_digest(&db_path);

    let refused = serve_t3_with(
        DaemonConfig::from_json(&raw).unwrap(),
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(std::future::pending()),
        WORKER_DEADLINE,
    )
    .await;
    let error = refused.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("another harness holds the database lock"),
        "{error}"
    );
    assert_eq!(database_digest(&db_path), digest_before);
    drop(held);

    // With the lock released the daemon starts and serves the socket. Under a loaded
    // test runner the release can land a moment late, so the start is retried briefly.
    let mut server = None;
    for _ in 0..30 {
        let task = tokio::spawn(serve_t3_with(
            DaemonConfig::from_json(&raw).unwrap(),
            T3Auth::Bearer("fake-t3-token".into()),
            Arc::new(DisabledExecutor),
            Box::pin(std::future::pending()),
            WORKER_DEADLINE,
        ));
        let mut bound = false;
        for _ in 0..40 {
            if tokio::net::UnixStream::connect(&socket_path).await.is_ok() {
                bound = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        if bound {
            server = Some(task);
            break;
        }
        task.abort();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let server = server.expect("the daemon never started after the lock was released");
    server.abort();
}

// ---------- ordered shutdown ----------

/// The daemon's shutdown drains the outbox and joins the delivery worker while the
/// database lock is still held by the caller; nothing touches the database afterwards.
#[tokio::test]
async fn shutdown_drains_the_outbox_and_joins_the_worker() {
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
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();

    let (created, _) = core
        .create_run(
            &UserId("user-1".into()),
            CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "pending dispatch".into(),
                idempotency_key: IdempotencyKey("shutdown-1".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(created.state, RunState::Accepted);

    let worker = spawn_delivery_worker(core.clone());
    let mut delivered = None;
    for _ in 0..100 {
        let run = core
            .get_run(&UserId("user-1".into()), &created.run_id)
            .await
            .unwrap();
        if run.state == RunState::Queued {
            delivered = Some(run);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(delivered.unwrap().state, RunState::Queued);

    // Shutdown while the lock is held: the worker is joined before the call returns.
    stop_delivery(&core, None, worker, None, Duration::from_millis(500))
        .await
        .unwrap();

    // The outbox is fully drained: another pass has nothing to deliver.
    assert_eq!(core.deliver_pending().await.unwrap(), 0);
    drop(database_lock);
}

/// A shutdown signal that races an in-flight delivery: the ordered stop drains the
/// outbox (the run reaches `queued`), joins the worker, and releases the lock only
/// afterwards.
#[tokio::test]
async fn shutdown_drains_an_in_flight_delivery_before_releasing_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let db_path: PathBuf = dir.path().join("harness.db");
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let raw = config_json(dir.path(), json!({ "socketPath": socket_path }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let database_path = config.database_path.clone();
    // Production order: the socket check and the database lock precede the core open.
    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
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

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(10),
    ));
    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);

    // Commit the intake and fire the shutdown while the delivery worker is handling it.
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "in flight".into(),
            idempotency_key: IdempotencyKey("shutdown-2".into()),
        })
        .await
        .unwrap();
    assert_eq!(created.state, RunState::Accepted);
    shutdown_tx.send(()).unwrap();

    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(result.is_ok());

    // The ordered stop drained the in-flight delivery before the lock guard dropped.
    // The socket is closed now, so the state is read through the core handle.
    let run = core
        .get_run(&UserId("user-1".into()), &created.run_id)
        .await
        .unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert_eq!(run.thread_id, Some(ThreadId("thread-1".into())));
    assert_eq!(core.deliver_pending().await.unwrap(), 0);
    let mut reacquired = None;
    for _ in 0..40 {
        match DatabaseLock::acquire(&database_path) {
            Ok(lock) => {
                reacquired = Some(lock);
                break;
            }
            Err(error) => {
                eprintln!("REACQUIRE: {error}");
                let holders = std::process::Command::new("lsof")
                    .arg(database_path.with_extension("lock"))
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                    .unwrap_or_default();
                eprintln!("HOLDERS: {holders}");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    assert!(reacquired.is_some(), "the lock was never released");
}

// ---------- shutdown races an in-flight dispatch ----------

/// Shared setup of the two shutdown-races-dispatch tests: the daemon runs against the
/// fake T3 server, the launch RPC reaches the fake, and the test holds the reply back
/// until it releases the gate.
struct GatedDispatch {
    server: tokio::task::JoinHandle<Result<(), arca_harnessd::Error>>,
    shutdown_tx: tokio::sync::oneshot::Sender<()>,
    created: RunSummary,
    release_tx: tokio::sync::oneshot::Sender<()>,
    responder: tokio::task::JoinHandle<()>,
}

async fn gated_dispatch(
    dir: &tempfile::TempDir,
    deadline: Duration,
) -> (std::path::PathBuf, GatedDispatch) {
    let fake = support::start_fake_server().await;
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let worktree = repo.join(".worktrees").join("run-1");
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
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let (request_arrived_tx, request_arrived_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let responder = tokio::spawn(async move {
        let connection = fake.next_connection().await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.launchThread");
        let launch_message_id = request["payload"]["initialMessage"]["messageId"]
            .as_str()
            .unwrap_or(&format!(
                "{}-message",
                arca_harness::orchestrator::command_id("dispatch", &["user-1", "gated-1"])
            ))
            .to_owned();
        request_arrived_tx.send(()).unwrap();
        release_rx.await.ok();
        connection
            .send_exit(
                request["id"].as_str().unwrap(),
                support::launch_result("thread-t3-1", &worktree),
            )
            .await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.subscribeThread");
        let request_id = request["id"].as_str().unwrap().to_owned();
        connection
            .send_chunk(
                &request_id,
                vec![
                    support::stream_event(
                        1,
                        "run.updated",
                        json!({"id": "run-t3-1", "status": "running", "userMessageId": launch_message_id}),
                    ),
                    support::stream_event(3, "run.updated", json!({"status": "completed"})),
                ],
            )
            .await;
    });
    let server = tokio::spawn(serve_t3_with(
        config,
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        deadline,
    ));
    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "shut down mid dispatch".into(),
            idempotency_key: IdempotencyKey("gated-1".into()),
        })
        .await
        .unwrap();
    assert_eq!(created.state, RunState::Accepted);
    support::wait_for_signal(
        request_arrived_rx,
        support::SIGNAL_BOUND,
        "the stuck launch request to arrive at the fake",
    )
    .await
    .unwrap();
    (
        db_path,
        GatedDispatch {
            server,
            shutdown_tx,
            created,
            release_tx,
            responder,
        },
    )
}

/// A clean shutdown while the dispatch RPC is in flight: releasing the gate lets the
/// receipt transaction finish, and the run is `queued` before the lock is released.
#[tokio::test]
async fn shutdown_commits_an_in_flight_dispatch_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let (db_path, gated) = gated_dispatch(&dir, Duration::from_secs(10)).await;
    gated.shutdown_tx.send(()).unwrap();
    gated.release_tx.send(()).unwrap();

    let result = support::wait_for_signal(
        gated.server,
        support::SIGNAL_BOUND,
        "the serving task to finish",
    )
    .await
    .unwrap();
    assert!(result.is_ok());

    // The receipt committed before the lock was released: reopen the database (its lock
    // is free) and read the run through the reopened core.
    let reopened = reopen_core(&db_path, dir.path(), Arc::new(SystemClock)).await;
    let run = reopened
        .get_run(&UserId("user-1".into()), &gated.created.run_id)
        .await
        .unwrap();
    eprintln!("REOPENED-STATE: {:?}", run.state);
    // The property under test: the receipt transaction committed before the lock was
    // released. The receipt is the mapping of the pinned thread (accept_dispatch writes
    // the thread id and the queued state in one transaction), so the mapped thread
    // proves it. The daemon exited while the run was queued and the follow loop's
    // terminal update only finishes the run after the watermark, so the reopened core's
    // restart rule (a run queued or running at restart holds for reconciliation) has
    // typically marked it NeedsReconciliation; that rule is by design. Only the
    // pre-restart accepted state would mean the receipt never committed.
    assert_eq!(run.thread_id, Some(ThreadId("thread-t3-1".into())));
    assert_ne!(run.state, RunState::Accepted);
    DatabaseLock::acquire(&db_path.with_extension("db.lock")).ok();
    gated.responder.abort();
}

/// A dispatch RPC stuck past the shutdown deadline: the daemon gives up within the
/// deadline, releases the lock, and the claim stays recoverable - reopening the database
/// re-dispatches the same stable command id and the receipt commits.
#[tokio::test]
async fn shutdown_past_the_deadline_leaves_a_recoverable_claim() {
    let dir = tempfile::tempdir().unwrap();
    let fake = support::start_fake_server().await;
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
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
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let (request_arrived_tx, request_arrived_rx) = tokio::sync::oneshot::channel();
    let responder = tokio::spawn(async move {
        let connection = fake.next_connection().await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.launchThread");
        request_arrived_tx.send(()).unwrap();
        // Stuck: the launch reply never arrives.
        std::future::pending::<()>().await;
    });
    let deadline = Duration::from_millis(300);
    let server = tokio::spawn(serve_t3_with(
        config,
        T3Auth::Bearer("fake-t3-token".into()),
        Arc::new(DisabledExecutor),
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        deadline,
    ));
    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "stuck dispatch".into(),
            idempotency_key: IdempotencyKey("stuck-1".into()),
        })
        .await
        .unwrap();
    support::wait_for_signal(
        request_arrived_rx,
        support::SIGNAL_BOUND,
        "the stuck launch request to arrive at the fake",
    )
    .await
    .unwrap();
    shutdown_tx.send(()).unwrap();

    let started = std::time::Instant::now();
    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    // The library caller receives the typed deadline error and must exit the process
    // without releasing the database lock.
    assert!(matches!(result, Err(Error::ShutdownDeadlineExceeded)));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "shutdown waited longer than the deadline: {:?}",
        started.elapsed()
    );

    // The claim is recoverable: reopening the database (the lock is free) runs recovery.
    // The abandoned claim's one minute lease is already past on a clock two minutes
    // ahead, so recovery re-dispatches the accepted run with the same stable command id
    // and the receipt commits.
    let reopened = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(arca_harness::clock::TestClock::new(
            time::OffsetDateTime::now_utc() + time::Duration::minutes(2),
        )),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            DaemonConfig::from_json(&config_json(dir.path(), json!({})))
                .unwrap()
                .projects
                .clone(),
        )),
    )
    .await
    .unwrap();
    // Recovery leaves accepted intents to the delivery worker; the pass with the lease
    // lapsed claims and re-dispatches with the same stable command id.
    let delivered = reopened.deliver_pending().await.unwrap();
    assert_eq!(delivered, 1, "the claim was not recovered by re-dispatch");
    let run = reopened
        .get_run(&UserId("user-1".into()), &created.run_id)
        .await
        .unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert_eq!(run.thread_id, Some(ThreadId("thread-1".into())));
    responder.abort();
}
// ---------- admission gate at shutdown ----------

/// A policy whose authorization blocks until the test releases it, holding an admitted
/// mutation in flight.
struct GatedPolicy {
    repo: std::path::PathBuf,
    permit_rx: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl ProjectPolicy for GatedPolicy {
    fn authorize(
        &self,
        _user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        // A synchronous wait is deliberate: the paused mutation must stay in flight
        // while the runtime keeps running. The cap is longer than every shutdown
        // deadline in the tests, so a permit that never arrives cannot wedge the
        // runtime's own drop; a dropped sender does not release the policy.
        let waited = std::time::Instant::now();
        while waited.elapsed() < std::time::Duration::from_secs(1) {
            if self.permit_rx.lock().unwrap().try_recv().is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(AuthorizedProject {
            id: project.clone(),
            repo_path: self.repo.clone(),
            base_ref: None,
        })
    }
}

/// A create_run paused inside policy authorization when the shutdown fires is waited
/// for: it commits while the lock is held, the serving future returns Ok, and the lock
/// is released only afterwards.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_waits_for_a_create_paused_in_policy_authorization() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let raw = config_json(dir.path(), json!({ "socketPath": socket_path }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let (permit_tx, permit_rx) = std::sync::mpsc::channel();
    let core = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(GatedPolicy {
            repo: repo.clone(),
            permit_rx: std::sync::Mutex::new(permit_rx),
        }),
    )
    .await
    .unwrap();

    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(5),
    ));

    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let paused_client = client.clone();

    let client_call = tokio::spawn(async move {
        paused_client
            .create_run(CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "paused in authorize".into(),
                idempotency_key: IdempotencyKey("gate-1".into()),
            })
            .await
    });

    // The mutation is admitted and parked inside authorize before the shutdown fires.
    // std pacing keeps the runtime's timer wheel out of the test's critical path.
    std::thread::sleep(Duration::from_millis(300));
    shutdown_tx.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !server.is_finished(),
        "serve returned while a mutation was in flight"
    );

    permit_tx.send(()).unwrap();
    // The client's HTTP response may be lost when the listener drops mid-shutdown;
    // the commit itself is guaranteed by the ordered stop.
    let _ = client_call.await;
    let serve_result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(serve_result.is_ok());
    DatabaseLock::acquire(&database_path).unwrap();

    // The committed run is visible after the lock was released, and the drained outbox
    // delivered it to the orchestrator: the reopened run is held for reconciliation
    // because it was queued at restart.
    let reopened = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            DaemonConfig::from_json(&config_json(dir.path(), json!({})))
                .unwrap()
                .projects
                .clone(),
        )),
    )
    .await
    .unwrap();
    let run = reopened
        .list_runs(&UserId("user-1".into()))
        .await
        .unwrap()
        .runs
        .into_iter()
        .next()
        .expect("the committed run is missing");
    assert_eq!(run.run.state, RunState::NeedsReconciliation);
    assert_eq!(run.run.thread_id, Some(ThreadId("thread-1".into())));
}

/// A policy that is never released drives the fail-closed path with the lock still
/// held, and a mutation arriving after the gate closed is refused with Unavailable.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_fail_closed_when_the_gate_stays_shut() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let raw = config_json(dir.path(), json!({ "socketPath": socket_path }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    // The sender is held for the whole test: the policy is never released.
    let (permit_tx, permit_rx) = std::sync::mpsc::channel();
    let core = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(GatedPolicy {
            repo: repo.clone(),
            permit_rx: std::sync::Mutex::new(permit_rx),
        }),
    )
    .await
    .unwrap();

    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();

    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_millis(400),
    ));

    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let paused_client = client.clone();
    let client_call = tokio::spawn(async move {
        paused_client
            .create_run(CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "paused forever".into(),
                idempotency_key: IdempotencyKey("gate-2".into()),
            })
            .await
    });
    std::thread::sleep(Duration::from_millis(300));

    // A mutation arriving after the gate closed is refused with Unavailable.
    let probe_gate = AdmissionGate::new(core.clone());
    probe_gate.close();
    let refused = probe_gate
        .create_run(
            &UserId("user-1".into()),
            CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "arrives late".into(),
                idempotency_key: IdempotencyKey("gate-3".into()),
            },
        )
        .await;
    assert!(matches!(refused, Err(HarnessError::Unavailable(_))));

    // The admitted mutation never completes: the deadline expires with the lock
    // still held.
    shutdown_tx.send(()).unwrap();
    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(matches!(result, Err(Error::ShutdownDeadlineExceeded)));
    assert!(DatabaseLock::acquire(&database_path).is_err());
    client_call.abort();
    drop(permit_tx);
}

/// An executor that parks each execution until the test releases it and reports the
/// moment a detached task reached the external action.
struct PausedExecutor {
    entered: std::sync::mpsc::Sender<()>,
    release: Arc<tokio::sync::watch::Sender<bool>>,
}

#[async_trait::async_trait]
impl arca_harness::executor::ActionExecutor for PausedExecutor {
    async fn execute(
        &self,
        _execution: &arca_harness::executor::ApprovedExecution,
    ) -> Result<(), arca_harness::executor::ExecuteError> {
        let _ = self.entered.send(());
        let mut release = self.release.subscribe();
        while !*release.borrow_and_update() {
            if release.changed().await.is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// Builds a core with a pending approval for one dispatched run and returns the run and
/// approval ids. The approval exists only because the orchestrator reported
/// `ApprovalNeeded`; the daemon side of the flow is exercised through the real socket.
async fn core_with_pending_approval(
    db_path: &std::path::Path,
    repo: &std::path::Path,
    executor: Arc<dyn arca_harness::executor::ActionExecutor>,
) -> (Arc<HarnessCore>, RunId, ApprovalId) {
    let core = HarnessCore::open(
        db_path,
        Arc::new(FakeOrchestrator::new()),
        executor,
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            DaemonConfig::from_json(&config_json(repo.parent().unwrap(), json!({})))
                .unwrap()
                .projects
                .clone(),
        )),
    )
    .await
    .unwrap();
    let user = UserId("user-1".into());
    let (summary, _) = core
        .create_run(
            &user,
            CreateRunRequest {
                project_id: ProjectId("p1".into()),
                text: "approval needed".into(),
                idempotency_key: IdempotencyKey("approval-1".into()),
            },
        )
        .await
        .unwrap();
    core.deliver_pending().await.unwrap();
    let run = core.get_run(&user, &summary.run_id).await.unwrap();
    let thread_id = run.thread_id.expect("the dispatched run has a thread");
    let source = |sequence: u64| SourcePosition {
        backend_instance: "t3-daemon-test".into(),
        thread_id: thread_id.clone(),
        sequence,
    };
    core.apply_update(&summary.run_id, source(1), OrchestratorUpdate::Started)
        .await
        .unwrap();
    core.apply_update(
        &summary.run_id,
        source(2),
        OrchestratorUpdate::ApprovalNeeded {
            action: ApprovalAction::GitPush {
                remote: "origin".into(),
                branch: "feature/synthetic".into(),
                commit: "0123456789abcdef0123456789abcdef01234567".into(),
            },
        },
    )
    .await
    .unwrap();
    let page = core
        .events_after(&user, &summary.run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    for event in events {
        if let RunEventKind::ApprovalRequested { approval } = event.kind {
            return (core, summary.run_id, approval.approval_id);
        }
    }
    panic!("no approval was requested");
}

/// An approval whose task was detached by a client disconnect still owns a database
/// write: shutdown waits for its final commit before the lock is released.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_waits_for_a_detached_approval_task_before_releasing_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let raw = config_json(dir.path(), json!({ "socketPath": socket_path }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, _release_rx) = tokio::sync::watch::channel(false);
    let release = Arc::new(release_tx);
    let executor = Arc::new(PausedExecutor {
        entered: entered_tx,
        release: release.clone(),
    });
    let (core, run_id, approval_id) = core_with_pending_approval(&db_path, &repo, executor).await;

    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_secs(5),
    ));

    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let approving = client.clone();
    let approval_for_call = approval_id.clone();
    let call = tokio::spawn(async move {
        approving
            .respond_approval(
                &approval_for_call,
                ApprovalRespondRequest {
                    decision: ApprovalDecision::Approve,
                    idempotency_key: IdempotencyKey("resolve-1".into()),
                },
            )
            .await
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the detached approval task never reached the executor");

    // The client disconnects mid-call; the detached task keeps ownership of the write.
    call.abort();
    std::thread::sleep(Duration::from_millis(150));

    shutdown_tx.send(()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    // The task is still parked: the lock must not be released while it survives.
    assert!(
        DatabaseLock::acquire(&database_path).is_err(),
        "the lock was released while a detached approval task was still parked"
    );

    release.send_replace(true);
    let serve_result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(serve_result.is_ok());
    DatabaseLock::acquire(&database_path).unwrap();

    // The resolution committed before the lock was released: the reopened core shows the
    // succeeded approval, and the run that was running at restart is held for
    // reconciliation.
    let reopened = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            DaemonConfig::from_json(&config_json(dir.path(), json!({})))
                .unwrap()
                .projects
                .clone(),
        )),
    )
    .await
    .unwrap();
    let page = reopened
        .events_after(&UserId("user-1".into()), &run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    assert!(
        events.iter().any(|event| matches!(
            event.kind,
            RunEventKind::ApprovalResolved {
                state: ApprovalState::Succeeded,
                ..
            }
        )),
        "the approval resolution was not committed before the lock was released"
    );
    let run = reopened
        .get_run(&UserId("user-1".into()), &run_id)
        .await
        .unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
}

/// A detached approval task that never finishes holds the lock past the deadline: the
/// shutdown fails closed instead of releasing the write to the next owner.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_fail_closed_when_a_detached_approval_task_survives_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let raw = config_json(dir.path(), json!({ "socketPath": socket_path }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, _release_rx) = tokio::sync::watch::channel(false);
    let executor = Arc::new(PausedExecutor {
        entered: entered_tx,
        release: Arc::new(release_tx),
    });
    let (core, _run_id, approval_id) = core_with_pending_approval(&db_path, &repo, executor).await;

    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_millis(400),
    ));

    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let approving = client.clone();
    let approval_for_call = approval_id.clone();
    let call = tokio::spawn(async move {
        approving
            .respond_approval(
                &approval_for_call,
                ApprovalRespondRequest {
                    decision: ApprovalDecision::Approve,
                    idempotency_key: IdempotencyKey("resolve-2".into()),
                },
            )
            .await
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the detached approval task never reached the executor");
    call.abort();

    shutdown_tx.send(()).unwrap();
    let serve_result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(matches!(serve_result, Err(Error::ShutdownDeadlineExceeded)));
    assert!(DatabaseLock::acquire(&database_path).is_err());
}
// ---------- the real binary in a subprocess ----------

/// The real binary against a stuck T3 RPC with a short configured deadline: it exits
/// non-zero while the database lock is held, and a second start afterwards re-dispatches
/// the same stable command id.
#[tokio::test]
async fn the_binary_exits_non_zero_past_the_deadline_and_the_claim_redispatches() {
    let dir = tempfile::tempdir().unwrap();
    let fake = std::sync::Arc::new(support::start_fake_server().await);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let worktree = repo.join(".worktrees").join("run-1");
    let secret_file = dir.path().canonicalize().unwrap().join("t3-token");
    std::fs::write(&secret_file, b"fake-t3-token").unwrap();
    std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let stuck_url = fake.url.clone();
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": socket_path,
            "workerDeadlineMs": 600,
            "t3": {
                "url": stuck_url.clone(),
                "auth": {"type": "bearer", "secretFile": secret_file},
                "backendInstance": "t3-daemon-test",
                "stateDir": dir.path().join("t3-state"),
            },
            "projects": [complete_project(&repo)],
        }),
    );
    let config_path = dir.path().join("harnessd.json");
    std::fs::write(&config_path, &raw).unwrap();

    let command_ids: Arc<std::sync::Mutex<Vec<String>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let (request_arrived_tx, request_arrived_rx) = tokio::sync::oneshot::channel();
    let stuck_ids = Arc::clone(&command_ids);
    let fake_for_stuck = Arc::clone(&fake);
    let stuck_responder = tokio::spawn(async move {
        let stuck = fake_for_stuck.next_connection().await;
        let request = stuck.next_request().await;
        assert_eq!(request["tag"], "orchestration.launchThread");
        stuck_ids
            .lock()
            .unwrap()
            .push(request["payload"]["commandId"].as_str().unwrap().to_owned());
        request_arrived_tx.send(()).unwrap();
        // Stuck: the launch reply never arrives for this process.
        std::future::pending::<()>().await;
    });

    // The child reads the T3 secret from the real Keychain (same item as production).
    // This read is normally a silent same-binary access; the wait loop below kills the
    // child if a security agent ever blocks it in a spawned process.
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
        .arg("--config")
        .arg(&config_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    // Wait up to 60 s for an accepting socket connection or an early exit; on expiry
    // kill the child and fail with its captured stderr.
    let mut serving = false;
    let mut early_status = None;
    let ready_until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < ready_until {
        if tokio::net::UnixStream::connect(&socket_path).await.is_ok() {
            serving = true;
            break;
        }
        if let Some(observed) = child.try_wait().unwrap() {
            early_status = Some(observed);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Read the child's stderr only after it is dead: the pipe read blocks while the
    // child is alive.
    let read_stderr = |child: &mut std::process::Child| {
        let mut stderr = String::new();
        if let Some(mut stderr_pipe) = child.stderr.take() {
            use std::io::Read;
            let _ = stderr_pipe.read_to_string(&mut stderr);
        }
        stderr
    };
    if early_status.is_none() && !serving {
        let _ = child.kill();
        let _ = child.wait();
        let stderr = read_stderr(&mut child);
        panic!("the daemon neither served nor exited within 60s: {stderr}");
    }
    if let Some(status) = early_status {
        let stderr = read_stderr(&mut child);
        assert!(status.success(), "daemon failed to start: {stderr}");
    }
    assert!(serving, "the daemon exited successfully without serving");

    let client = local_client(&socket_path);
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "binary deadline".into(),
            idempotency_key: IdempotencyKey("binary-1".into()),
        })
        .await
        .unwrap();
    assert_eq!(created.state, RunState::Accepted);
    support::wait_for_signal(
        request_arrived_rx,
        support::SIGNAL_BOUND,
        "the stuck launch request to arrive at the fake",
    )
    .await
    .unwrap();

    // While the daemon runs, it holds the database lock.
    let probe = DatabaseLock::acquire(&db_path);
    assert!(probe.is_err());
    drop(probe);

    // SIGTERM starts the shutdown: the stop deadline (600 ms) passes on the stuck RPC,
    // and the daemon exits non-zero without releasing the database lock.
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    let mut status = None;
    for _ in 0..200 {
        match child.try_wait().unwrap() {
            Some(observed) => {
                status = Some(observed);
                break;
            }
            None => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    let status = status.expect("the binary did not exit after the deadline");
    assert!(!status.success(), "{status}");

    // The lock is released only once the process is gone.
    DatabaseLock::acquire(&db_path).unwrap();

    // A second start re-dispatches the same stable command id: reopen in-process with a
    // real adapter on a clock past the one minute claim lease.
    let recovered_ids = Arc::clone(&command_ids);
    let recovered_responder = tokio::spawn(async move {
        // The failed adapter opens queued dead connections; skip until the live one
        // names the launch.
        let mut skips = 0;
        let connection = loop {
            let candidate = fake.next_connection().await;
            eprintln!("RECOVERED-CONN: waiting on a queued connection");
            if let Some(request) = candidate
                .next_request_within(Duration::from_millis(300))
                .await
            {
                eprintln!("RECOVERED-REQ: {}", request["tag"]);
                if request["tag"] == "orchestration.launchThread" {
                    break (candidate, request);
                }
            } else {
                skips += 1;
                eprintln!("RECOVERED-SKIP: {skips}");
            }
        };
        let (connection, request) = connection;
        recovered_ids
            .lock()
            .unwrap()
            .push(request["payload"]["commandId"].as_str().unwrap().to_owned());
        connection
            .send_exit(
                request["id"].as_str().unwrap(),
                support::launch_result("thread-recovered", &worktree),
            )
            .await;
        if let Some(request) = connection
            .next_request_within(Duration::from_millis(300))
            .await
            && request["tag"] == "orchestration.subscribeThread"
        {
            let request_id = request["id"].as_str().unwrap().to_owned();
            connection
                .send_chunk(
                    &request_id,
                    vec![
                        support::stream_event(1, "run.updated", json!({"status": "running"})),
                        support::stream_event(3, "run.updated", json!({"status": "completed"})),
                    ],
                )
                .await;
        }
    });

    // A launchd restart retries the same way; the previous process's ledger lock can
    // release a moment late on macOS.
    let mut pair = None;
    for _ in 0..60 {
        let adapter = arca_harness_t3::T3Orchestrator::connect(
            stuck_url.parse().unwrap(),
            T3Auth::Bearer("fake-t3-token".into()),
            "t3-daemon-test".into(),
            arca_harnessd::build_project_map(&DaemonConfig::from_json(&raw).unwrap()).unwrap(),
            dir.path().join("t3-state"),
        )
        .await;
        let adapter = match adapter {
            Ok(connected) => connected,
            Err(_) => {
                // The adapter leaves a killed process's lock file behind by design
                // ("removed by hand"); the operator clears it before the restart.
                let _ = std::fs::remove_file(dir.path().join("t3-state").join("registry.lock"));
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let clock = Arc::new(arca_harness::clock::TestClock::new(
            time::OffsetDateTime::now_utc() + time::Duration::minutes(2),
        ));
        let reopened = HarnessCore::open(
            &db_path,
            adapter.clone(),
            Arc::new(DisabledExecutor),
            clock,
            Arc::new(ConfigProjectPolicy::new(
                UserId("user-1".into()),
                DaemonConfig::from_json(&raw).unwrap().projects.clone(),
            )),
        )
        .await;
        match reopened {
            Ok(core) => {
                pair = Some((adapter, core));
                break;
            }
            Err(error) => {
                eprintln!("REOPEN: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    let (adapter, reopened) = pair.expect("the second start never opened the database");
    adapter.attach(reopened.clone());
    reopened.deliver_pending().await.unwrap();
    let worker = spawn_delivery_worker(reopened.clone());

    let mut recovered = None;
    for _ in 0..80 {
        let run = reopened
            .get_run(&UserId("user-1".into()), &created.run_id)
            .await
            .unwrap();
        // The receipt maps the recovered thread; the follow loop may have completed the
        // run before this poll observes the queued state.
        if run.thread_id == Some(ThreadId("thread-recovered".into()))
            && matches!(
                run.state,
                RunState::Queued | RunState::Running | RunState::Succeeded
            )
        {
            recovered = Some(run);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let run = recovered.expect("the claim was not re-dispatched by the second start");
    assert_eq!(run.thread_id, Some(ThreadId("thread-recovered".into())));
    // The receipt mapped the thread; the follow loop may still be finishing the run
    // (stop_delivery waits for it below).
    assert!(matches!(
        run.state,
        RunState::Queued | RunState::Running | RunState::Succeeded
    ));

    stop_delivery(
        &reopened,
        Some(&adapter),
        worker,
        None,
        Duration::from_secs(5),
    )
    .await
    .unwrap();

    let ids = command_ids.lock().unwrap().clone();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids[0], ids[1], "the stable command id changed");
    recovered_responder.abort();
    stuck_responder.abort();
}

/// A gated FOLLOWER (launch and subscribe answered, a follower event held back) is busy
/// at SIGTERM: the daemon fails closed and exits non-zero, the lock stays held until the
/// process is gone, and the reopened run sits in the designed reconciliation hold.
#[tokio::test]
async fn the_binary_exits_non_zero_when_a_follower_is_busy_at_sigterm() {
    let dir = tempfile::tempdir().unwrap();
    let fake = std::sync::Arc::new(support::start_fake_server().await);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let secret_file = dir.path().canonicalize().unwrap().join("t3-token");
    std::fs::write(&secret_file, b"fake-t3-token").unwrap();
    std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let stuck_url = fake.url.clone();
    let raw = config_json(
        dir.path(),
        json!({
            "socketPath": socket_path,
            "workerDeadlineMs": 600,
            "t3": {
                "url": stuck_url.clone(),
                "auth": {"type": "bearer", "secretFile": secret_file},
                "backendInstance": "t3-daemon-test",
                "stateDir": dir.path().join("t3-state"),
            },
            "projects": [complete_project(&repo)],
        }),
    );
    let config_path = dir.path().join("harnessd.json");
    std::fs::write(&config_path, &raw).unwrap();

    let (subscribed_tx, subscribed_rx) = tokio::sync::oneshot::channel();
    let busy_responder = tokio::spawn(async move {
        eprintln!("RESPONDER: waiting for connection 1");
        let connection = fake.next_connection().await;
        eprintln!("RESPONDER: connection accepted");
        let request = connection.next_request().await;
        eprintln!("RESPONDER: got {}", request["tag"]);
        assert_eq!(request["tag"], "orchestration.launchThread");
        connection
            .send_exit(
                request["id"].as_str().unwrap(),
                support::launch_result("thread-t3-1", &repo.join(".worktrees").join("run-1")),
            )
            .await;
        let request = connection.next_request().await;
        eprintln!("RESPONDER: got {}", request["tag"]);
        assert_eq!(request["tag"], "orchestration.subscribeThread");
        let request_id = request["id"].as_str().unwrap().to_owned();
        // A `run.created` event maps to no update: the follower stays subscribed and
        // busy without moving the run out of `queued`.
        connection
            .send_chunk(
                &request_id,
                vec![support::stream_event(
                    1,
                    "run.created",
                    json!({"id": "run-t3-1"}),
                )],
            )
            .await;
        eprintln!("RESPONDER: subscribed signal sent");
        subscribed_tx.send(()).unwrap();
        // Hold every further follower event back.
        std::future::pending::<()>().await;
    });

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
        .arg("--config")
        .arg(&config_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    let mut serving = false;
    let mut early_status = None;
    let ready_until = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < ready_until {
        if tokio::net::UnixStream::connect(&socket_path).await.is_ok() {
            serving = true;
            break;
        }
        if let Some(observed) = child.try_wait().unwrap() {
            early_status = Some(observed);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The stderr pipe only ends when the child dies: on expiry kill it first, then
    // read what it produced before it died.
    if early_status.is_none() && !serving {
        let _ = child.kill();
        let _ = child.wait();
        let mut stderr = String::new();
        if let Some(mut stderr_pipe) = child.stderr.take() {
            use std::io::Read;
            let _ = stderr_pipe.read_to_string(&mut stderr);
        }
        panic!("the daemon neither served nor exited within 60s: {stderr}");
    }
    drop(child.stderr.take());
    if let Some(status) = early_status {
        let mut stderr = String::new();
        if let Some(mut stderr_pipe) = child.stderr.take() {
            use std::io::Read;
            let _ = stderr_pipe.read_to_string(&mut stderr);
        }
        assert!(status.success(), "daemon failed to start: {stderr}");
    }

    eprintln!("TEST-PROGRESS: client constructed");
    let client = local_client(&socket_path);
    eprintln!("TEST-PROGRESS: creating run");
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "busy follower".into(),
            idempotency_key: IdempotencyKey("busy-1".into()),
        })
        .await
        .unwrap();
    eprintln!("TEST-PROGRESS: run accepted");
    assert_eq!(created.state, RunState::Accepted);
    eprintln!("TEST-PROGRESS: waiting for the gated follower to subscribe");
    support::wait_for_signal(
        subscribed_rx,
        support::SIGNAL_BOUND,
        "the gated follower to subscribe",
    )
    .await
    .unwrap();
    eprintln!("TEST-PROGRESS: follower subscribed");

    // While the daemon runs, it holds the database lock.
    let probe = DatabaseLock::acquire(&db_path);
    assert!(probe.is_err());
    drop(probe);

    // SIGTERM with a busy follower: the daemon fails closed and exits non-zero.
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    let mut status = None;
    for _ in 0..200 {
        match child.try_wait().unwrap() {
            Some(observed) => {
                status = Some(observed);
                break;
            }
            None => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    let status = status.expect("the binary did not exit after the deadline");
    assert!(
        !status.success(),
        "the daemon exited 0 with a busy follower: {status}"
    );

    // The lock is released only once the process is gone.
    DatabaseLock::acquire(&db_path).unwrap();

    // The reopened run sits in the designed reconciliation hold with the thread mapped.
    let reopened = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            DaemonConfig::from_json(&raw).unwrap().projects.clone(),
        )),
    )
    .await
    .unwrap();
    let run = reopened
        .get_run(&UserId("user-1".into()), &created.run_id)
        .await
        .unwrap();
    assert_eq!(run.thread_id, Some(ThreadId("thread-t3-1".into())));
    assert_eq!(run.state, RunState::NeedsReconciliation);
    busy_responder.abort();
}

/// The in-process serve API with a gated follower: shutdown returns
/// ShutdownDeadlineExceeded (never Ok) and the database lock is not released.
#[tokio::test]
async fn serve_returns_shutdown_deadline_exceeded_when_a_follower_stays_busy() {
    let dir = tempfile::tempdir().unwrap();
    let fake = std::sync::Arc::new(support::start_fake_server().await);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let worktree = repo.join(".worktrees").join("run-1");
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
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    let adapter = arca_harness_t3::T3Orchestrator::connect(
        fake.url.parse().unwrap(),
        T3Auth::Bearer("fake-t3-token".into()),
        "t3-daemon-test".into(),
        arca_harnessd::build_project_map(&config).unwrap(),
        dir.path().join("t3-state"),
    )
    .await
    .unwrap();

    let (subscribed_tx, subscribed_rx) = tokio::sync::oneshot::channel();
    let busy_responder = tokio::spawn(async move {
        let connection = fake.next_connection().await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.launchThread");
        connection
            .send_exit(
                request["id"].as_str().unwrap(),
                support::launch_result("thread-t3-1", &worktree),
            )
            .await;
        let request = connection.next_request().await;
        assert_eq!(request["tag"], "orchestration.subscribeThread");
        let request_id = request["id"].as_str().unwrap().to_owned();
        // A `run.created` event maps to no update: the follower stays subscribed and
        // busy without moving the run out of `queued`.
        connection
            .send_chunk(
                &request_id,
                vec![support::stream_event(
                    1,
                    "run.created",
                    json!({"id": "run-t3-1"}),
                )],
            )
            .await;
        subscribed_tx.send(()).unwrap();
        std::future::pending::<()>().await;
    });

    // Production order: the socket check and the database lock precede the core open.
    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let core = HarnessCore::open(
        &db_path,
        adapter.clone(),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            config.projects.clone(),
        )),
    )
    .await
    .unwrap();
    adapter.attach(core.clone());

    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        Some(adapter.clone()),
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        Duration::from_millis(400),
    ));

    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "busy follower".into(),
            idempotency_key: IdempotencyKey("busy-2".into()),
        })
        .await
        .unwrap();
    let run_id = created.run_id.clone();
    assert_eq!(created.state, RunState::Accepted);

    // The worker dispatches; the follower subscribes and the fake holds it there.
    let mut queued = None;
    for _ in 0..100 {
        let run = client.get_run(&run_id).await.unwrap();
        if run.state == RunState::Queued {
            queued = Some(run);
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(queued.is_some(), "the run never reached queued");
    support::wait_for_signal(
        subscribed_rx,
        support::SIGNAL_BOUND,
        "the gated follower to subscribe",
    )
    .await
    .unwrap();

    shutdown_tx.send(()).unwrap();
    let result =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap();
    assert!(matches!(result, Err(Error::ShutdownDeadlineExceeded)));

    // The lock guard was forgotten on the deadline path: the flock is still held.
    assert!(DatabaseLock::acquire(&database_path).is_err());
    busy_responder.abort();
}

/// Shared setup of the drain-error shutdown tests: the daemon serves the real socket
/// against the fake T3, run A's launch RPC is held by the fake while run B absorbs 252
/// queued messages, and the shutdown signal has fired. The fake signals when the 250th
/// message reply is out (the drain errors on that pass) and holds run A's reply until
/// the test releases it, keeping the delivery worker parked past the drain error.
struct DrainErrorShutdown {
    server: tokio::task::JoinHandle<Result<(), Error>>,
    core: Arc<HarnessCore>,
    run_a: RunSummary,
    database_path: std::path::PathBuf,
    db_path: std::path::PathBuf,
    drain_done_rx: tokio::sync::oneshot::Receiver<()>,
    release_tx: tokio::sync::oneshot::Sender<()>,
    responder: tokio::task::JoinHandle<()>,
}

async fn drain_error_shutdown(dir: &tempfile::TempDir, deadline: Duration) -> DrainErrorShutdown {
    let fake = std::sync::Arc::new(support::start_fake_server().await);
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let db_path = dir.path().canonicalize().unwrap().join("harness.db");
    let repo = dir.path().canonicalize().unwrap().join("repo");
    init_repo(&repo);
    let worktree_a = repo.join(".worktrees").join("run-1");
    let worktree_b = repo.join(".worktrees").join("run-2");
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
            "projects": [complete_project(&repo)],
        }),
    );
    let config = DaemonConfig::from_json(&raw).unwrap();

    // One connection carries every RPC. Run A's launch is held; run B launches and
    // stays running, and every queued message is answered with a receipt. The drain
    // errors on its 250th productive pass, one message per pass behind run B's
    // head-of-line intent; only after the test releases the gate does the held launch
    // resolve, so the delivery worker stays parked past the drain error.
    const MESSAGES_BEFORE_RELEASE: usize = 250;
    let (launch_arrived_tx, launch_arrived_rx) = tokio::sync::oneshot::channel();
    let (drain_done_tx, drain_done_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let fake_for_responder = Arc::clone(&fake);
    let responder = tokio::spawn(async move {
        let connection = fake_for_responder.next_connection().await;
        let mut held_launch: Option<String> = None;
        let mut launch_arrived_tx = Some(launch_arrived_tx);
        let mut drain_done_tx = Some(drain_done_tx);
        let mut release_rx = Some(release_rx);
        let mut messages = 0u64;
        let mut parked = false;
        loop {
            // While parked past the drain error, keep servicing the connection frames:
            // an unread connection would drop the client's held RPC, which is exactly
            // the write the join is waiting for.
            let request = if parked {
                tokio::select! {
                    _ = async {
                        if let Some(rx) = release_rx.as_mut() {
                            let _ = rx.await;
                        }
                    } => {
                        release_rx = None;
                        if let Some(launch) = held_launch.take() {
                            connection
                                .send_exit(
                                    &launch,
                                    support::launch_result("thread-t3-1", &worktree_a),
                                )
                                .await;
                        }
                        parked = false;
                        continue;
                    }
                    request = connection.next_request() => request,
                }
            } else {
                connection.next_request().await
            };
            let tag = request["tag"].as_str().unwrap_or_default().to_owned();
            let id = request["id"].as_str().unwrap_or_default().to_owned();
            if tag == "orchestration.launchThread" {
                if held_launch.is_none() {
                    held_launch = Some(id.clone());
                    if let Some(sender) = launch_arrived_tx.take() {
                        let _ = sender.send(());
                    }
                } else {
                    connection
                        .send_exit(&id, support::launch_result("thread-t3-2", &worktree_b))
                        .await;
                }
            } else if tag == "orchestration.subscribeThread" {
                let thread = request["payload"]["threadId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let run = thread.replacen("thread-", "run-", 1);
                connection
                    .send_chunk(
                        &id,
                        vec![support::stream_event_on(
                            1,
                            &thread,
                            &run,
                            "run.updated",
                            json!({"status": "running"}),
                        )],
                    )
                    .await;
            } else if tag == "orchestration.dispatchCommand" {
                messages += 1;
                connection
                    .send_exit(&id, json!({"sequence": messages}))
                    .await;
                if messages == MESSAGES_BEFORE_RELEASE as u64
                    && let Some(sender) = drain_done_tx.take()
                {
                    let _ = sender.send(());
                    parked = true;
                }
            }
        }
    });

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let adapter = arca_harness_t3::T3Orchestrator::connect(
        fake.url.parse().unwrap(),
        T3Auth::Bearer("fake-t3-token".into()),
        "t3-daemon-test".into(),
        arca_harnessd::build_project_map(&config).unwrap(),
        dir.path().join("t3-state"),
    )
    .await
    .unwrap();
    let core = HarnessCore::open(
        &db_path,
        adapter.clone(),
        Arc::new(DisabledExecutor),
        Arc::new(SystemClock),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            config.projects.clone(),
        )),
    )
    .await
    .unwrap();

    // The adapter is served without the follower drain: the run B follower stays
    // subscribed by design, and the scenario under test is the drain error, the worker
    // join and the lock, not the follower check.
    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let database_path = config.database_path.clone();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        deadline,
    ));
    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);

    // Run A dispatches into a held launch: the daemon worker parks inside the RPC.
    let run_a = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "paused launch".into(),
            idempotency_key: IdempotencyKey("drain-a".into()),
        })
        .await
        .unwrap();
    assert_eq!(run_a.state, RunState::Accepted);
    support::wait_for_signal(
        launch_arrived_rx,
        support::SIGNAL_BOUND,
        "run A's held launch to arrive at the fake",
    )
    .await
    .unwrap();

    // Run B dispatches immediately (the worker cannot claim it) and stays running;
    // then 252 messages queue behind its head-of-line intent, one delivered per drain
    // pass.
    let run_b = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "message flood".into(),
            idempotency_key: IdempotencyKey("drain-b".into()),
        })
        .await
        .unwrap();
    let delivered = core.deliver_pending().await.unwrap();
    assert_eq!(
        delivered, 1,
        "run B's dispatch should be the only claimable intent"
    );
    let dispatched = client.get_run(&run_b.run_id).await.unwrap();
    assert_eq!(dispatched.thread_id, Some(ThreadId("thread-t3-2".into())));
    for index in 0..252 {
        client
            .post_message(
                &run_b.run_id,
                PostMessageRequest {
                    text: format!("queued message {index}"),
                    idempotency_key: IdempotencyKey(format!("drain-b-{index}")),
                },
            )
            .await
            .unwrap();
    }

    shutdown_tx.send(()).unwrap();
    DrainErrorShutdown {
        server,
        core,
        run_a,
        database_path,
        db_path,
        drain_done_rx,
        release_tx,
        responder,
    }
}

/// A drain error does not return before the delivery worker is joined: the worker stays
/// parked in its held launch past the drain error, serve is still pending there, and
/// only the released RPC lets the receipt commit and the shutdown return the drain
/// error with the database lock still held.
#[tokio::test]
async fn shutdown_keeps_the_lock_when_a_drain_error_precedes_the_worker_join() {
    let dir = tempfile::tempdir().unwrap();
    // The deadline only bounds a wedged stop: the drain of 252 messages takes seconds
    // under load, and the scenario under test is the drain error, not the timing.
    let race = drain_error_shutdown(&dir, Duration::from_secs(120)).await;

    // The 250th message reply is out: the drain fails on this pass and the ordered
    // stop parks joining the worker, whose launch RPC is still held.
    support::wait_for_signal(
        race.drain_done_rx,
        support::SIGNAL_BOUND,
        "the drain error (the 250th dispatch)",
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !race.server.is_finished(),
        "serve returned while the delivery worker was still parked past the drain error"
    );

    race.release_tx.send(()).unwrap();
    let error = support::wait_for_signal(
        race.server,
        support::SIGNAL_BOUND,
        "the serving task to finish",
    )
    .await
    .unwrap()
    .unwrap_err();
    let is_drain_error = matches!(&error, Error::Core(HarnessError::Internal(message)) if message.contains("did not settle"));
    assert!(is_drain_error, "{error}");

    // The released RPC's receipt committed during the join, before serve returned.
    let receipted = race
        .core
        .get_run(&UserId("user-1".into()), &race.run_a.run_id)
        .await
        .unwrap();
    assert_eq!(receipted.thread_id, Some(ThreadId("thread-t3-1".into())));

    // The lock is still held while the old daemon state is alive: no new owner can
    // acquire it, so no write can land after a hand-off.
    assert!(
        DatabaseLock::acquire(&race.database_path).is_err(),
        "the lock was released on the drain error path"
    );

    // The worker was joined: no delivery pass runs after serve returned, so nothing
    // writes, and the messages still queued at the error stay queued.
    let digest_at_return = database_digest(&race.db_path);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        database_digest(&race.db_path),
        digest_at_return,
        "a write landed after serve returned"
    );
    // Two messages are still queued when the drain errors (252 minus the 250 delivered
    // passes), and one pass delivers the single head-of-line message per run.
    let leftover = race.core.deliver_pending().await.unwrap();
    assert_eq!(
        leftover, 1,
        "the drain must stop with messages still queued"
    );
    race.responder.abort();
}

/// A delivery worker parked in its RPC past the drain error never released: the parked
/// join runs out the deadline, the shutdown reports the deadline (not the drain error,
/// and never Ok), the lock stays held, and the worker's write never lands.
#[tokio::test]
async fn shutdown_reports_the_deadline_when_the_drained_worker_is_never_released() {
    let dir = tempfile::tempdir().unwrap();
    // 120s instead of 20s per REVIEW.md rule 2: the drain of 252 messages needs 250 productive passes that can take tens of seconds under load, so the deadline must expire during the parked join, not mid-drain; the released sibling uses the same budget.
    let race = drain_error_shutdown(&dir, Duration::from_secs(120)).await;
    support::wait_for_signal(
        race.drain_done_rx,
        support::SIGNAL_BOUND,
        "the drain error (the 250th dispatch)",
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !race.server.is_finished(),
        "serve returned while the delivery worker was still parked past the drain error"
    );

    let result = support::wait_for_signal(
        race.server,
        support::SIGNAL_BOUND,
        "the serving task to finish",
    )
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::ShutdownDeadlineExceeded)));

    assert!(
        DatabaseLock::acquire(&race.database_path).is_err(),
        "the lock was released on the deadline path"
    );

    // The parked worker never committed anything.
    let parked = race
        .core
        .get_run(&UserId("user-1".into()), &race.run_a.run_id)
        .await
        .unwrap();
    assert_eq!(parked.thread_id, None);
    let digest_at_return = database_digest(&race.db_path);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        database_digest(&race.db_path),
        digest_at_return,
        "a write landed after serve returned"
    );
    race.responder.abort();
}

/// A clock that works until the test breaks it: the shutdown drain then fails on its
/// first pass with a typed internal error, with no RPC in flight anywhere.
struct BreakableClock {
    broken: std::sync::atomic::AtomicBool,
}

impl arca_harness::clock::Clock for BreakableClock {
    fn now(&self) -> time::OffsetDateTime {
        if self.broken.load(std::sync::atomic::Ordering::Acquire) {
            // A negative year is a valid OffsetDateTime and outside the RFC 3339 year
            // range, so formatting fails inside the core and the drain errors on its
            // first pass.
            time::Date::from_calendar_date(-5, time::Month::January, 1)
                .unwrap()
                .midnight()
                .assume_utc()
        } else {
            time::OffsetDateTime::now_utc()
        }
    }
}

/// A drain error with no paused RPC still runs the worker join before returning, and
/// the database lock is not released: acquiring it fails while the old daemon state is
/// alive, and the joined worker cannot write anything after serve returned.
#[tokio::test]
async fn shutdown_keeps_the_lock_when_the_drain_errors_without_any_paused_rpc() {
    let dir = tempfile::tempdir().unwrap();
    let db_path: PathBuf = dir.path().join("harness.db");
    let socket_path = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Harness")
        .join("harness.sock");
    let raw = config_json(dir.path(), json!({ "socketPath": socket_path }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let clock = Arc::new(BreakableClock {
        broken: std::sync::atomic::AtomicBool::new(false),
    });
    let core = HarnessCore::open(
        &db_path,
        Arc::new(FakeOrchestrator::new()),
        Arc::new(DisabledExecutor),
        clock.clone(),
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            config.projects.clone(),
        )),
    )
    .await
    .unwrap();

    prepare_socket_path(&config.socket_path).unwrap();
    let database_lock = DatabaseLock::acquire(&config.database_path).unwrap();
    let database_path = config.database_path.clone();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_core(
        config,
        core.clone(),
        None,
        Vec::new(),
        database_lock,
        Box::pin(async move {
            shutdown_rx.await.ok();
        }),
        WORKER_DEADLINE,
    ));
    wait_for_socket(&socket_path).await;
    let client = local_client(&socket_path);
    let created = client
        .create_run(CreateRunRequest {
            project_id: ProjectId("p1".into()),
            text: "healthy until the clock breaks".into(),
            idempotency_key: IdempotencyKey("clock-1".into()),
        })
        .await
        .unwrap();
    let queued = wait_for_state(&client, &created.run_id, RunState::Queued).await;
    assert_eq!(queued.thread_id, Some(ThreadId("thread-1".into())));

    clock
        .broken
        .store(true, std::sync::atomic::Ordering::Release);
    shutdown_tx.send(()).unwrap();
    let error =
        support::wait_for_signal(server, support::SIGNAL_BOUND, "the serving task to finish")
            .await
            .unwrap()
            .unwrap_err();
    let is_drain_error = matches!(&error, Error::Core(HarnessError::Internal(message)) if message.contains("timestamp formatting failed"));
    assert!(is_drain_error, "{error}");

    // The lock stays held past serve returning.
    assert!(
        DatabaseLock::acquire(&database_path).is_err(),
        "the lock was released on the drain error path"
    );

    // The worker was joined: no pass runs after serve returned, so nothing writes.
    let digest_at_return = database_digest(&db_path);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        database_digest(&db_path),
        digest_at_return,
        "a write landed after serve returned"
    );
}

/// The gate's admission and close race from concurrent tasks, many iterations: once
/// wait_quiet returned, every admitted mutation has committed. An admission that
/// slipped past the close without being counted would commit its run row after quiet
/// was reported, and the count at quiet time would not match.
#[tokio::test(flavor = "multi_thread")]
async fn the_admission_gate_reports_quiet_only_after_every_admitted_mutation_committed() {
    let dir = tempfile::tempdir().unwrap();
    const ITERATIONS: usize = 300;
    const ADMISSIONS: usize = 8;
    for iteration in 0..ITERATIONS {
        let db_path = dir.path().join(format!("gate-race-{iteration}.db"));
        let core = HarnessCore::open(
            &db_path,
            Arc::new(FakeOrchestrator::new()),
            Arc::new(DisabledExecutor),
            Arc::new(SystemClock),
            Arc::new(ConfigProjectPolicy::new(
                UserId("user-1".into()),
                DaemonConfig::from_json(&config_json(dir.path(), json!({})))
                    .unwrap()
                    .projects
                    .clone(),
            )),
        )
        .await
        .unwrap();
        let gate = Arc::new(AdmissionGate::new(core.clone()));
        let mut handlers = Vec::new();
        for k in 0..ADMISSIONS {
            handlers.push(tokio::spawn({
                let gate = Arc::clone(&gate);
                async move {
                    gate.create_run(
                        &UserId("user-1".into()),
                        CreateRunRequest {
                            project_id: ProjectId("p1".into()),
                            text: "gate race".into(),
                            idempotency_key: IdempotencyKey(format!("gate-race-{iteration}-{k}")),
                        },
                    )
                    .await
                }
            }));
        }
        let closer = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move {
                gate.close();
                gate.wait_quiet().await;
            }
        });
        // Quiet is the synchronization point: the run rows of every admitted mutation
        // must be committed when it returns. A mutation admitted after the close is
        // refused and leaves no row.
        closer.await.unwrap();
        let quiet_rows = core
            .list_runs(&UserId("user-1".into()))
            .await
            .unwrap()
            .runs
            .len();
        let mut admitted = 0;
        for handler in handlers {
            match support::wait_for_signal(
                handler,
                support::SIGNAL_BOUND,
                "the admitted mutation to return",
            )
            .await
            .unwrap()
            {
                Ok(_) => admitted += 1,
                Err(HarnessError::Unavailable(_)) => {}
                Err(other) => panic!("unexpected gate error: {other}"),
            }
        }
        assert_eq!(
            quiet_rows, admitted,
            "quiet was reported while an admitted mutation was still running"
        );
    }
}
