//! Bridge tests: the real Harness HTTP router over a `HarnessCore` with the fake
//! orchestrator on a loopback port, driven through the bridge functions without the Tauri
//! runtime. All credentials are synthetic bearer values against the in-process server.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::TestClock;
use arca_harness::executor::FakeExecutor;
use arca_harness::orchestrator::{FakeOrchestrator, OrchestratorUpdate, SourcePosition};
use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{
    Authenticator, CreateRunRequest, HarnessError, IdempotencyKey, ProjectId, RunEvent,
    RunEventKind, RunState, UserId,
};
use arca_harness_http::{router, serve};
use async_trait::async_trait;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::sync::mpsc;
use tokio::time::timeout;
use url::Url;

use super::*;

const BEARER: &str = "good";
const BACKEND_INSTANCE: &str = "test-backend";

/// Authorizes every project into one synthetic repository path.
struct FixturePolicy;

impl ProjectPolicy for FixturePolicy {
    fn authorize(
        &self,
        _user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        Ok(AuthorizedProject {
            id: project.clone(),
            repo_path: PathBuf::from("/tmp/synthetic-repo"),
            base_ref: None,
        })
    }
}

struct TestAuth;

#[async_trait]
impl Authenticator for TestAuth {
    async fn authenticate(&self, bearer_token: &str) -> Result<UserId, HarnessError> {
        if bearer_token == BEARER {
            Ok(UserId("user-a".into()))
        } else {
            Err(HarnessError::Unauthorized)
        }
    }
}

struct Server {
    base: Url,
    core: Arc<HarnessCore>,
    _directory: tempfile::TempDir,
}

async fn spawn_server() -> Server {
    let directory = tempfile::tempdir().unwrap();
    let core = HarnessCore::open(
        &directory.path().join("harness.db"),
        Arc::new(FakeOrchestrator::new()),
        Arc::new(FakeExecutor::new()),
        Arc::new(TestClock::new(time::OffsetDateTime::UNIX_EPOCH)),
        Arc::new(FixturePolicy),
    )
    .await
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, router(core.clone(), Arc::new(TestAuth))));
    Server {
        base: Url::parse(&format!("http://{address}")).unwrap(),
        core,
        _directory: directory,
    }
}

fn connection(server: &Server) -> HarnessConnection {
    connect(&server.base, Some("user-a"), Some(BEARER.to_owned())).unwrap()
}

fn run_request(text: &str, key: &str) -> CreateRunRequest {
    CreateRunRequest {
        project_id: ProjectId("project-1".into()),
        text: text.into(),
        idempotency_key: IdempotencyKey(key.into()),
    }
}

/// Applies one orchestrator update from a source position on the run's mapped thread.
async fn apply(
    server: &Server,
    connection: &HarnessConnection,
    run_id: &RunId,
    sequence: u64,
    update: OrchestratorUpdate,
) {
    let run = get_run(connection, run_id.clone()).await.unwrap();
    let thread_id = run.thread_id.expect("dispatched run has a thread");
    let source = SourcePosition {
        backend_instance: BACKEND_INSTANCE.into(),
        thread_id,
        sequence,
    };
    server
        .core
        .apply_update(run_id, source, update)
        .await
        .unwrap();
}

async fn next_item(receiver: &mut mpsc::UnboundedReceiver<HarnessStreamItem>) -> HarnessStreamItem {
    timeout(Duration::from_secs(5), receiver.recv())
        .await
        .expect("the subscription stream timed out")
        .expect("the subscription stream closed early")
}

async fn next_event(receiver: &mut mpsc::UnboundedReceiver<HarnessStreamItem>) -> RunEvent {
    match next_item(receiver).await {
        HarnessStreamItem::Event { event } => event,
        other => panic!("expected an event, got {other:?}"),
    }
}

#[tokio::test]
async fn create_list_get_round_trip() {
    let server = spawn_server().await;
    let connection = connection(&server);
    let run = create_run(&connection, run_request("ship the fix", "key-1"))
        .await
        .unwrap();
    // Intake stores the run as accepted; the queued state arrives with the outbox delivery.
    assert_eq!(run.state, RunState::Accepted);
    server.core.deliver_pending().await.unwrap();
    let list = list_runs(&connection).await.unwrap();
    assert_eq!(list.runs.len(), 1);
    assert_eq!(list.runs[0].run.run_id, run.run_id);
    let read = get_run(&connection, run.run_id.clone()).await.unwrap();
    assert_eq!(read.run_id, run.run_id);
    assert_eq!(read.state, RunState::Queued);
}

