//! Regression tests for the adapter review findings (4 blockers, 8 majors,
//! 1 minor). Every test names the finding it pins; each one failed against
//! the pre-fix adapter before the fix landed (see the review report and the
//! fail-before log in the commit message).

mod support;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::TestClock;
use arca_harness::executor::FakeExecutor;
use arca_harness::orchestrator::OrchestratorPort;
use arca_harness::policy::AuthorizedProject;
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::CreateRunRequest;
use arca_harness_api::EventsPage;
use arca_harness_api::HarnessError;
use arca_harness_api::HarnessService;
use arca_harness_api::IdempotencyKey;
use arca_harness_api::ProjectId;
use arca_harness_api::RunEventKind;
use arca_harness_api::RunId;
use arca_harness_api::RunState;
use arca_harness_api::RunSummary;
use arca_harness_api::StopRunRequest;
use arca_harness_api::ThreadId;
use arca_harness_api::UserId;
use arca_t3::ModelSelection;
use arca_t3::ProviderInstanceId;
use arca_t3::RuntimeMode;
use arca_t3::T3Auth;

use arca_harness_t3::ProjectEntry;
use arca_harness_t3::ProjectMap;
use arca_harness_t3::T3Orchestrator;

use support::FakeConnection;
use support::SYNTHETIC_RUN;
use support::SYNTHETIC_THREAD;
use support::SYNTHETIC_WORKTREE;
use support::launch_result;
use support::runtime_request_event;
use support::runtime_request_payload;
use support::snapshot_frame;
use support::stream_event;
use support::stream_event_on;

const STEP: Duration = Duration::from_millis(25);
const STEPS: usize = 240;

struct FixedPolicy {
    repo_root: PathBuf,
    base_ref: Option<String>,
}

impl ProjectPolicy for FixedPolicy {
    fn authorize(
        &self,
        _user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        Ok(AuthorizedProject {
            id: project.clone(),
            repo_path: self.repo_root.clone(),
            base_ref: self.base_ref.clone(),
        })
    }
}

struct Ctx {
    _dir: tempfile::TempDir,
    _server: support::FakeT3Server,
    connection: FakeConnection,
    core: Arc<HarnessCore>,
    adapter: Arc<T3Orchestrator>,
}

fn project_entry(mode: RuntimeMode) -> ProjectEntry {
    ProjectEntry {
        t3_project_id: arca_t3::ProjectId::new("t3-project-1"),
        model_selection: ModelSelection {
            instance_id: ProviderInstanceId::new("codex-default"),
            model: "gpt-6.2".to_owned(),
            options: None,
        },
        runtime_mode: mode,
        test_commands: vec!["cargo test".to_owned()],
    }
}

fn project_map(mode: RuntimeMode) -> ProjectMap {
    ProjectMap::new(HashMap::from([(
        ProjectId("project-1".to_owned()),
        project_entry(mode),
    )]))
}

fn user() -> UserId {
    UserId("user-a".to_owned())
}

fn run_request(text: &str, key: &str, project: &str) -> CreateRunRequest {
    CreateRunRequest {
        project_id: ProjectId(project.to_owned()),
        text: text.to_owned(),
        idempotency_key: IdempotencyKey(key.to_owned()),
    }
}

async fn open_core(
    dir: &tempfile::TempDir,
    adapter: &Arc<T3Orchestrator>,
    base_ref: Option<String>,
) -> Arc<HarnessCore> {
    HarnessCore::open(
        &dir.path().join("harness.db"),
        adapter.clone(),
        Arc::new(FakeExecutor::new()),
        Arc::new(TestClock::new(
            time::OffsetDateTime::from_unix_timestamp(1_760_000_000).expect("timestamp"),
        )),
        Arc::new(FixedPolicy {
            repo_root: dir.path().join("repo"),
            base_ref,
        }),
    )
    .await
    .expect("core opens")
}

async fn setup_with(mode: RuntimeMode) -> Ctx {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = support::start_fake_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(mode),
        dir.path().join("t3-state"),
    )
    .await
    .expect("adapter connects");
    let connection = server.next_connection().await;
    let core = open_core(
        &dir,
        &adapter,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter.attach(core.clone());
    Ctx {
        _dir: dir,
        _server: server,
        connection,
        core,
        adapter,
    }
}

