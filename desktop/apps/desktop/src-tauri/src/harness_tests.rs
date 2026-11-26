//! Bridge tests: the real Harness HTTP router over a `HarnessCore` with the fake
//! orchestrator on a loopback port, driven through the bridge functions without the Tauri
//! runtime. All credentials are synthetic bearer values against the in-process server.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::TestClock;
use arca_harness::executor::FakeExecutor;
use arca_harness::orchestrator::{FakeOrchestrator, OrchestratorUpdate, SourcePosition};
use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{
    CreateRunRequest, HarnessError, IdempotencyKey, ProjectId, RunEvent, RunEventKind, RunState,
    ServiceIdentity, UserId,
};
use arca_harness_http::{local_router, serve_unix};
use serde_json::Value;
use tokio::net::UnixListener;
use tokio::sync::Notify;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use super::*;

const BACKEND_INSTANCE: &str = "test-backend";
const ISSUER: &str = "https://synthetic-arca.test";
const LOCAL_USER: &str = "user-a";

fn server_identity() -> ServiceIdentity {
    ServiceIdentity {
        issuer: ISSUER.into(),
        user_id: UserId(LOCAL_USER.into()),
    }
}

/// A fresh owner fence for one subscription under test.
fn fence(generation: u64) -> watch::Receiver<u64> {
    watch::channel(generation).1
}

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

/// A private per-test directory for the socket: created at the canonical temp path because
/// the default temporary directory sits behind a symlink on macOS, and mode 0700 because the
/// client refuses anything else.
fn harness_dir(tag: &str) -> (tempfile::TempDir, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let base = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    let directory = tempfile::Builder::new()
        .prefix(&format!("arca-harness-bridge-{tag}-"))
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(base)
        .unwrap();
    let socket = directory.path().join("harness.sock");
    (directory, socket)
}

struct Server {
    socket: PathBuf,
    core: Arc<HarnessCore>,
    _directory: tempfile::TempDir,
}

async fn spawn_server() -> Server {
    let (directory, socket) = harness_dir("server");
    let core = HarnessCore::open(
        &directory.path().join("harness.db"),
        Arc::new(FakeOrchestrator::new()),
        Arc::new(FakeExecutor::new()),
        Arc::new(TestClock::new(time::OffsetDateTime::UNIX_EPOCH)),
        Arc::new(FixturePolicy),
    )
    .await
    .unwrap();
    let listener = UnixListener::bind(&socket).unwrap();
    tokio::spawn(serve_unix(
        listener,
        local_router(core.clone(), server_identity()),
    ));
    Server {
        socket,
        core,
        _directory: directory,
    }
}

fn connection(socket: &Path) -> HarnessConnection {
    HarnessConnection {
        client: HarnessClient::local(socket.to_path_buf(), server_identity()).unwrap(),
    }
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
    let connection = connection(&server.socket);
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
    let connection = connection(&server.socket);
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
        1,
        fence(1),
        move |item| sender.send(item).is_ok(),
    ));
    // The missing cursor resolves to one snapshot of the retained history.
    match next_item(&mut receiver).await {
        HarnessStreamItem::Snapshot { run, events } => {
            assert_eq!(run.run_id, run.run_id);
            assert_eq!(run.state, RunState::Queued);
            assert_eq!(events.len(), 2);
            assert_eq!(events[0].sequence, 1);
            assert_eq!(events[1].sequence, 2);
        }
        other => panic!("expected the initial snapshot, got {other:?}"),
    }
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
    let connection = connection(&server.socket);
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
        1,
        fence(1),
        move |item| sender.send(item).is_ok(),
    ));
    let _ = next_item(&mut receiver).await;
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

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_socket_reports_the_harness_unavailable() {
    let (_directory, socket) = harness_dir("dead");
    let connection = connection(&socket);
    let error = create_run(&connection, run_request("arrive nowhere", "key-4"))
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessCommandError::HarnessUnavailable));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_issuer_or_subject_is_refused_by_identity() {
    let server = spawn_server().await;
    let connection = connection(&server.socket);
    create_run(&connection, run_request("anchor the run", "key-5"))
        .await
        .unwrap();
    for expected in [
        ServiceIdentity {
            issuer: "https://other-issuer.test".into(),
            user_id: UserId(LOCAL_USER.into()),
        },
        ServiceIdentity {
            issuer: ISSUER.into(),
            user_id: UserId("user-b".into()),
        },
    ] {
        let client = HarnessClient::local(server.socket.clone(), expected).unwrap();
        let connection = HarnessConnection { client };
        let error = create_run(&connection, run_request("wrong account", "key-6"))
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            HarnessCommandError::HarnessIdentityMismatch
        ));
    }
}

