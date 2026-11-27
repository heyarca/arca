//! Bridge tests: the real Harness HTTP router over a `HarnessCore` with the fake
//! orchestrator on a loopback port, driven through the bridge functions without the Tauri
//! runtime. All credentials are synthetic bearer values against the in-process server.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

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
        .prefix(&format!("ahb-{tag}-"))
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

/// One verified session to the synthetic server, like the production bridge holds.
async fn session(socket: &Path) -> HarnessSession {
    HarnessClient::local(socket.to_path_buf(), server_identity())
        .unwrap()
        .connect()
        .await
        .unwrap()
}

fn local_client(socket: &Path) -> HarnessClient {
    HarnessClient::local(socket.to_path_buf(), server_identity()).unwrap()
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
    session: &HarnessSession,
    run_id: &RunId,
    sequence: u64,
    update: OrchestratorUpdate,
) {
    let run = get_run(session, run_id.clone()).await.unwrap();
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

async fn next_item(
    receiver: &mut mpsc::UnboundedReceiver<HarnessStreamFrame>,
) -> HarnessStreamFrame {
    timeout(Duration::from_secs(5), receiver.recv())
        .await
        .expect("the subscription stream timed out")
        .expect("the subscription stream closed early")
}

async fn next_event(receiver: &mut mpsc::UnboundedReceiver<HarnessStreamFrame>) -> RunEvent {
    match next_item(receiver).await {
        HarnessStreamFrame {
            item: HarnessStreamItem::Event { event },
            ..
        } => event,
        other => panic!("expected an event, got {other:?}"),
    }
}

#[tokio::test]
async fn create_list_get_round_trip() {
    let server = spawn_server().await;
    let session = session(&server.socket).await;
    let run = create_run(&session, run_request("ship the fix", "key-1"))
        .await
        .unwrap();
    // Intake stores the run as accepted; the queued state arrives with the outbox delivery.
    assert_eq!(run.state, RunState::Accepted);
    server.core.deliver_pending().await.unwrap();
    let list = list_runs(&session).await.unwrap();
    assert_eq!(list.runs.len(), 1);
    assert_eq!(list.runs[0].run.run_id, run.run_id);
    let read = get_run(&session, run.run_id.clone()).await.unwrap();
    assert_eq!(read.run_id, run.run_id);
    assert_eq!(read.state, RunState::Queued);
}

#[tokio::test(flavor = "multi_thread")]
async fn subscribe_forwards_events_then_end() {
    let server = spawn_server().await;
    let session = session(&server.socket).await;
    let client = local_client(&server.socket);
    let run = create_run(&session, run_request("watch this run", "key-2"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        client,
        run.run_id.clone(),
        None,
        Arc::new(Notify::new()),
        1,
        fence(1),
        move |frame| sender.send(frame).is_ok(),
    ));
    // The missing cursor resolves to one snapshot of the retained history.
    match next_item(&mut receiver).await {
        HarnessStreamFrame {
            owner_generation: 1,
            item: HarnessStreamItem::Snapshot { run, events },
        } => {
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
        &session,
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
        &session,
        &run.run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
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
        HarnessStreamFrame {
            owner_generation: 1,
            item: HarnessStreamItem::End {
                last_event_sequence: 4,
            },
        }
    );
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn unsubscribe_stops_forwarding() {
    let server = spawn_server().await;
    let session = session(&server.socket).await;
    let client = local_client(&server.socket);
    let run = create_run(&session, run_request("cancel me", "key-3"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let cancel = Arc::new(Notify::new());
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        client,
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
        &session,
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
    let client = local_client(&socket);
    let error = HarnessCommandError::from(client.connect().await.unwrap_err());
    assert!(matches!(error, HarnessCommandError::HarnessUnavailable));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_issuer_or_subject_is_refused_by_identity() {
    let server = spawn_server().await;
    let session = session(&server.socket).await;
    create_run(&session, run_request("anchor the run", "key-5"))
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
        let error = HarnessCommandError::from(client.connect().await.unwrap_err());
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
    let client = local_client(&server.socket);
    let cancel = Arc::new(Notify::new());
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        client,
        RunId("run-missing".into()),
        None,
        cancel,
        1,
        fence(1),
        move |item| sender.send(item).is_ok(),
    ));
    assert_eq!(
        next_item(&mut receiver).await,
        HarnessStreamFrame {
            owner_generation: 1,
            item: HarnessStreamItem::Error {
                error: HarnessClientError::NotFound,
            },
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
    let session = session(&server.socket).await;
    let client = local_client(&server.socket);
    let run = create_run(&session, run_request("finish early", "key-resume"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    apply(
        &server,
        &session,
        &run.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        &server,
        &session,
        &run.run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        client,
        run.run_id,
        Some(4),
        Arc::new(Notify::new()),
        1,
        fence(1),
        move |item| sender.send(item).is_ok(),
    ));
    assert_eq!(
        next_item(&mut receiver).await,
        HarnessStreamFrame {
            owner_generation: 1,
            item: HarnessStreamItem::End {
                last_event_sequence: 4,
            },
        }
    );
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owner_change_during_enqueue_completes_it_and_stops_the_stream() {
    let server = spawn_server().await;
    let session = session(&server.socket).await;
    let client = local_client(&server.socket);
    let run = create_run(&session, run_request("watch across owners", "key-barrier"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let (generation_tx, changes) = watch::channel(1u64);
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let mut switched = false;
    let task = tokio::spawn(stream_into(
        client,
        run.run_id.clone(),
        None,
        Arc::new(Notify::new()),
        1,
        changes,
        move |frame| {
            // The owner change lands between the fence read and the enqueue: the frame
            // carries the generation it was enqueued under, exactly once.
            if !switched {
                switched = true;
                generation_tx.send_replace(2);
            }
            sender.send(frame).is_ok()
        },
    ));
    let delivered = next_item(&mut receiver).await;
    assert!(matches!(
        delivered,
        HarnessStreamFrame {
            owner_generation: 1,
            item: HarnessStreamItem::Snapshot { .. },
        }
    ));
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
                thread_id: get_run(&session, run.run_id.clone())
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
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fenced_out_subscription_stops_and_the_same_owner_re_registers() {
    let server = spawn_server().await;
    let session = session(&server.socket).await;
    let client = local_client(&server.socket);
    let run = create_run(&session, run_request("watch across owners", "key-fence"))
        .await
        .unwrap();
    server.core.deliver_pending().await.unwrap();
    let (generation_tx, changes) = watch::channel(1u64);
    let cancel = Arc::new(Notify::new());
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        client.clone(),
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
                thread_id: get_run(&session, run.run_id.clone())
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
        &session,
        &run.run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let task = tokio::spawn(stream_into(
        client.clone(),
        run.run_id.clone(),
        Some(4),
        Arc::new(Notify::new()),
        3,
        fence(3),
        move |frame| sender.send(frame).is_ok(),
    ));
    assert_eq!(
        next_item(&mut receiver).await,
        HarnessStreamFrame {
            owner_generation: 3,
            item: HarnessStreamItem::End {
                last_event_sequence: 4,
            },
        }
    );
    task.await.unwrap();
}

/// An identity handshake that parks until the test releases it, plus a counted business
/// route, so a refused operation is observable by absence.
async fn spawn_gated_server(socket: &Path) -> (Arc<Notify>, Arc<Notify>, Arc<AtomicU64>) {
    let arrived = Arc::new(Notify::new());
    let released = Arc::new(Notify::new());
    let runs = Arc::new(AtomicU64::new(0));
    let state = (arrived.clone(), released.clone(), runs.clone());
    type NotifyGateState = (Arc<Notify>, Arc<Notify>, Arc<AtomicU64>);
    let app = Router::new()
        .route(
            "/v3/identity",
            get(|State(state): State<NotifyGateState>| async move {
                state.0.notify_one();
                state.1.notified().await;
                Json(server_identity())
            }),
        )
        .route(
            "/v3/runs",
            get(|State(state): State<NotifyGateState>| async move {
                state.2.fetch_add(1, Ordering::SeqCst);
                Json(serde_json::json!({ "runs": [] }))
            }),
        )
        .with_state(state);
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(serve_unix(listener, app));
    (arrived, released, runs)
}

type GateState = (mpsc::UnboundedSender<()>, Arc<Notify>, Arc<AtomicU64>);

#[tokio::test(flavor = "multi_thread")]
async fn an_operation_admitted_before_the_handshake_is_refused_after_it() {
    let (_directory, socket) = harness_dir("handshake");
    let (arrived, released, runs) = spawn_gated_server(&socket).await;
    let client = local_client(&socket);
    let (generation_tx, changes) = watch::channel(1u64);
    let guard = OwnerGuard {
        generation: 1,
        changes,
    };
    let admission = Arc::new(tokio::sync::RwLock::new(()));
    let task = tokio::spawn(fenced_session(
        guard,
        admission,
        client,
        |session| async move { list_runs(&session).await },
    ));
    // The handshake parks on the gate: the owner flips while it is in flight, and the
    // fence check between the handshake and the request must refuse the operation.
    arrived.notified().await;
    generation_tx.send_replace(2);
    released.notify_one();
    let error = timeout(Duration::from_secs(5), task)
        .await
        .expect("the fenced session kept running")
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, HarnessCommandError::HarnessNotLinked));
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

/// An identity handshake plus a counted run list. `gate_identity` parks the handshake and
/// `gate_runs` parks the business route, each until the test releases it; both routes push
/// one arrival message per written request onto a channel (never coalescing) and count
/// themselves in `runs`.
async fn spawn_gated_runs_server(
    socket: &Path,
    gate_identity: bool,
    gate_runs: bool,
) -> (mpsc::UnboundedReceiver<()>, Arc<Notify>, Arc<AtomicU64>) {
    let (arrivals_tx, arrivals_rx) = mpsc::unbounded_channel();
    let released = Arc::new(Notify::new());
    let runs = Arc::new(AtomicU64::new(0));
    let state = (arrivals_tx, released.clone(), runs.clone());
    let identity = move |State(state): State<GateState>| async move {
        let _ = state.0.send(());
        if gate_identity {
            state.1.notified().await;
        }
        Json(server_identity())
    };
    let runs_route = move |State(state): State<GateState>| async move {
        let _ = state.0.send(());
        if gate_runs {
            state.1.notified().await;
        }
        state.2.fetch_add(1, Ordering::SeqCst);
        Json(serde_json::json!({ "runs": [] }))
    };
    let app = Router::new()
        .route("/v3/identity", get(identity))
        .route("/v3/runs", get(runs_route))
        .with_state(state);
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(serve_unix(listener, app));
    (arrivals_rx, released, runs)
}

/// Bounded wait for one arrival message, so a regression fails instead of hanging.
async fn next_arrival(arrivals: &mut mpsc::UnboundedReceiver<()>) {
    timeout(Duration::from_secs(5), arrivals.recv())
        .await
        .expect("the expected request arrival never appeared")
        .expect("the arrival channel closed");
}
#[tokio::test(flavor = "multi_thread")]
async fn an_in_flight_operation_completes_before_sign_out_advances() {
    let (_directory, socket) = harness_dir("drain");
    let (mut arrivals, released, runs) = spawn_gated_runs_server(&socket, false, true).await;
    let client = local_client(&socket);
    let admission = Arc::new(tokio::sync::RwLock::new(()));
    let (generation_tx, changes) = watch::channel(1u64);
    let guard = OwnerGuard {
        generation: 1,
        changes,
    };
    let task = tokio::spawn(fenced_session(
        guard,
        admission.clone(),
        client,
        |session| async move { list_runs(&session).await },
    ));
    // The request is written and parked on the server; sign-out begins and must wait for
    // it instead of advancing the generation underneath the operation. Both the identity
    // and the run-list arrivals are consumed separately, so a coalesced notification
    // cannot hide one of them.
    next_arrival(&mut arrivals).await;
    next_arrival(&mut arrivals).await;
    let sign_out = tokio::spawn(async move {
        let _write = admission.write().await;
        generation_tx.send_replace(2);
    });
    released.notify_one();
    let reply = timeout(Duration::from_secs(5), task)
        .await
        .expect("the in-flight operation never finished")
        .unwrap()
        .unwrap();
    assert!(reply.runs.is_empty());
    // Sign-out proceeds only after the in-flight request finished.
    timeout(Duration::from_secs(5), sign_out)
        .await
        .expect("sign-out never drained the in-flight operation")
        .unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_out_blocks_a_new_operation_until_it_has_advanced() {
    let (_directory, socket) = harness_dir("block");
    let (_arrivals, _released, runs) = spawn_gated_runs_server(&socket, false, true).await;
    let client = local_client(&socket);
    let admission = Arc::new(tokio::sync::RwLock::new(()));
    let (generation_tx, changes) = watch::channel(1u64);
    let guard = OwnerGuard {
        generation: 1,
        changes,
    };
    // Sign-out begins first: it holds the write side and advances the generation.
    let _sign_out = admission.write().await;
    generation_tx.send_replace(2);
    let task = tokio::spawn(fenced_session(
        guard,
        admission.clone(),
        client,
        |session| async move { list_runs(&session).await },
    ));
    // The operation is admitted only after sign-out completes, sees the advanced
    // generation, and is refused without writing a request.
    drop(_sign_out);
    let error = timeout(Duration::from_secs(5), task)
        .await
        .expect("the blocked operation never finished")
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, HarnessCommandError::HarnessNotLinked));
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn status_decides_staleness_after_the_probe() {
    let (_directory, socket) = harness_dir("status");
    let (mut arrivals, released, runs) = spawn_gated_runs_server(&socket, true, false).await;
    let client = local_client(&socket);
    let admission = Arc::new(tokio::sync::RwLock::new(()));
    let (generation_tx, changes) = watch::channel(1u64);
    let guard = OwnerGuard {
        generation: 1,
        changes,
    };
    let task = tokio::spawn(status_probe(guard, admission.clone(), client));
    // The handshake parks on the gate with no admission side held: the queued sign-out
    // wins and advances, the probe drops the former owner's run list, and staleness is
    // decided after the probe settles.
    next_arrival(&mut arrivals).await;
    let write = timeout(Duration::from_secs(1), admission.write())
        .await
        .expect("the queued sign-out could not start while the handshake held the read side");
    generation_tx.send_replace(2);
    drop(write);
    released.notify_one();
    let status = timeout(Duration::from_secs(5), task)
        .await
        .expect("the status probe never finished")
        .unwrap();
    assert!(!status.configured);
    assert!(!status.reachable);
    assert_eq!(runs.load(Ordering::SeqCst), 0);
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