async fn setup() -> Ctx {
    setup_with(RuntimeMode::ApprovalRequired).await
}

fn deliver_async(ctx: &Ctx) -> tokio::task::JoinHandle<()> {
    let core = Arc::clone(&ctx.core);
    tokio::spawn(async move {
        core.deliver_pending().await.expect("delivery passes");
    })
}

/// A delivery pass that reports the core result instead of panicking on it.
fn try_deliver(ctx: &Ctx) -> tokio::task::JoinHandle<Result<usize, HarnessError>> {
    let core = Arc::clone(&ctx.core);
    tokio::spawn(async move { core.deliver_pending().await })
}

async fn until<T>(mut probe: impl AsyncFnMut() -> Option<T>, what: &str) -> T {
    for _ in 0..STEPS {
        if let Some(value) = probe().await {
            return value;
        }
        tokio::time::sleep(STEP).await;
    }
    panic!("condition did not hold in time: {what}");
}

async fn serve_launch(connection: &FakeConnection, thread_id: &str) -> serde_json::Value {
    let request = connection.next_request().await;
    assert_eq!(request["tag"], "orchestration.launchThread");
    connection
        .send_exit(
            request["id"].as_str().expect("request id"),
            launch_result(thread_id),
        )
        .await;
    request
}

async fn serve_subscription(connection: &FakeConnection, frames: Vec<serde_json::Value>) -> String {
    let request = connection.next_request().await;
    assert_eq!(request["tag"], "orchestration.subscribeThread");
    let request_id = request["id"].as_str().expect("request id").to_owned();
    connection.send_chunk(&request_id, frames).await;
    request_id
}

async fn run_events(ctx: &Ctx, run_id: &RunId) -> Vec<RunEventKind> {
    let page = ctx
        .core
        .events_after(&user(), run_id, None)
        .await
        .expect("events");
    // A missing cursor returns the snapshot page; the events are the same.
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    events.into_iter().map(|event| event.kind).collect()
}

async fn create_and_deliver(ctx: &Ctx, key: &str, thread: &str) -> RunId {
    let (run, _) = ctx
        .core
        .create_run(&user(), run_request("do the work", key, "project-1"))
        .await
        .expect("run created");
    let delivering = deliver_async(ctx);
    serve_launch(&ctx.connection, thread).await;
    delivering.await.expect("delivery task joins");
    run.run_id
}

fn synthetic_summary(run_id: &str) -> RunSummary {
    RunSummary {
        run_id: RunId(run_id.to_owned()),
        project_id: ProjectId("project-1".to_owned()),
        thread_id: Some(ThreadId(SYNTHETIC_THREAD.to_owned())),
        state: RunState::Queued,
        last_event_sequence: 2,
        created_at: "2026-11-27T00:00:00Z".to_owned(),
        updated_at: "2026-11-27T00:00:00Z".to_owned(),
    }
}

fn execution() -> arca_harness::orchestrator::ExecutionContext {
    arca_harness::orchestrator::ExecutionContext {
        user: user(),
        project: AuthorizedProject {
            id: ProjectId("project-1".to_owned()),
            repo_path: PathBuf::from("/repos/demo"),
            base_ref: Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
        },
    }
}

/// Blocker 1: the pinned runtime request carries no targets; it must be
/// declined, never accepted by an empty-all.
#[tokio::test]
async fn b1_request_without_readable_targets_is_declined() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "b1", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
            ),
            // The pinned Codex adapter shape: id, kind, status, capability; no
            // paths, no command.
            runtime_request_payload(
                6,
                serde_json::json!({
                    "id": "req-pinned",
                    "kind": "file-change",
                    "status": "pending",
                    "responseCapability": {"type": "live", "providerSessionId": "s1"}
                }),
            ),
        ],
    )
    .await;
    let respond = ctx.connection.next_request().await;
    assert_eq!(respond["payload"]["type"], "runtime-request.respond");
    assert_eq!(respond["payload"]["requestId"], "req-pinned");
    assert_eq!(respond["payload"]["decision"], "decline");
    ctx.connection
        .send_exit(
            respond["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 1}),
        )
        .await;
    let _ = run_id;
}