#[tokio::test]
async fn an_unsafe_socket_directory_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let (directory, socket) = harness_dir("unsafe");
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = HarnessClient::local(socket, server_identity()).unwrap_err();
    assert_eq!(error, HarnessClientError::UnsafeSocket);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fatal_stream_failure_sends_one_redacted_error_item() {
    let server = spawn_server().await;
    let connection = connection(&server.socket);
    let cancel = Arc::new(Notify::new());
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        connection.client.clone(),
        RunId("run-missing".into()),
        None,
        cancel,
        1,
        fence(1),
        move |item| sender.send(item).is_ok(),
    ));
    assert_eq!(
        next_item(&mut receiver).await,
        HarnessStreamItem::Error {
            error: HarnessClientError::NotFound,
        }
    );
    task.await.unwrap();
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clean_end_reports_the_resume_cursor() {
    let server = spawn_server().await;
    let connection = connection(&server.socket);
    let run = create_run(&connection, run_request("finish early", "key-resume"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    apply(
        &server,
        &connection,
        &run.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        &server,
        &connection,
        &run.run_id,
        2,
        OrchestratorUpdate::Completed,
    )
    .await;
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        connection.client.clone(),
        run.run_id,
        Some(4),
        Arc::new(Notify::new()),
        1,
        fence(1),
        move |item| sender.send(item).is_ok(),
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
async fn a_fenced_out_subscription_stops_and_the_same_owner_re_registers() {
    let server = spawn_server().await;
    let connection = connection(&server.socket);
    let run = create_run(&connection, run_request("watch across owners", "key-fence"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let (generation_tx, changes) = watch::channel(1u64);
    let cancel = Arc::new(Notify::new());
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        connection.client.clone(),
        run.run_id.clone(),
        None,
        cancel,
        1,
        changes,
        move |item| sender.send(item).is_ok(),
    ));
    // The missing cursor resolves to the retained-history snapshot; drain it before the switch.
    let _ = next_item(&mut receiver).await;

    // Signed out (generation 2) while events keep arriving: forwarding stops without an
    // End item, entirely between timer ticks.
    generation_tx.send_replace(2);
    timeout(Duration::from_secs(5), task)
        .await
        .expect("the fenced-out stream kept running")
        .unwrap();
    server
        .core
        .apply_update(
            &run.run_id,
            SourcePosition {
                backend_instance: BACKEND_INSTANCE.into(),
                thread_id: get_run(&connection, run.run_id.clone())
                    .await
                    .unwrap()
                    .thread_id
                    .unwrap(),
                sequence: 1,
            },
            OrchestratorUpdate::Started,
        )
        .await
        .unwrap();
    assert!(matches!(
        receiver.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    ));

    // The same owner signs back in (generation 3) and a new subscription for the same run
    // works again, resuming from the cursor the run actually reached.
    apply(
        &server,
        &connection,
        &run.run_id,
        2,
        OrchestratorUpdate::Completed,
    )
    .await;
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        connection.client.clone(),
        run.run_id.clone(),
        Some(4),
        Arc::new(Notify::new()),
        3,
        fence(3),
        move |item| sender.send(item).is_ok(),
    ));
    assert_eq!(
        next_item(&mut receiver).await,
        HarnessStreamItem::End {
            last_event_sequence: 4,
        }
    );
    task.await.unwrap();
}

#[tokio::test]
async fn a_delayed_reply_is_refused_after_an_owner_switch() {
    let (generation_tx, changes) = watch::channel(1u64);
    let guard = OwnerGuard {
        generation: 1,
        changes,
    };
    assert!(guard.current());
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<Result<u8, HarnessCommandError>>();
    let reply = async move { reply_rx.recv().await.unwrap() };
    // The owner switches while the reply is still in flight; the late Ok is refused.
    generation_tx.send_replace(2);
    reply_tx.send(Ok(7)).unwrap();
    assert_eq!(
        checked_reply(&guard, reply.await),
        Err(HarnessCommandError::HarnessNotLinked)
    );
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
