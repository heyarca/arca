//! Daemon tests: strict config validation, the local caller authenticator, Debug
//! redaction, and an end-to-end pass over a real loopback socket with the fake orchestrator
//! and a test-only secret.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::orchestrator::{FakeOrchestrator, OrchestratorUpdate, SourcePosition};
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::{Authenticator, HarnessError, ProjectId, RunId, ThreadId, UserId};
use arca_harnessd::auth::LocalAuthenticator;
use arca_harnessd::config::DaemonConfig;
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::policy::ConfigProjectPolicy;
use arca_harnessd::{CallerSecret, bind_listener, serve_core};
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

fn parse_sse(text: &str) -> Vec<(Option<&str>, Value)> {
    let mut items = Vec::new();
    for block in text.split("\n\n") {
        let mut id = None;
        let mut data = None;
        for line in block.lines() {
            if let Some(value) = line.strip_prefix("id: ") {
                id = Some(value);
            }
            if let Some(value) = line.strip_prefix("data: ") {
                data = Some(value);
            }
        }
        if let Some(data) = data {
            items.push((id, serde_json::from_str(data).unwrap()));
        }
    }
    items
}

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
    let listener = bind_listener(&config).await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve_core(listener, core.clone(), authenticator));

    let client = reqwest::Client::new();
    let bearer = format!("Bearer {secret}");

    let response = client
        .post(format!("http://{address}/v3/runs"))
        .header("Authorization", &bearer)
        .header("Content-Type", "application/json")
        .body(
            json!({
                "projectId": "p1",
                "text": "fix the daemon",
                "idempotencyKey": "key-1"
            })
            .to_string(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    let created: Value = response.json().await.unwrap();
    let run_id = created["runId"].as_str().unwrap().to_owned();
    assert_eq!(created["state"], "queued");
    assert_eq!(created["threadId"], "thread-1");

    let response = client
        .get(format!("http://{address}/v3/runs"))
        .header("Authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let list: Value = response.json().await.unwrap();
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["run"]["runId"], run_id);
    assert_eq!(runs[0]["run"]["state"], "queued");
    assert_eq!(runs[0]["title"], "fix the daemon");

    let response = client
        .post(format!("http://{address}/v3/runs"))
        .header("Authorization", "Bearer wrong-token")
        .header("Content-Type", "application/json")
        .body(json!({"projectId": "p1", "text": "x", "idempotencyKey": "key-2"}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let error: Value = response.json().await.unwrap();
    assert_eq!(error["code"], "unauthorized");

    let response = client
        .post(format!("http://{address}/v3/runs"))
        .header("Authorization", &bearer)
        .header("Content-Type", "application/json")
        .body(json!({"projectId": "ghost", "text": "x", "idempotencyKey": "key-3"}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let error: Value = response.json().await.unwrap();
    assert_eq!(error["code"], "forbidden");

    let thread_id = ThreadId(created["threadId"].as_str().unwrap().to_owned());
    let position = |sequence: u64| SourcePosition {
        backend_instance: "fake".into(),
        thread_id: thread_id.clone(),
        sequence,
    };
    let stream_run_id = run_id.clone();
    let events_url = move |after: Option<u64>| match after {
        Some(sequence) => {
            format!("http://{address}/v3/runs/{stream_run_id}/events?after={sequence}")
        }
        None => format!("http://{address}/v3/runs/{stream_run_id}/events"),
    };
    let stream = tokio::spawn(stream_events_to_succeeded(
        client.clone(),
        events_url,
        bearer.clone(),
    ));

    core.apply_update(
        &RunId(run_id.clone()),
        position(1),
        OrchestratorUpdate::Started,
    )
    .await
    .unwrap();
    core.apply_update(
        &RunId(run_id.clone()),
        position(2),
        OrchestratorUpdate::AgentMessage {
            text: "working".into(),
        },
    )
    .await
    .unwrap();
    core.apply_update(
        &RunId(run_id.clone()),
        position(3),
        OrchestratorUpdate::Completed,
    )
    .await
    .unwrap();
    let watermark = core.source_watermark(&RunId(run_id.clone())).await.unwrap();
    assert_eq!(watermark, Some(position(3)));

    let (sequences, states) = tokio::time::timeout(Duration::from_secs(10), stream)
        .await
        .expect("the event stream did not reach succeeded")
        .unwrap();
    assert_eq!(sequences, vec![1, 2, 3, 4, 5]);
    assert_eq!(
        states,
        vec![
            ("accepted".into(), "queued".into()),
            ("queued".into(), "running".into()),
            ("running".into(), "succeeded".into()),
        ]
    );

    server.abort();
}

/// Reads the event stream of the run until the run reached `succeeded`, following the
/// client contract: a stream that closed before the terminal event resumes with
/// `Last-Event-ID` (here the `after` query parameter).
async fn stream_events_to_succeeded(
    client: reqwest::Client,
    events_url: impl Fn(Option<u64>) -> String,
    bearer: String,
) -> (Vec<u64>, Vec<(String, String)>) {
    let mut sequences: Vec<u64> = Vec::new();
    let mut states: Vec<(String, String)> = Vec::new();
    let mut after: Option<u64> = None;
    for _ in 0..5 {
        let response = client
            .get(events_url(after))
            .header("Authorization", &bearer)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let text = response.text().await.unwrap();
        for (id, data) in parse_sse(&text) {
            let sequence = id.unwrap().parse::<u64>().unwrap();
            if sequence > sequences.last().copied().unwrap_or(0) {
                sequences.push(sequence);
            }
            if data["kind"]["type"] == "stateChanged" {
                states.push((
                    data["kind"]["from"].as_str().unwrap().to_owned(),
                    data["kind"]["to"].as_str().unwrap().to_owned(),
                ));
            }
        }
        if states.last().is_some_and(|(_, to)| to == "succeeded") {
            return (sequences, states);
        }
        after = sequences.last().copied();
    }
    panic!("the run did not reach succeeded within the reconnect budget");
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