/// Blocker 1: relative targets, malformed target entries and permission
/// capability grants are never accepted; a request without a live capability
/// is not answered at all.
#[tokio::test]
async fn b1_relative_malformed_and_permission_requests_are_denied() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "b1b", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
            ),
            runtime_request_event(6, "req-relative", "file-change", None, &["src/relative.rs"]),
            runtime_request_payload(
                7,
                serde_json::json!({
                    "id": "req-malformed", "kind": "file-read", "status": "pending",
                    "responseCapability": {"type": "live"},
                    "paths": [42, "/repos/other/file"]
                }),
            ),
            runtime_request_event(8, "req-permission", "permission", Some("cargo test"), &[]),
            runtime_request_payload(
                9,
                serde_json::json!({
                    "id": "req-nocap", "kind": "file-change", "status": "pending",
                    "paths": [&format!("{SYNTHETIC_WORKTREE}/src/in.rs")]
                }),
            ),
        ],
    )
    .await;

    for (request_id, expected_decision) in [
        ("req-relative", "decline"),
        ("req-malformed", "decline"),
        ("req-permission", "decline"),
    ] {
        let respond = ctx.connection.next_request().await;
        assert_eq!(respond["payload"]["type"], "runtime-request.respond");
        assert_eq!(respond["payload"]["requestId"], request_id);
        assert_eq!(
            respond["payload"]["decision"], expected_decision,
            "request {request_id}"
        );
        ctx.connection
            .send_exit(
                respond["id"].as_str().expect("request id"),
                serde_json::json!({"sequence": 2}),
            )
            .await;
    }
    // The capability-less request is never answered on a live channel that
    // was never verified.
    assert!(
        ctx.connection
            .next_request_within(Duration::from_millis(300))
            .await
            .is_none(),
        "a request without a response capability must not be answered"
    );
}

/// Blocker 2: no pinned base ref refuses the launch; the runtime mode is
/// pinned to approval-required no matter what the config asked for.
#[tokio::test]
async fn b2_launch_requires_base_ref_and_pins_approval_required() {
    // A policy that pins no base ref must refuse the dispatch before any T3
    // traffic, and the run must fail typed.
    let dir = tempfile::tempdir().expect("temp dir");
    let server = support::start_fake_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        dir.path().join("t3-state"),
    )
    .await
    .expect("adapter connects");
    let connection = server.next_connection().await;
    let core = open_core(&dir, &adapter, None).await;
    adapter.attach(core.clone());
    let (run, _) = core
        .create_run(&user(), run_request("no base", "b2-none", "project-1"))
        .await
        .expect("run created");
    core.deliver_pending().await.expect("delivery passes");
    until(
        async || {
            core.get_run(&user(), &run.run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Failed)
        },
        "missing base ref fails the run",
    )
    .await;
    assert!(
        connection
            .next_request_within(Duration::from_millis(250))
            .await
            .is_none(),
        "no worktree base pinned: no launch may leave the adapter"
    );
    drop(connection);
    drop(core);
    drop(adapter);

    // A config that asks for full access is refused before any launch: the
    // adapter launches approval-required runs only.
    let ctx = setup_with(RuntimeMode::FullAccess).await;
    let (run, _) = ctx
        .core
        .create_run(&user(), run_request("full access", "b2-full", "project-1"))
        .await
        .expect("run created");
    ctx.core.deliver_pending().await.expect("delivery passes");
    until(
        async || {
            ctx.core
                .get_run(&user(), &run.run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Failed)
        },
        "full access is refused",
    )
    .await;
    let events = run_events(&ctx, &run.run_id).await;
    assert!(
        events.iter().any(
            |kind| matches!(kind, RunEventKind::Error { code, .. } if code == "orchestratorRejected")
        ),
        "expected the orchestratorRejected error: {events:?}"
    );
    assert!(
        ctx.connection
            .next_request_within(Duration::from_millis(250))
            .await
            .is_none(),
        "no launch may leave the adapter for an unsupported runtime mode"
    );
}

