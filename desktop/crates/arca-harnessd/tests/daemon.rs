//! Daemon tests: strict config validation, the local caller authenticator, Debug
//! redaction, and an end-to-end pass over a real loopback socket with the fake orchestrator
//! and a test-only secret.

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
    Authenticator, CreateRunRequest, HarnessError, IdempotencyKey, ProjectId, RunEventKind, RunId,
    RunState, RunSummary, ThreadId, UserId,
};
use arca_harnessd::auth::LocalAuthenticator;
use arca_harnessd::config::DaemonConfig;
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::policy::ConfigProjectPolicy;
use arca_harnessd::{CallerSecret, bind_listener, serve_core};
use futures_util::StreamExt;
use serde_json::{Value, json};

fn config_json(dir: &std::path::Path, overrides: Value) -> String {
    let mut base = json!({
        "databasePath": dir.join("harness.db"),
        "userId": "user-1",
        "t3": Value::Null,
        "projects": [{"id": "p1", "repoPath": dir}],
        "cursorsDir": dir,
    });
    let Value::Object(fields) = overrides else {
        panic!("overrides must be an object");
    };
    for (key, value) in fields {
        base[key] = value;
    }
    base.to_string()
}

fn valid_config(dir: &std::path::Path) -> String {
    config_json(dir, json!({}))
}

// ---------- config validation ----------

#[test]
fn config_rejects_non_loopback_bind() {
    let dir = tempfile::tempdir().unwrap();
    let raw = config_json(dir.path(), json!({ "bind": "0.0.0.0:4733" }));
    let error = DaemonConfig::from_json(&raw).unwrap_err();
    assert!(error.to_string().contains("loopback"), "{error}");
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
fn config_accepts_a_valid_file() {
    let dir = tempfile::tempdir().unwrap();
    let config = DaemonConfig::from_json(&valid_config(dir.path())).unwrap();
    assert_eq!(config.bind.to_string(), "127.0.0.1:4733");
    assert_eq!(config.user_id, "user-1");
    assert!(config.t3.is_none());
}

// ---------- local caller authentication ----------

#[tokio::test]
async fn authenticator_accepts_only_the_caller_secret() {
    let auth = LocalAuthenticator::new(
        UserId("user-1".into()),
        CallerSecret::new("secret-value".into()),
    );
    assert_eq!(
        auth.authenticate("secret-value").await.unwrap(),
        UserId("user-1".into())
    );
    assert!(matches!(
        auth.authenticate("secret-valu").await,
        Err(HarnessError::Unauthorized)
    ));
    assert!(matches!(
        auth.authenticate("secret-value-extra").await,
        Err(HarnessError::Unauthorized)
    ));
    assert!(matches!(
        auth.authenticate("").await,
        Err(HarnessError::Unauthorized)
    ));
}

#[test]
fn debug_output_never_contains_the_secret() {
    let secret_value = "s3cret-base64url-value";
    let auth = LocalAuthenticator::new(
        UserId("user-1".into()),
        CallerSecret::new(secret_value.into()),
    );
    let debug = format!("{auth:?}");
    assert!(!debug.contains(secret_value), "{debug}");
    assert!(debug.contains("[redacted]"), "{debug}");

    let generated = CallerSecret::generate().unwrap();
    assert_eq!(generated.expose().len(), 43);
    assert!(!format!("{generated:?}").contains(generated.expose()));
}

// ---------- end to end over a loopback socket ----------

#[tokio::test]
async fn daemon_serves_the_harness_api_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let db_path: PathBuf = dir.path().join("harness.db");
    let secret = "e2e-caller-secret";
    let raw = config_json(dir.path(), json!({ "bind": "127.0.0.1:0" }));
    let config = DaemonConfig::from_json(&raw).unwrap();

    let authenticator = Arc::new(LocalAuthenticator::new(
        UserId("user-1".into()),
        CallerSecret::new(secret.into()),
    ));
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
    // The same delivery-worker startup serve_with performs for the daemon.
    core.spawn_delivery_worker();
    let listener = bind_listener(&config).await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve_core(listener, core.clone(), authenticator));

    let client = HarnessClient::new(
        Url::parse(&format!("http://{address}")).unwrap(),
        SecretToken::new(secret),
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

    // Intake only enqueues; the delivery worker spawned by serve_with dispatches to the
    // orchestrator and moves the run to `queued`.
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
    for _ in 0..100 {
        let run = client.get_run(run_id).await.unwrap();
        if run.state == target {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the run did not reach {target:?} through the delivery worker");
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