#[tokio::test(flavor = "multi_thread")]
async fn subscribe_forwards_events_then_end() {
    let server = spawn_server().await;
    let connection = connection(&server);
    let run = create_run(&connection, run_request("watch this run", "key-2"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        connection.client.clone(),
        run.run_id.clone(),
        None,
        Arc::new(Notify::new()),
        move |item| sender.send(item).is_ok(),
    ));
    let first = next_event(&mut receiver).await;
    assert!(matches!(
        first.kind,
        RunEventKind::UserMessage { .. } if first.sequence == 1
    ));
    let second = next_event(&mut receiver).await;
    assert!(matches!(
        second.kind,
        RunEventKind::StateChanged { from: RunState::Accepted, to: RunState::Queued }
            if second.sequence == 2
    ));
    apply(
        &server,
        &connection,
        &run.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    let third = next_event(&mut receiver).await;
    assert!(matches!(
        third.kind,
        RunEventKind::StateChanged { from: RunState::Queued, to: RunState::Running }
            if third.sequence == 3
    ));
    apply(
        &server,
        &connection,
        &run.run_id,
        2,
        OrchestratorUpdate::Completed,
    )
    .await;
    let fourth = next_event(&mut receiver).await;
    assert!(matches!(
        fourth.kind,
        RunEventKind::StateChanged { from: RunState::Running, to: RunState::Succeeded }
            if fourth.sequence == 4
    ));
    assert_eq!(
        next_item(&mut receiver).await,
        HarnessStreamItem::End {
            last_event_sequence: 4,
        }
    );
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn unsubscribe_stops_forwarding() {
    let server = spawn_server().await;
    let connection = connection(&server);
    let run = create_run(&connection, run_request("cancel me", "key-3"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let cancel = Arc::new(Notify::new());
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        connection.client.clone(),
        run.run_id.clone(),
        None,
        cancel.clone(),
        move |item| sender.send(item).is_ok(),
    ));
    let _ = next_event(&mut receiver).await;
    let _ = next_event(&mut receiver).await;
    cancel.notify_one();
    timeout(Duration::from_secs(5), task)
        .await
        .expect("the forward task ignored the cancel")
        .unwrap();
    apply(
        &server,
        &connection,
        &run.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));
}

#[tokio::test]
async fn without_a_linked_identity_commands_are_refused() {
    let server = spawn_server().await;
    let error = connect(&server.base, None, Some(BEARER.to_owned())).unwrap_err();
    assert!(matches!(error, HarnessCommandError::HarnessNotLinked));
}

#[tokio::test]
async fn without_a_caller_secret_commands_are_refused() {
    let server = spawn_server().await;
    let error = connect(&server.base, Some("user-a"), None).unwrap_err();
    assert!(matches!(error, HarnessCommandError::HarnessNotSetUp));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_connection_reports_the_harness_unavailable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let base = Url::parse(&format!("http://{address}")).unwrap();
    let connection = connect(&base, Some("user-a"), Some(BEARER.to_owned())).unwrap();
    let error = create_run(&connection, run_request("arrive nowhere", "key-4"))
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessCommandError::HarnessUnavailable));
}

#[test]
fn command_errors_expose_only_safe_metadata() {
    let client_errors = [
        HarnessClientError::NotFound,
        HarnessClientError::Forbidden,
        HarnessClientError::Unauthorized,
        HarnessClientError::IdempotencyConflict,
        HarnessClientError::InvalidTransition,
        HarnessClientError::ApprovalExpired,
        HarnessClientError::ApprovalConsumed,
        HarnessClientError::Unavailable,
        HarnessClientError::Internal,
        HarnessClientError::PayloadTooLarge,
        HarnessClientError::BadRequest,
        HarnessClientError::InvalidBaseUrl,
        HarnessClientError::InvalidToken,
        HarnessClientError::Transport,
        HarnessClientError::Decode,
        HarnessClientError::UnexpectedStatus { status: 404 },
    ];
    let command_errors = client_errors
        .into_iter()
        .map(HarnessCommandError::from)
        .chain([
            HarnessCommandError::HarnessNotSetUp,
            HarnessCommandError::HarnessNotLinked,
            HarnessCommandError::HarnessUnavailable,
        ]);
    for error in command_errors {
        assert_safe(&serde_json::to_value(&error).unwrap());
    }
}

fn assert_safe(value: &Value) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                assert!(["kind", "error", "status"].contains(&name.as_str()));
                assert_safe(value);
            }
        }
        Value::String(value) => {
            assert!(!value.contains("://"));
            assert!(!value.contains(['/', '?', '#', '=', ':', '\r', '\n']));
            assert!(!value.to_ascii_lowercase().contains("authorization"));
        }
        Value::Number(_) => {}
        other => panic!("Unexpected IPC error metadata: {other:?}"),
    }
}