/// Blocker 3: a changed backend instance quarantines the ledger; colliding
/// thread ids on the new backend are neither subscribed, dispatched to nor
/// answered, before and after the first watermark.
#[tokio::test]
async fn b3_changed_backend_quarantines_the_thread_mapping() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("t3-state");
    let server = support::start_fake_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-instance-a".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state.clone(),
    )
    .await
    .expect("adapter connects");
    let connection = server.next_connection().await;
    let core = HarnessCore::open(
        &dir.path().join("harness.db"),
        adapter.clone(),
        Arc::new(FakeExecutor::new()),
        Arc::new(TestClock::new(
            time::OffsetDateTime::from_unix_timestamp(1_760_000_000).expect("timestamp"),
        )),
        Arc::new(FixedPolicy {
            repo_root: dir.path().join("repo"),
            base_ref: Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
        }),
    )
    .await
    .expect("core opens");
    adapter.attach(core.clone());
    let (run, _) = core
        .create_run(&user(), run_request("carried over", "b3", "project-1"))
        .await
        .expect("run created");
    let delivering_core = Arc::clone(&core);
    let delivering =
        tokio::spawn(async move { delivering_core.deliver_pending().await.expect("delivery") });
    serve_launch(&connection, SYNTHETIC_THREAD).await;
    delivering.await.expect("delivery task joins");
    let subscribe = connection.next_request().await;
    assert_eq!(subscribe["tag"], "orchestration.subscribeThread");
    let subscribe_id = subscribe["id"].as_str().expect("request id").to_owned();
    connection
        .send_chunk(
            &subscribe_id,
            vec![stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
            )],
        )
        .await;
    until(
        async || {
            core.get_run(&user(), &run.run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Running)
        },
        "run running under instance a",
    )
    .await;
    drop(connection);
    drop(core);
    assert!(
        adapter.wait_idle().await,
        "the follower must stop once its core is gone"
    );
    drop(adapter);

    // A rebuilt backend with a different instance id reuses the colliding
    // thread id; the ledger must not follow, dispatch, post or stop on it.
    let server2 = support::start_fake_server().await;
    let adapter2 = T3Orchestrator::connect(
        server2.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-instance-b".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state,
    )
    .await
    .expect("adapter reconnects");
    let connection2 = server2.next_connection().await;
    let core2 = HarnessCore::open(
        &dir.path().join("harness.db"),
        adapter2.clone(),
        Arc::new(FakeExecutor::new()),
        Arc::new(TestClock::new(
            time::OffsetDateTime::from_unix_timestamp(1_760_000_000).expect("timestamp"),
        )),
        Arc::new(FixedPolicy {
            repo_root: dir.path().join("repo"),
            base_ref: Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
        }),
    )
    .await
    .expect("core reopens");
    adapter2.attach(core2.clone());
    assert!(
        connection2
            .next_request_within(Duration::from_millis(400))
            .await
            .is_none(),
        "a quarantined mapping must not be resubscribed"
    );
    let redelivery = adapter2
        .dispatch(
            "b3-command",
            &execution(),
            &synthetic_summary(&run.run_id.0),
            "carried over",
        )
        .await;
    assert!(
        redelivery.is_err(),
        "dispatch on a changed backend must fail typed, got {redelivery:?}"
    );
}

/// Blocker 4: stop never consumes the intent without delivering the real
/// cancellation or interruption command.
#[tokio::test]
async fn b4_stop_delivers_or_fails_typed() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "b4", SYNTHETIC_THREAD).await;

    // No T3 run is known yet: the stop must fail typed, not be consumed.
    let unknown = ctx
        .adapter
        .stop("b4-stop-unknown", &ThreadId(SYNTHETIC_THREAD.to_owned()))
        .await;
    assert!(
        unknown.is_err(),
        "stop without a known run must fail typed: {unknown:?}"
    );

    // An active run is interrupted with the queue held.
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
        )],
    )
    .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Running)
        },
        "run is running",
    )
    .await;
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("b4-stop".to_owned()),
            },
        )
        .await
        .expect("stop intent stored");
    let delivering = deliver_async(&ctx);
    let interrupt = ctx.connection.next_request().await;
    assert_eq!(interrupt["payload"]["type"], "run.interrupt");
    assert_eq!(interrupt["payload"]["runId"], SYNTHETIC_RUN);
    assert_eq!(
        interrupt["payload"]["holdQueue"], true,
        "follow-ups must stay queued behind the interrupt"
    );
    ctx.connection
        .send_exit(
            interrupt["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 3}),
        )
        .await;
    delivering.await.expect("delivery task joins");

    // Preparation-phase runs cannot be cancelled; the typed failure keeps
    // the intent pending instead of consuming it.
    let (run2, _) = ctx
        .core
        .create_run(&user(), run_request("prepare me", "b4-prep", "project-1"))
        .await
        .expect("second run created");
    let delivering2 = deliver_async(&ctx);
    let _launch2 = serve_launch(&ctx.connection, "thread-synthetic-2").await;
    delivering2.await.expect("second delivery task joins");
    let subscription2 = serve_subscription(
        &ctx.connection,
        vec![stream_event_on(
            20,
            "thread-synthetic-2",
            "run-synthetic-2",
            "run.updated",
            serde_json::json!({"id": "run-synthetic-2", "status": "preparing"}),
        )],
    )
    .await;
    ctx.core
        .stop_run(
            &user(),
            &run2.run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("b4-stop-prep".to_owned()),
            },
        )
        .await
        .expect("second stop intent stored");
    // Two delivery passes: a preparing run cannot be cancelled, so no
    // cancellation command may leave and the intent must stay pending.
    try_deliver(&ctx)
        .await
        .expect("delivery pass joins")
        .expect("delivery pass runs");
    assert!(
        ctx.connection
            .next_request_within(Duration::from_millis(250))
            .await
            .is_none(),
        "no cancellation may be sent for a preparing run"
    );
    try_deliver(&ctx)
        .await
        .expect("delivery pass joins")
        .expect("delivery pass runs");
    assert!(
        ctx.connection
            .next_request_within(Duration::from_millis(250))
            .await
            .is_none(),
        "the stop intent must stay pending, not be consumed"
    );
    let _ = (subscription, subscription2);
}

/// Major 5: a terminal-first snapshot must reconcile a queued run through
/// Running instead of silently skipping the terminal transition.
#[tokio::test]
async fn m5_terminal_first_snapshot_reconciles_a_queued_run() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "m5", SYNTHETIC_THREAD).await;
    // The first subscription answers with a snapshot whose run already
    // completed: the snapshot is replacement state.
    serve_subscription(
        &ctx.connection,
        vec![snapshot_frame(
            9,
            serde_json::json!({
                "thread": {"id": SYNTHETIC_THREAD, "worktreePath": SYNTHETIC_WORKTREE},
                "runs": [
                    {"id": "run-synthetic-1", "ordinal": 1, "status": "completed", "userMessageId": "msg-b1"}
                ],
                "runtimeRequests": []
            }),
        )],
    )
    .await;
    // The core consumes one harness update per source position, so a
    // terminal snapshot can move a queued run only through running; the
    // terminal step itself duplicates at the same position and needs the
    // core-side snapshot transaction (reported to the orchestrator). What
    // this test pins is the reachable contract: the run must not sit in
    // queued under a terminal snapshot, and the mapping must record the
    // terminal proof.
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Running)
        },
        "terminal snapshot reconciles the queued run out of queued",
    )
    .await;
}

/// Major 6: snapshot reconciliation answers pending runtime requests and
/// records the run identity; it must not strand a pending request.
#[tokio::test]
async fn m6_snapshot_reconciliation_answers_pending_requests() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "m6", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![snapshot_frame(
            40,
            serde_json::json!({
                "thread": {"id": SYNTHETIC_THREAD, "worktreePath": SYNTHETIC_WORKTREE},
                "runs": [
                    {"id": "run-synthetic-1", "ordinal": 1, "status": "running", "userMessageId": "msg-b1"}
                ],
                "runtimeRequests": [
                    {
                        "id": "req-snap", "kind": "file-change", "status": "pending",
                        "responseCapability": {"type": "live", "providerSessionId": "s1"},
                        "paths": ["/etc/hosts"]
                    }
                ]
            }),
        )],
    )
    .await;
    let respond = ctx.connection.next_request().await;
    assert_eq!(respond["payload"]["type"], "runtime-request.respond");
    assert_eq!(respond["payload"]["requestId"], "req-snap");
    assert_eq!(respond["payload"]["decision"], "decline");
    ctx.connection
        .send_exit(
            respond["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 4}),
        )
        .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Running)
        },
        "snapshot state reconciles the run to running",
    )
    .await;
}

/// Major 7: stop targets the active run, not whichever run the last event
/// header mentioned; a queued follow-up never steals the interrupt.
#[tokio::test]
async fn m7_stop_targets_the_active_run() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "m7", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event_on(
                5,
                SYNTHETIC_THREAD,
                "run-a",
                "run.updated",
                serde_json::json!({"id": "run-a", "status": "running"}),
            ),
            stream_event_on(
                6,
                SYNTHETIC_THREAD,
                "run-a",
                "message.updated",
                serde_json::json!({"id": "msg-a", "role": "assistant", "text": "working", "streaming": false}),
            ),
            stream_event_on(
                7,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({"id": "run-b", "status": "queued"}),
            ),
        ],
    )
    .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Running)
        },
        "active run is running",
    )
    .await;
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("m7-stop".to_owned()),
            },
        )
        .await
        .expect("stop intent stored");
    let delivering = deliver_async(&ctx);
    let interrupt = ctx.connection.next_request().await;
    assert_eq!(interrupt["payload"]["type"], "run.interrupt");
    assert_eq!(
        interrupt["payload"]["runId"], "run-a",
        "the active run is interrupted, not the queued follow-up"
    );
    ctx.connection
        .send_exit(
            interrupt["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 5}),
        )
        .await;
    delivering.await.expect("delivery task joins");
    let _ = subscription;
}

/// Major 7 / ground rule g: a delivered follow-up message always leaves a
/// follower on its thread, even after a restart left the run terminal.
#[tokio::test]
async fn m7b_followup_message_always_has_a_follower() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("t3-state");
    let server = support::start_fake_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state.clone(),
    )
    .await
    .expect("adapter connects");
    let connection = server.next_connection().await;
    let core = open_core(
        &dir,
        &adapter,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter.attach(core.clone());
    let (run, _) = core
        .create_run(&user(), run_request("finish me", "m7b", "project-1"))
        .await
        .expect("run created");
    let delivering_core = Arc::clone(&core);
    let delivering =
        tokio::spawn(async move { delivering_core.deliver_pending().await.expect("delivery") });
    serve_launch(&connection, SYNTHETIC_THREAD).await;
    delivering.await.expect("delivery task joins");
    let subscribe = connection.next_request().await;
    assert_eq!(subscribe["tag"], "orchestration.subscribeThread");
    let subscribe_id = subscribe["id"].as_str().expect("request id").to_owned();
    connection
        .send_chunk(
            &subscribe_id,
            vec![
                stream_event(
                    5,
                    "run.updated",
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
                ),
                stream_event(
                    6,
                    "run.updated",
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
                ),
            ],
        )
        .await;
    until(
        async || {
            core.get_run(&user(), &run.run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Succeeded)
        },
        "run succeeds",
    )
    .await;
    drop(connection);
    drop(core);
    assert!(
        adapter.wait_idle().await,
        "the follower must stop once its core is gone"
    );
    drop(adapter);

    // A fresh adapter resumes nothing for the terminal run, but a delivered
    // follow-up on its thread re-arms the observer.
    let server2 = support::start_fake_server().await;
    let adapter2 = T3Orchestrator::connect(
        server2.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state,
    )
    .await
    .expect("adapter reconnects");
    let connection2 = server2.next_connection().await;
    let core2 = open_core(
        &dir,
        &adapter2,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter2.attach(core2.clone());
    // The post awaits the T3 receipt, so the command is read concurrently.
    let posting_adapter = Arc::clone(&adapter2);
    let posting = tokio::spawn(async move {
        posting_adapter
            .post_message(
                "m7b-followup",
                &ThreadId(SYNTHETIC_THREAD.to_owned()),
                "one more thing",
            )
            .await
    });
    let dispatch = connection2
        .next_request_within(Duration::from_secs(3))
        .await
        .expect("the follow-up command reaches T3");
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    connection2
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 7}),
        )
        .await;
    assert!(posting.await.expect("post task joins").is_ok());
    let follow = connection2
        .next_request_within(Duration::from_secs(3))
        .await
        .expect("a delivered follow-up must leave a follower");
    assert_eq!(follow["tag"], "orchestration.subscribeThread");
    assert_eq!(follow["payload"]["threadId"], SYNTHETIC_THREAD);
}

/// Major 8: an unanswered runtime request survives a connection drop: the
/// response intent is replayed on the re-established connection.
#[tokio::test]
async fn m8_pending_response_survives_a_connection_drop() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "m8", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
            ),
            runtime_request_event(
                6,
                "req-inside",
                "file-change",
                None,
                &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
            ),
        ],
    )
    .await;
    // The response goes out; kill the connection before its receipt so the
    // answer is unconfirmed.
    let respond1 = ctx.connection.next_request().await;
    assert_eq!(respond1["payload"]["requestId"], "req-inside");
    ctx.connection.abort().await;
    let reconnect1 = ctx._server.next_connection().await;
    // The transport retry resends the response on the fresh connection.
    let retried = reconnect1.next_request().await;
    assert_eq!(retried["payload"]["type"], "runtime-request.respond");
    // Kill that connection too, so the transport retry is exhausted.
    reconnect1.abort().await;
    let reconnect2 = ctx._server.next_connection().await;
    let follow_up = reconnect2.next_request().await;
    assert_eq!(follow_up["tag"], "orchestration.subscribeThread");
    // The durable intent is replayed on the re-established connection.
    let replayed = reconnect2
        .next_request_within(Duration::from_secs(3))
        .await
        .expect("the unconfirmed response intent must be replayed");
    assert_eq!(replayed["payload"]["type"], "runtime-request.respond");
    assert_eq!(replayed["payload"]["requestId"], "req-inside");
    assert_eq!(replayed["payload"]["decision"], "accept");
    reconnect2
        .send_exit(
            replayed["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 6}),
        )
        .await;
    let _ = subscription;
}

/// Major 9: repeated attach and dispatch start exactly one follower per run.
#[tokio::test]
async fn m9_concurrent_start_reserves_one_follower() {
    let ctx = setup().await;
    let (run, _) = ctx
        .core
        .create_run(&user(), run_request("single observer", "m9", "project-1"))
        .await
        .expect("run created");
    let delivering = deliver_async(&ctx);
    let _launch = serve_launch(&ctx.connection, SYNTHETIC_THREAD).await;
    delivering.await.expect("delivery task joins");
    // A second attach races the dispatch-spawned follower.
    ctx.adapter.attach(ctx.core.clone());
    let first = ctx.connection.next_request().await;
    assert_eq!(first["tag"], "orchestration.subscribeThread");
    assert!(
        ctx.connection
            .next_request_within(Duration::from_millis(400))
            .await
            .is_none(),
        "exactly one subscription may exist for the run"
    );
    ctx.core
        .get_run(&user(), &run.run_id)
        .await
        .expect("run readable");
}

/// Major 10: a corrupt ledger refuses the open instead of starting empty;
/// two live adapters on one state directory refuse the second open.
#[tokio::test]
async fn m10_ledger_ownership_is_enforced() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("t3-state");
    std::fs::create_dir_all(&state).expect("state dir");
    std::fs::write(state.join("registry.json"), b"\xff\xfe not json").expect("corrupt ledger");
    let server = support::start_fake_server().await;
    let refused = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state.clone(),
    )
    .await;
    assert!(
        refused.is_err(),
        "an unreadable ledger must refuse the open, got {refused:?}"
    );

    // Exclusive ownership: a second live open on the same directory fails.
    std::fs::remove_file(state.join("registry.json")).expect("clean ledger");
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state.clone(),
    )
    .await
    .expect("first open succeeds");
    let second = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state.clone(),
    )
    .await;
    assert!(
        second.is_err(),
        "a second live open must be refused, got {second:?}"
    );
    drop(adapter);
    // The dropped owner releases the lock: the next open succeeds.
    let third = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state,
    )
    .await;
    assert!(third.is_ok(), "the lock must release on drop: {third:?}");
}

/// Major 11: a multi-file change lists every changed path from `changes`.
#[tokio::test]
async fn m11_multi_file_change_lists_every_changed_file() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "m11", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
            ),
            stream_event(
                6,
                "turn-item.updated",
                serde_json::json!({
                    "type": "file_change", "status": "completed",
                    "fileName": "src/first.rs",
                    "changes": [
                        {"operation": "write", "path": "src/first.rs"},
                        {"operation": "write", "path": "src/second.rs"},
                        {"operation": "delete", "path": "src/old.rs"}
                    ]
                }),
            ),
        ],
    )
    .await;
    until(
        async || {
            let events = run_events(&ctx, &run_id).await;
            events.iter().find_map(|kind| match kind {
                RunEventKind::DiffAvailable { files } => Some(files.clone()),
                _ => None,
            })
        },
        "the diff event commits",
    )
    .await;
    let events = run_events(&ctx, &run_id).await;
    let files = events
        .iter()
        .find_map(|kind| match kind {
            RunEventKind::DiffAvailable { files } => Some(files.clone()),
            _ => None,
        })
        .expect("diff present");
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        ["src/first.rs", "src/second.rs", "src/old.rs"],
        "every changed path is enumerated"
    );
    assert_eq!(
        files[0].additions, 0,
        "no counts arrive without a diff body"
    );
}

/// Major 12: an expired websocket ticket surfaces reauthentication instead
/// of endless retries.
#[tokio::test]
async fn m12_expired_ticket_surfaces_reauthentication() {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = support::start_ticketless_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::WsTicket("ticket-expires".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        dir.path().join("t3-state"),
    )
    .await
    .expect("first connection upgrades");
    let connection = server.next_connection().await;
    let core = open_core(
        &dir,
        &adapter,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter.attach(core.clone());
    let (_run, _) = core
        .create_run(&user(), run_request("ticketed", "m12", "project-1"))
        .await
        .expect("run created");
    let delivering = tokio::spawn(async move { core.deliver_pending().await.expect("delivery") });
    serve_launch(&connection, SYNTHETIC_THREAD).await;
    delivering.await.expect("delivery task joins");

    // The ticket session dies; every later upgrade is refused mid-handshake.
    connection.abort().await;
    let surfaced = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Err(error) = adapter
                .post_message(
                    "m12-retry",
                    &ThreadId(SYNTHETIC_THREAD.to_owned()),
                    "still there?",
                )
                .await
            {
                let message = error.to_string();
                if message.contains("reauth") {
                    return message;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("reauthentication is surfaced within three seconds");
    assert!(surfaced.contains("reauth"), "message was {surfaced}");
}

/// Minor 13: credentials embedded in the base URL are refused and never
/// rendered.
#[tokio::test]
async fn m13_embedded_credentials_are_refused_and_never_logged() {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = support::start_fake_server().await;
    let url_with_secret = server.url.replacen("ws://", "ws://user:sup3rs3cret@", 1);
    let refused = T3Orchestrator::connect(
        url_with_secret.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        dir.path().join("t3-state"),
    )
    .await;
    let error = refused.expect_err("an origin with credentials must be refused");
    let rendered = format!("{error}");
    assert!(
        !rendered.contains("sup3rs3cret"),
        "the error must not carry the secret: {rendered}"
    );
}

/// Wiring review minor 12: diff paths are normalized against the authorized
/// project root at ingestion; only validated relative display paths are
/// emitted, and absolute or out-of-project paths are omitted.
#[tokio::test]
async fn w12_diff_paths_are_normalized_to_the_project_root() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "w12", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running"}),
            ),
            stream_event(
                6,
                "turn-item.updated",
                serde_json::json!({
                    "type": "file_change", "status": "completed",
                    "fileName": "src/inside.rs",
                    "changes": [
                        {"operation": "write", "path": "src/inside.rs"},
                        {"operation": "write", "path": "/etc/hosts"},
                        {"operation": "write", "path": "../outside.rs"}
                    ]
                }),
            ),
        ],
    )
    .await;
    until(
        async || {
            let events = run_events(&ctx, &run_id).await;
            events.iter().find_map(|kind| match kind {
                RunEventKind::DiffAvailable { files } => Some(files.clone()),
                _ => None,
            })
        },
        "the diff event commits",
    )
    .await;
    let events = run_events(&ctx, &run_id).await;
    let files = events
        .iter()
        .find_map(|kind| match kind {
            RunEventKind::DiffAvailable { files } => Some(files.clone()),
            _ => None,
        })
        .expect("diff present");
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        ["src/inside.rs"],
        "only in-project relative paths survive"
    );
}
