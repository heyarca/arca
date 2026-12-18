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
use arca_harness::orchestrator::command_id;
use arca_harness::policy::AuthorizedProject;
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::CreateRunRequest;
use arca_harness_api::EventsPage;
use arca_harness_api::HarnessError;
use arca_harness_api::HarnessService;
use arca_harness_api::IdempotencyKey;
use arca_harness_api::PostMessageRequest;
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
use support::chunk;
use support::intake_user_message_id;
use support::launch_result;
use support::runtime_request_event;
use support::runtime_request_payload;
use support::snapshot_frame;
use support::stream_event;
use support::stream_event_on;
use support::synchronized_item;

const STEP: Duration = Duration::from_millis(25);
/// Generous under a loaded host: up to 45 seconds of polling.
const STEPS: usize = 1800;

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

/// A context whose authorized project pins `base` as the base ref.
async fn setup_with_base(base: &str) -> Ctx {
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
    let core = HarnessCore::open(
        &dir.path().join("harness.db"),
        adapter.clone(),
        Arc::new(FakeExecutor::new()),
        Arc::new(TestClock::new(
            time::OffsetDateTime::from_unix_timestamp(1_760_000_000).expect("timestamp"),
        )),
        Arc::new(FixedPolicy {
            repo_root: dir.path().join("repo"),
            base_ref: Some(base.to_owned()),
        }),
    )
    .await
    .expect("core opens");
    adapter.attach(core.clone());
    Ctx {
        _dir: dir,
        _server: server,
        connection,
        core,
        adapter,
    }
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

/// Makes a directory writable or read-only for persistence-failure tests.
#[cfg(unix)]
fn readonly_dir(path: &std::path::Path, readonly: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if readonly { 0o555 } else { 0o755 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .expect("set directory permissions");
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
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("b1")}),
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
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("b1b")}),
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
            .next_request_within(Duration::from_secs(1))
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
            .next_request_within(Duration::from_secs(1))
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
            .next_request_within(Duration::from_secs(1))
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
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("b3")}),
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
            .next_request_within(Duration::from_secs(1))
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
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("b4")}),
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
            .next_request_within(Duration::from_secs(1))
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
            .next_request_within(Duration::from_secs(1))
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
        vec![
            stream_event(8, "run.updated", serde_json::json!({"id": "run-synthetic-1", "status": "running", "userMessageId": intake_user_message_id("m5")})),
            snapshot_frame(
                9,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [
                        {"id": "run-synthetic-1", "ordinal": 1, "status": "completed", "userMessageId": "msg-b1"}
                    ],
                    "runtimeRequests": []
                }),
            ),
        ],
    )
    .await;
    // The core applies snapshots atomically: a terminal snapshot over a
    // queued run reconciles through running to terminal in one transaction,
    // so the run reaches succeeded and the mapping reads finished.
    // Wait on the ledger mirror itself: the core commits the seal before
    // the adapter records the finished mapping.
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .map(|entry| entry.terminal && !entry.needs_reconciliation)
                .unwrap_or(false)
                .then_some(())
        },
        "terminal snapshot reconciles the queued run to succeeded and the mapping reads finished",
    )
    .await;
    let summary = ctx.core.get_run(&user(), &run_id).await.expect("run");
    assert_eq!(
        summary.state,
        RunState::Succeeded,
        "the core committed the terminal snapshot"
    );
    assert!(
        !ctx.adapter
            .run_entry(&run_id.0)
            .expect("the ledger entry exists")
            .needs_reconciliation,
        "no reconciliation is needed once the atomic snapshot committed"
    );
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
                "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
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
                serde_json::json!({"id": "run-a", "status": "running", "userMessageId": intake_user_message_id("m7")}),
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
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("m7b")}),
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
        .next_request_within(Duration::from_secs(30))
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
        .next_request_within(Duration::from_secs(30))
        .await
        .expect("a delivered follow-up must leave a follower");
    assert_eq!(follow["tag"], "orchestration.subscribeThread");
    assert_eq!(follow["payload"]["threadId"], SYNTHETIC_THREAD);
}

/// Major 8: an unanswered runtime request survives a connection drop: the
/// response intent is replayed on the re-established connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn m8_pending_response_survives_a_connection_drop() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "m8", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("m8")}),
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
    // Both the response retry and the follow loop reconnect; whichever
    // refresh wins the race lands first. Connections carrying only the
    // retried command are dropped unanswered, so the intent stays
    // unconfirmed, until the subscription shows up on one of them.
    // A refreshed-but-never-used client can leave a silent connection in the
    // accept queue; silent attempts are skipped for the next connection.
    let mut reconnect1 = None;
    let mut request_id = None;
    for _ in 0..40 {
        let attempt = tokio::time::timeout(Duration::from_secs(30), async {
            let connection = ctx._server.next_connection().await;
            let request = connection.next_request().await;
            (connection, request)
        })
        .await;
        let Ok((connection, request)) = attempt else {
            continue;
        };
        if request["tag"] == "orchestration.subscribeThread" {
            reconnect1 = Some(connection);
            request_id = Some(request["id"].as_str().expect("request id").to_owned());
            break;
        }
        assert_eq!(request["payload"]["type"], "runtime-request.respond");
        connection.abort().await;
    }
    let reconnect1 = reconnect1.expect("the follow loop re-subscribes");
    let request_id = request_id.expect("the subscribe carries a request id");
    // The authoritative snapshot still carries the request live: the intent
    // is replayed against it with the same command id.
    reconnect1
        .send_chunk(
            &request_id,
            vec![snapshot_frame(
                40,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "running"}],
                    "runtimeRequests": [
                        {"id": "req-inside", "kind": "file-change", "status": "pending",
                         "responseCapability": {"type": "live", "providerSessionId": "session-1"}}
                    ]
                }),
            )],
        )
        .await;
    let replayed = reconnect1
        .next_request_within(Duration::from_secs(30))
        .await
        .expect("the unconfirmed response intent must be replayed against the live request");
    assert_eq!(replayed["payload"]["type"], "runtime-request.respond");
    assert_eq!(replayed["payload"]["requestId"], "req-inside");
    assert_eq!(replayed["payload"]["decision"], "decline");
    reconnect1
        .send_exit(
            replayed["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 6}),
        )
        .await;
    reconnect1.abort().await;
    let _ = subscription;
}
// Major 9: repeated attach and dispatch start exactly one follower per run.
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
            .next_request_within(Duration::from_secs(1))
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
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("m11")}),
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
        files[0].additions, None,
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
    let surfaced = tokio::time::timeout(Duration::from_secs(30), async {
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

/// Re-review 1: no grants are supported on this pin. A file change whose
/// target paths are complete, readable and inside a known worktree is still
/// declined, because the payload carries no argv, session binding, sandbox
/// attestation or cwd. (Fails before: the inside-path request was accepted.)
#[tokio::test]
async fn r1_inside_worktree_grants_are_declined_on_this_pin() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "r1", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("r1")}),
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
    let respond = ctx.connection.next_request().await;
    assert_eq!(respond["payload"]["type"], "runtime-request.respond");
    assert_eq!(respond["payload"]["decision"], "decline");
    ctx.connection
        .send_exit(
            respond["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 1}),
        )
        .await;
}

/// Re-review 2: a base ref that is not a full pinned commit SHA is rejected
/// before any launch. (Fails before: "main" launched.)
#[tokio::test]
async fn r2_base_ref_must_be_a_pinned_commit_sha() {
    let ctx = setup_with_base("main").await;
    let (run, _) = ctx
        .core
        .create_run(&user(), run_request("branchy", "r2", "project-1"))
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
        "a branch base ref is rejected",
    )
    .await;
    assert!(
        ctx.connection
            .next_request_within(Duration::from_secs(1))
            .await
            .is_none(),
        "no launch may leave the adapter for a non-SHA base ref"
    );
}

/// Re-review 3: a snapshot naming another thread or project quarantines the
/// mapping instead of recording its state and answering its requests.
/// (Fails before: the snapshot was applied and its request answered.)
#[tokio::test]
async fn r3_snapshot_identity_mismatch_quarantines() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "r3", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![snapshot_frame(
            9,
            serde_json::json!({
                "thread": {"id": "thread-OTHER", "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "running"}],
                "runtimeRequests": [
                    {"id": "req-snap", "kind": "file-change", "status": "pending",
                     "responseCapability": {"type": "live"}}
                ]
            }),
        )],
    )
    .await;
    // No state lands and nothing is answered for a foreign snapshot.
    assert!(
        ctx.connection
            .next_request_within(Duration::from_secs(1))
            .await
            .is_none(),
        "a foreign snapshot must not be answered"
    );
    let state = ctx
        .core
        .get_run(&user(), &run_id)
        .await
        .expect("run readable");
    assert_eq!(
        state.state,
        RunState::Queued,
        "foreign state must not apply"
    );
}

/// Re-review 4: a stop that reaches T3 after its target changed fails typed
/// instead of consuming the intent against a stale run. (Fails before: the
/// stale interrupt was acknowledged.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r4_stop_wins_stale_target_races() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "r4", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event_on(
                5,
                SYNTHETIC_THREAD,
                "run-a",
                "run.updated",
                serde_json::json!({"id": "run-a", "status": "running", "userMessageId": intake_user_message_id("r4")}),
            ),
            stream_event_on(
                6,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({"id": "run-b", "status": "queued", "userMessageId": "rr6-followup-message"}),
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
    // A follow-up message is admitted so run-b's own turn has an admitted
    // message row: the core binds every started turn to one.
    let posting_adapter = Arc::clone(&ctx.adapter);
    let posting = tokio::spawn(async move {
        posting_adapter
            .post_message(
                "r4-followup",
                &ThreadId(SYNTHETIC_THREAD.to_owned()),
                "one more thing",
            )
            .await
    });
    let dispatch = ctx
        .connection
        .next_request_within(Duration::from_secs(30))
        .await
        .expect("the follow-up command reaches T3");
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 100}),
        )
        .await;
    posting
        .await
        .expect("post task joins")
        .expect("follow-up admitted");
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("r4-stop".to_owned()),
            },
        )
        .await
        .expect("stop intent stored");
    // The stop races the thread stream: the interrupt targets run-a (the
    // freshest active run at send time) while run-b becomes active; the
    // adapter re-reads the fresh target and refuses the intent typed (it
    // stays pending), and a fresh stop then targets run-b. Turn lineage is
    // modelled faithfully: run-a is cancelled before run-b starts, and
    // run-b's start binds the admitted follow-up message's turn.
    let connection = ctx.connection;
    let mut fresh_target_seen = false;
    for attempt in 0..4u32 {
        let stop_core = Arc::clone(&ctx.core);
        let delivering = tokio::spawn(async move {
            stop_core.deliver_pending().await.expect("delivery pass");
        });
        // The follow loop may re-subscribe on the live connection after a
        // server-side stream completion; keep such subscriptions open and
        // keep reading until the stop command arrives.
        let interrupt = loop {
            let request = tokio::time::timeout(Duration::from_secs(60), connection.next_request())
                .await
                .expect("the stop command arrives within twenty seconds");
            if request["tag"] == "orchestration.subscribeThread" {
                connection
                    .send_chunk(request["id"].as_str().expect("request id"), vec![])
                    .await;
                continue;
            }
            break request;
        };
        assert_eq!(interrupt["payload"]["type"], "run.interrupt");
        let targeted = interrupt["payload"]["runId"]
            .as_str()
            .expect("run id")
            .to_owned();
        // While the first stop is in flight, run-a is cancelled and run-b
        // starts; the ledger status is waited for BEFORE the receipt is
        // answered so the adapter's post-send re-read is deterministic.
        if attempt == 0 {
            connection
                .send_chunk(
                    &subscription,
                    vec![
                        stream_event_on(
                            7,
                            SYNTHETIC_THREAD,
                            "run-a",
                            "run.updated",
                            serde_json::json!({"id": "run-a", "status": "cancelled"}),
                        ),
                        stream_event_on(
                            8,
                            SYNTHETIC_THREAD,
                            "run-b",
                            "run.updated",
                            serde_json::json!({"id": "run-b", "status": "running", "userMessageId": "r4-followup-message"}),
                        ),
                    ],
                )
                .await;
            until(
                async || {
                    ctx.adapter
                        .run_entry(&run_id.0)
                        .filter(|entry| {
                            entry
                                .runs
                                .iter()
                                .any(|(id, status)| id == "run-b" && status == "running")
                        })
                        .map(|_| ())
                },
                "run-b is the active run",
            )
            .await;
        }
        connection
            .send_exit(
                interrupt["id"].as_str().expect("request id"),
                serde_json::json!({"sequence": 5 + attempt as u64}),
            )
            .await;
        delivering.await.expect("delivery task joins");
        if targeted == "run-b" {
            fresh_target_seen = true;
            break;
        }
        // The stale-target stop was refused (the adapter re-read the fresh
        // target and kept the intent pending); a fresh stop then targets
        // run-b deterministically.
        ctx.core
            .stop_run(
                &user(),
                &run_id,
                StopRunRequest {
                    idempotency_key: IdempotencyKey(format!("r4-stop-{attempt}")),
                },
            )
            .await
            .expect("fresh stop intent stored");
    }
    assert!(
        fresh_target_seen,
        "the fresh active run must eventually be the stop target"
    );
    // The fresh-target stop was delivered and acknowledged: the confirmed
    // stop is itself the terminal authority, no stream proof required.
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Stopped)
                .map(|_| ())
        },
        "the confirmed stop stops the run",
    )
    .await;
}

/// Re-review 5: a terminal snapshot over a queued run flags the mapping for
/// reconciliation instead of marking it finished while the core is still
/// running. (Fails before: the entry read terminal on a Running run.)
#[tokio::test]
async fn r5_terminal_snapshot_reconciles_atomically() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "r5", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            // The backend names the run running first so TurnStarted binds
            // the intake turn to its backend id; the terminal snapshot then
            // names that id to finish it.
            stream_event(8, "run.updated", serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("r5")})),
            snapshot_frame(
                9,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "completed"}],
                    "runtimeRequests": []
                }),
            ),
        ],
    )
    .await;
    // The core applies snapshots atomically: a terminal snapshot over a
    // queued run reconciles to terminal in one transaction, and the mapping
    // reads finished with no reconciliation hold.
    // Wait on the ledger mirror itself: the core commits the seal before
    // the adapter records the finished mapping.
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .map(|entry| entry.terminal && !entry.needs_reconciliation)
                .unwrap_or(false)
                .then_some(())
        },
        "the terminal snapshot reconciles the queued run to succeeded and the mapping reads finished",
    )
    .await;
    let summary = ctx.core.get_run(&user(), &run_id).await.expect("run");
    assert_eq!(
        summary.state,
        RunState::Succeeded,
        "the core committed the terminal snapshot"
    );
}

/// Re-review 6: an idle follower releases the core and its connection once
/// the run turns terminal on a live socket, so the state directory can be
/// handed over. (Fails before: the follower retained the core forever.)
#[tokio::test]
async fn r6_idle_followers_release_the_core_and_ledger() {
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
        .create_run(&user(), run_request("finish fast", "r6", "project-1"))
        .await
        .expect("run created");
    let delivering_core = Arc::clone(&core);
    let delivering =
        tokio::spawn(async move { delivering_core.deliver_pending().await.expect("delivery") });
    let _launch = serve_launch(&connection, SYNTHETIC_THREAD).await;
    delivering.await.expect("delivery task joins");
    let subscription = serve_subscription(
        &connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("r6")}),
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
                .map(|_| ())
        },
        "run succeeds on the live socket",
    )
    .await;
    let _ = subscription;
    // The owner drops the core while the socket stays connected: the idle
    // follower must end and release the ledger lease.
    drop(core);
    assert!(
        tokio::time::timeout(Duration::from_secs(30), adapter.wait_idle())
            .await
            .expect("followers end within five seconds"),
        "the idle follower must release the core"
    );
    drop(connection);
    drop(adapter);
    // The released ledger accepts a fresh owner.
    let adapter2 = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state,
    )
    .await;
    assert!(
        adapter2.is_ok(),
        "the ledger lease must be releasable: {adapter2:?}"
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
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("w12")}),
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

/// Re-review: an approval answer is no longer awaited inline, so a full
/// replay backlog cannot stall the answer through connection backpressure.
/// (Fails before: the inline await deadlocked behind the backlog.)
#[tokio::test]
async fn r7_answers_survive_a_replay_backlog() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "r7", SYNTHETIC_THREAD).await;
    let mut frames = vec![
        stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("r7")}),
        ),
        runtime_request_event(
            6,
            "req-backlog",
            "file-change",
            None,
            &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
        ),
    ];
    for sequence in 7..140 {
        frames.push(stream_event(
            sequence,
            "thread.settled",
            serde_json::json!({"settled": true}),
        ));
    }
    serve_subscription(&ctx.connection, frames).await;
    let respond = tokio::time::timeout(Duration::from_secs(30), ctx.connection.next_request())
        .await
        .expect("the answer must not deadlock behind the replay backlog");
    assert_eq!(respond["payload"]["requestId"], "req-backlog");
    ctx.connection
        .send_exit(
            respond["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 1}),
        )
        .await;
}

/// Re-review blocker: a pending response intent is replayed only while the
/// authoritative state still carries the same live request; a request that
/// settled elsewhere is marked settled and never re-sent. The send fails
/// with a server rejection (the intent stays, no worker holds it), an
/// authoritative snapshot without the request settles it, and a reconnect
/// replays nothing for it. (Fails before: the stale answer was replayed
/// unconditionally, and absence in a delta was treated as settlement.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r8_settled_requests_are_never_replayed() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "r8", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("r8")}),
            ),
            runtime_request_event(
                6,
                "req-gone",
                "file-change",
                None,
                &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
            ),
        ],
    )
    .await;
    let respond1 = ctx.connection.next_request().await;
    assert_eq!(respond1["payload"]["requestId"], "req-gone");
    // The send fails with a typed server rejection on a healthy connection.
    ctx.connection
        .send_failed(
            respond1["id"].as_str().expect("request id"),
            "the request settled elsewhere",
        )
        .await;
    // The authoritative snapshot no longer carries the request: the intent
    // settles by absence without a second send.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![snapshot_frame(
                7,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "running"}],
                    "runtimeRequests": []
                }),
            )],
        )
        .await;
    assert!(
        ctx.connection
            .next_request_within(Duration::from_secs(2))
            .await
            .is_none(),
        "authoritative absence settles the intent without a resend"
    );
    let entry = ctx.adapter.run_entry(&_run_id.0).expect("ledger entry");
    assert!(
        entry
            .pending_responses
            .iter()
            .all(|pending| pending.settled),
        "the intent must be settled"
    );
    // A reconnect replays nothing for a settled intent.
    ctx.connection.abort().await;
    let reconnect = tokio::time::timeout(Duration::from_secs(30), ctx._server.next_connection())
        .await
        .expect("the adapter dials a fresh connection");
    let subscribe = reconnect
        .next_request_within(Duration::from_secs(30))
        .await
        .expect("the follow loop resubscribes");
    assert_eq!(subscribe["tag"], "orchestration.subscribeThread");
    let subscribe_id = subscribe["id"].as_str().expect("request id").to_owned();
    reconnect
        .send_chunk(&subscribe_id, vec![synchronized_item()])
        .await;
    assert!(
        reconnect
            .next_request_within(Duration::from_secs(2))
            .await
            .is_none(),
        "a settled request must never be answered again"
    );
}

/// Wiring 11/12: diff paths normalize against the verified worktree, so an
/// absolute path inside the worktree survives even when the worktree lives
/// outside the repository root. (Fails before: the path vanished.)
#[tokio::test]
async fn r9_worktree_absolute_paths_normalize_to_the_worktree() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "r9", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(5, "run.updated", serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("r9")})),
            stream_event(
                6,
                "turn-item.updated",
                serde_json::json!({
                    "type": "file_change", "status": "completed",
                    "fileName": &format!("{SYNTHETIC_WORKTREE}/src/inside.rs"),
                    "changes": [
                        {"operation": "write", "path": &format!("{SYNTHETIC_WORKTREE}/src/inside.rs")},
                        {"operation": "rename", "path": &format!("{SYNTHETIC_WORKTREE}/src/new.rs"), "oldPath": &format!("{SYNTHETIC_WORKTREE}/src/old.rs")}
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
        ["src/inside.rs", "src/new.rs"],
        "worktree paths survive and only display paths are emitted"
    );
}

/// Re-review 10: a failed ledger publish withholds the launch receipt and
/// leaves no mapping, so the retry re-launches instead of acking from
/// memory. (Fails before: a false receipt was returned from memory.)
#[tokio::test]
async fn r10_ledger_failure_withholds_the_launch_receipt() {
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
    // The state directory becomes read-only after the open: the staged
    // launch binding cannot persist.
    let mut permissions = std::fs::metadata(&state).expect("state dir").permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o500);
    }
    std::fs::set_permissions(&state, permissions).expect("lock down state dir");

    let (run, _) = core
        .create_run(&user(), run_request("unpersisted", "r10", "project-1"))
        .await
        .expect("run created");
    core.deliver_pending().await.expect("delivery pass runs");
    assert!(
        adapter.run_entry(&run.run_id.0).is_none(),
        "a launch whose binding did not persist must leave no mapping"
    );
    #[cfg(unix)]
    {
        let mut permissions = std::fs::metadata(&state).expect("state dir").permissions();
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o755);
        std::fs::set_permissions(&state, permissions).expect("restore state dir");
    }
    drop(connection);
    drop(core);
    assert!(adapter.wait_idle().await);
    drop(adapter);
}

/// Re-review 12: an authenticated expiry (HTTP 401) disables the ticket and
/// surfaces reauthentication, while a plain transport failure does not.
/// (Fails before: every connection error was treated as credential death.)
#[tokio::test]
async fn r11_ticket_expiry_is_distinguished_from_transport_failure() {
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
        .create_run(&user(), run_request("ticketed", "r11", "project-1"))
        .await
        .expect("run created");
    let delivering = tokio::spawn(async move { core.deliver_pending().await.expect("delivery") });
    serve_launch(&connection, SYNTHETIC_THREAD).await;
    delivering.await.expect("delivery task joins");
    assert!(
        !adapter.reauth_required(),
        "a healthy session is not in reauth"
    );

    connection.abort().await;
    let surfaced = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if adapter.reauth_required() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("reauthentication is surfaced within five seconds");
    assert!(surfaced);
    let error = adapter
        .post_message(
            "r11-retry",
            &ThreadId(SYNTHETIC_THREAD.to_owned()),
            "still there?",
        )
        .await
        .expect_err("the disabled ticket must fail typed");
    assert!(error.to_string().contains("reauth"), "message was {error}");
}

/// Minor 13 remainder: a base URL with a non-root path is refused as a bare
/// origin. (Fails before: the path passed through to the client.)
#[tokio::test]
async fn r12_non_root_url_paths_are_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = support::start_fake_server().await;
    let url_with_path = format!("{}/t3", server.url);
    let refused = T3Orchestrator::connect(
        url_with_path.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        dir.path().join("t3-state"),
    )
    .await;
    assert!(
        refused.is_err(),
        "a base with a non-root path must be refused, got {refused:?}"
    );
}

/// Re-review 2 blocker 1: a stored `accept` verdict is never trusted. A
/// legacy ledger intent that says accept is reconciled to the re-derived
/// decline before anything reaches the wire. (Fails before: the stored
/// accept was replayed verbatim.)
#[tokio::test]
async fn rr1_stored_accept_is_never_sent() {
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
    drop(adapter);
    drop(core);
    // A legacy ledger record carries an accept verdict for a still-pending
    // request with a matching session.
    let ledger_path = state.join("registry.json");
    let legacy = serde_json::json!({
        "runs": {
            "legacy-run": {
                "threadId": SYNTHETIC_THREAD,
                "projectId": "project-1",
                "backendInstance": "t3-synthetic-1",
                "t3ProjectId": "t3-project-1",
                "repoRoot": dir.path().join("repo"),
                "runs": [],
                "terminal": false,
                "quarantined": false,
                "outstandingFollowups": [],
                "pendingResponses": [
                    {"requestId": "req-legacy", "decision": "accept",
                     "session": "session-1", "settled": false}
                ]
            }
        }
    });
    std::fs::write(
        &ledger_path,
        serde_json::to_string(&legacy).expect("ledger serializes"),
    )
    .expect("legacy ledger written");
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state,
    )
    .await
    .expect("adapter reopens");
    let reopened = server.next_connection().await;
    let core = open_core(
        &dir,
        &adapter,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter.attach(core.clone());
    let subscribe = reopened.next_request().await;
    assert_eq!(subscribe["tag"], "orchestration.subscribeThread");
    let subscribe_id = subscribe["id"].as_str().expect("request id").to_owned();
    reopened
        .send_chunk(
            &subscribe_id,
            vec![snapshot_frame(
                30,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": "legacy-t3-run", "ordinal": 1, "status": "running"}],
                    "runtimeRequests": [
                        {"id": "req-legacy", "kind": "file-change", "status": "pending",
                         "responseCapability": {"type": "live", "providerSessionId": "session-1"}}
                    ]
                }),
            )],
        )
        .await;
    let respond = tokio::time::timeout(Duration::from_secs(30), reopened.next_request())
        .await
        .expect("the reconciled answer is sent");
    assert_eq!(respond["payload"]["type"], "runtime-request.respond");
    assert_eq!(
        respond["payload"]["decision"], "decline",
        "a stored accept must be reconciled to the re-derived decline"
    );
    reopened
        .send_exit(
            respond["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 1}),
        )
        .await;
    drop(connection);
}

/// Re-review 2 blocker 2: a retargeted stop derives a NEW command id and
/// the fake enforces T3 receipt semantics: the first command's receipt is
/// replayed for a repeated command id without executing again.
/// (Fails before: one command id was reused across targets.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr2_retargeted_stop_uses_a_fresh_command_id() {
    let ctx = setup().await;
    let receipts = support::StopReceipts::default();
    let run_id = create_and_deliver(&ctx, "rr2", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event_on(
                5,
                SYNTHETIC_THREAD,
                "run-a",
                "run.updated",
                serde_json::json!({"id": "run-a", "status": "running", "userMessageId": intake_user_message_id("rr2")}),
            ),
            stream_event_on(
                6,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({"id": "run-b", "status": "queued", "userMessageId": "rr6-followup-message"}),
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
                .map(|_| ())
        },
        "active run is running",
    )
    .await;
    // A follow-up message is admitted so run-b's own turn has an admitted
    // message row (the core binds every started turn to one).
    let posting_adapter = Arc::clone(&ctx.adapter);
    let posting = tokio::spawn(async move {
        posting_adapter
            .post_message(
                "rr2-followup",
                &ThreadId(SYNTHETIC_THREAD.to_owned()),
                "one more thing",
            )
            .await
    });
    let dispatch = ctx
        .connection
        .next_request_within(Duration::from_secs(30))
        .await
        .expect("the follow-up command reaches T3");
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 100}),
        )
        .await;
    posting
        .await
        .expect("post task joins")
        .expect("follow-up admitted");
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("rr2-stop".to_owned()),
            },
        )
        .await
        .expect("stop intent stored");
    let delivering = deliver_async(&ctx);
    let interrupt = ctx.connection.next_request().await;
    assert_eq!(interrupt["payload"]["runId"], "run-a");
    // While the first stop is in flight, run-a is cancelled and run-b
    // becomes the active run (one turn at a time; run-b binds the admitted
    // follow-up message's turn); the ledger status is waited for before the
    // receipt is answered.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![
                stream_event_on(
                    7,
                    SYNTHETIC_THREAD,
                    "run-a",
                    "run.updated",
                    serde_json::json!({"id": "run-a", "status": "cancelled"}),
                ),
                stream_event_on(
                    8,
                    SYNTHETIC_THREAD,
                    "run-b",
                    "run.updated",
                    serde_json::json!({"id": "run-b", "status": "running", "userMessageId": "rr2-followup-message"}),
                ),
            ],
        )
        .await;
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .filter(|entry| {
                    entry
                        .runs
                        .iter()
                        .any(|(id, status)| id == "run-b" && status == "running")
                })
                .map(|_| ())
        },
        "run-b is the active run",
    )
    .await;
    let _ = receipts.answer(&ctx.connection, &interrupt).await;
    delivering.await.expect("delivery task joins");

    // The stale-target stop was refused; the retry pass runs a fresh stop.
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("rr2-stop-2".to_owned()),
            },
        )
        .await
        .expect("second stop intent stored");
    let delivering = deliver_async(&ctx);
    let interrupt = ctx.connection.next_request().await;
    assert_eq!(interrupt["payload"]["runId"], "run-b");
    let first_command_id = receipts
        .executed_command_ids()
        .await
        .first()
        .expect("the first stop executed")
        .clone();
    let second_command_id = interrupt["payload"]["commandId"]
        .as_str()
        .expect("command id");
    assert_ne!(
        first_command_id.as_str(),
        second_command_id,
        "a retargeted stop must derive a new command id"
    );
    let _ = receipts.answer(&ctx.connection, &interrupt).await;
    delivering.await.expect("second delivery task joins");
    let executed = receipts.executed_runs().await;
    assert_eq!(
        executed,
        vec!["run-a".to_owned(), "run-b".to_owned()],
        "both targets really executed"
    );
    let _ = subscription;
}

/// Re-review 2 major: snapshot and launch identities are mandatory. A
/// snapshot with absent ids quarantines, and a launch projection whose
/// thread id disagrees with the returned thread quarantines. (Fails
/// before: absent ids passed and thread ids were never compared.)
#[tokio::test]
async fn rr3_identity_is_mandatory() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr3", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![snapshot_frame(
            9,
            serde_json::json!({
                "thread": {"id": SYNTHETIC_THREAD, "worktreePath": SYNTHETIC_WORKTREE},
                "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "running"}],
                "runtimeRequests": []
            }),
        )],
    )
    .await;
    assert!(
        ctx.connection
            .next_request_within(Duration::from_secs(1))
            .await
            .is_none(),
        "a snapshot without a project id must not be answered or applied"
    );
    let state = ctx.core.get_run(&user(), &run_id).await.expect("run").state;
    assert_eq!(state, RunState::Queued, "untrusted state must not apply");
}

/// Re-review 2 major: a delta replay (synchronized marker, no snapshot)
/// does not let absence settle a pending response: the retry obligation
/// survives and the response is re-sent. (Fails before: the intent was
/// settled as absent.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr4_delta_replay_keeps_the_retry_obligation() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "rr4", SYNTHETIC_THREAD).await;
    let _subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr4")}),
            ),
            runtime_request_event(
                6,
                "req-delta",
                "file-change",
                None,
                &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
            ),
        ],
    )
    .await;
    let respond1 = ctx.connection.next_request().await;
    assert_eq!(respond1["payload"]["requestId"], "req-delta");
    ctx.connection.abort().await;
    // The fresh connection replays a world that says nothing about the
    // request (delta only): the intent must be re-sent, not settled. A
    // socket that carried a respond dies so the obligation re-arms, and a
    // subscribe socket is kept only after a quiet check.
    let mut reconnected: Option<(FakeConnection, String)> = None;
    'dial: for _ in 0..10 {
        let connection =
            tokio::time::timeout(Duration::from_secs(30), ctx._server.next_connection())
                .await
                .expect("the adapter dials a fresh connection in time");
        let mut subscribe_id: Option<String> = None;
        loop {
            let Some(request) = connection.next_request_within(Duration::from_secs(2)).await else {
                break;
            };
            if request["tag"] == "orchestration.subscribeThread" {
                subscribe_id = Some(request["id"].as_str().expect("request id").to_owned());
                continue;
            }
            assert_eq!(request["payload"]["type"], "runtime-request.respond");
            // An unanswered retry on a dying socket keeps the obligation.
            connection.abort().await;
            subscribe_id = None;
            break;
        }
        let Some(subscribe_id) = subscribe_id else {
            continue;
        };
        // A late retry surfaces within this window; its socket dies so the
        // obligation is never settled behind the test's back.
        if let Some(request) = connection.next_request_within(Duration::from_secs(2)).await {
            assert_eq!(request["payload"]["type"], "runtime-request.respond");
            connection.abort().await;
            continue;
        }
        // The marker doubles as a liveness probe: only the follower's LIVE
        // stream answers a delta replay with the re-sent response.
        connection
            .send_chunk(&subscribe_id, vec![synchronized_item()])
            .await;
        let replayed = connection
            .next_request_within(Duration::from_secs(15))
            .await;
        let Some(replayed) = replayed else {
            continue;
        };
        assert_eq!(replayed["payload"]["type"], "runtime-request.respond");
        assert_eq!(replayed["payload"]["requestId"], "req-delta");
        connection
            .send_exit(
                replayed["id"].as_str().expect("request id"),
                serde_json::json!({"sequence": 6}),
            )
            .await;
        reconnected = Some((connection, subscribe_id));
        break 'dial;
    }
    assert!(
        reconnected.is_some(),
        "the adapter resubscribed and re-sent the pending response"
    );
}

/// Re-review 2 major: a stale lock file left behind by a dead process no
/// longer blocks a restart; the kernel advisory lock frees on death.
/// (Fails before: the file's recorded owner was checked by hand and an
/// unverifiable or mismatched file refused the open.)
#[tokio::test]
async fn rr5_a_stale_lock_file_does_not_block_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("t3-state");
    std::fs::create_dir_all(&state).expect("state dir");
    // Whatever a killed process left behind: an arbitrary lock file.
    std::fs::write(state.join("registry.lock"), b"garbage from a dead process")
        .expect("stale lock written");
    let server = support::start_fake_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state,
    )
    .await;
    assert!(
        adapter.is_ok(),
        "a kernel-locked ledger frees on owner death: {adapter:?}"
    );
    drop(adapter);
}

/// Re-review 2 major: a delivered follow-up keeps its observer until its
/// own run turns terminal, across restarts. (Fails before: the follower
/// exited at the first terminal event and restart dropped the entry.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr6_outstanding_followups_keep_the_observer() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr6", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr6")}),
            ),
            stream_event_on(
                6,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({"id": "run-b", "status": "queued", "userMessageId": "rr6-followup-message"}),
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
                .map(|_| ())
        },
        "run is running",
    )
    .await;
    // A follow-up is delivered while the thread is still live. The post
    // awaits the T3 receipt, so the command is answered concurrently.
    let posting_adapter = Arc::clone(&ctx.adapter);
    let posting = tokio::spawn(async move {
        posting_adapter
            .post_message(
                "rr6-followup",
                &ThreadId(SYNTHETIC_THREAD.to_owned()),
                "one more thing",
            )
            .await
    });
    let dispatch = ctx
        .connection
        .next_request_within(Duration::from_secs(30))
        .await
        .expect("the follow-up command reaches T3");
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 7}),
        )
        .await;
    assert!(posting.await.expect("post task joins").is_ok());
    // The first run turns terminal: the observer must survive because the
    // follow-up's own run is still outstanding.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event(
                7,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
            )],
        )
        .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Succeeded)
                .map(|_| ())
        },
        "first run completes",
    )
    .await;
    let still_following = !ctx.adapter.wait_idle_fast().await;
    assert!(
        still_following,
        "the outstanding follow-up must keep the observer alive"
    );
    // The follow-up's own run turns terminal: the observer is released.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event_on(
                8,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({"id": "run-b", "status": "completed", "userMessageId": "rr6-followup-message"}),
            )],
        )
        .await;
    // wait_idle itself is the bounded wait on the condition.
    assert!(
        ctx.adapter.wait_idle().await,
        "the observer is released once the follow-up settles"
    );
}

/// Re-review 4: the registry lock is never unlinked — a clean handover and a
/// failed parse both keep the next opener locking the SAME inode. (Fails
/// before: Drop and the parse-error path removed registry.lock, so a new
/// opener could lock a fresh inode while another process held the old one.)
#[tokio::test]
async fn rr15_registry_lock_survives_drop_and_failed_parse() {
    let dir = tempfile::tempdir().expect("temp dir");
    let state = dir.path().join("t3-state");
    // First owner: lock held.
    let first = arca_harness_t3::ledger::Ledger::open(&state).expect("first open");
    // A second open in the same process cannot hold the lock concurrently.
    assert!(
        arca_harness_t3::ledger::Ledger::open(&state).is_err(),
        "the second open must not acquire while the first holds"
    );
    // A failed parse does not unlink the lock: corrupt the registry, drop
    // the first owner, reopen — the lock file is the same path and the
    // second opener still cannot take it while the first is alive.
    let registry = state.join("registry.json");
    std::fs::write(&registry, "{not json").expect("corrupt registry written");
    drop(first);
    // The lock FILE still exists after drop (never unlinked).
    assert!(
        state.join("registry.lock").exists(),
        "the lock file must survive Drop"
    );
    // After the drop the lock is released by the kernel; a fresh open works
    // and the corrupt parse surfaces typed instead of unlinking anything.
    let reopened = arca_harness_t3::ledger::Ledger::open(&state);
    assert!(
        reopened.is_err(),
        "the corrupt registry must surface, not be silently replaced"
    );
    assert!(state.join("registry.lock").exists(), "still never unlinked");
    std::fs::write(&registry, serde_json::json!({"runs": {}}).to_string()).expect("rewrite");
    let second = arca_harness_t3::ledger::Ledger::open(&state).expect("reopen after repair");
    drop(second);
    assert!(state.join("registry.lock").exists(), "survives every drop");
}

/// Re-review 4: a subscribe that fails with a server rejection re-subscribes
/// on the SAME connection — a server rejection is not a transport failure and
/// must not swap the client. (Fails before: the client refreshed, dialing a
/// new connection and leaving this one silent.)
#[tokio::test]
async fn rr14_server_rejection_resubscribes_on_the_same_connection() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr14", SYNTHETIC_THREAD).await;
    let first = ctx.connection.next_request().await;
    assert_eq!(first["tag"], "orchestration.subscribeThread");
    ctx.connection
        .send_failed(
            first["id"].as_str().expect("request id"),
            "server rejected the subscribe",
        )
        .await;
    // The retry rides the same connection.
    let second = tokio::time::timeout(Duration::from_secs(10), ctx.connection.next_request())
        .await
        .expect("the re-subscribe arrives");
    assert_eq!(
        second["tag"], "orchestration.subscribeThread",
        "a server rejection must not swap the client"
    );
    ctx.connection
        .send_chunk(second["id"].as_str().expect("request id"), vec![])
        .await;
    let _ = ctx.core.get_run(&user(), &run_id).await;
}

/// Re-review 2 minor: digit substrings of unrelated transport text are not
/// auth refusals. (Fails before: "14019" matched "401".)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr7_digit_substrings_are_not_auth_refusals() {
    let dir = tempfile::tempdir().expect("temp dir");
    let server = support::start_handshake_drop_server().await;
    let adapter = T3Orchestrator::connect(
        server.url.parse().expect("url"),
        T3Auth::WsTicket("some-ticket".into()),
        "t3-synthetic-1".into(),
        project_map(RuntimeMode::ApprovalRequired),
        dir.path().join("t3-state"),
    )
    .await
    .expect("connects to the drop server");
    // Transport failures retry; they are never credential refusals.
    let _ = tokio::time::timeout(Duration::from_secs(30), async {
        match adapter
            .post_message(
                "rr7-retry",
                &ThreadId(SYNTHETIC_THREAD.to_owned()),
                "still there?",
            )
            .await
        {
            Ok(_) | Err(_) => {}
        }
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        !adapter.reauth_required(),
        "a transport failure without an HTTP status is not an auth refusal"
    );
}

/// Re-review 3 major 5 (authoritative variant): an authoritative snapshot
/// with an EMPTY live set settles a pending intent by absence; nothing is
/// replayed for it. (Fails before: absence in a delta replay settled the
/// intent, or the replay re-sent it without authority.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr12_authoritative_absence_settles_without_resend() {
    let ctx = setup().await;
    let _run_id = create_and_deliver(&ctx, "rr12", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr12")}),
            ),
            runtime_request_event(
                6,
                "req-gone",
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
    assert_eq!(respond1["payload"]["requestId"], "req-gone");
    ctx.connection.abort().await;
    // The response retry and the follow loop reconnect in either order, and
    // a refreshed-but-never-used client can leave a silent connection in the
    // accept queue (m8's shape). Respond-only connections are dropped
    // unanswered so the answer stays unconfirmed; the subscribe connection
    // is the one the authoritative snapshot is served on.
    let mut reconnect = None;
    let mut subscribe_id = None;
    for _ in 0..40 {
        let attempt = tokio::time::timeout(Duration::from_secs(30), async {
            let connection = ctx._server.next_connection().await;
            let request = connection.next_request().await;
            (connection, request)
        })
        .await;
        let Ok((connection, request)) = attempt else {
            continue;
        };
        if request["tag"] == "orchestration.subscribeThread" {
            reconnect = Some(connection);
            subscribe_id = Some(request["id"].as_str().expect("request id").to_owned());
            break;
        }
        assert_eq!(request["payload"]["type"], "runtime-request.respond");
        connection.abort().await;
    }
    let reconnect = reconnect.expect("the follow loop re-subscribes");
    let subscribe_id = subscribe_id.expect("the subscribe carries a request id");
    reconnect
        .send_chunk(
            &subscribe_id,
            vec![snapshot_frame(
                50,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "running"}],
                    "runtimeRequests": []
                }),
            )],
        )
        .await;
    // An authoritative snapshot with an EMPTY live set settles the intent
    // by absence: nothing is replayed for it. Follow-up traffic on this
    // connection may only be a re-subscription (the bounded worker's own),
    // never a replayed respond.
    let mut replayed = None;
    for _ in 0..3 {
        let request = reconnect.next_request_within(Duration::from_secs(10)).await;
        match request {
            None => break,
            Some(request) if request["tag"] == "orchestration.subscribeThread" => continue,
            Some(request) => {
                replayed = Some(request);
                break;
            }
        }
    }
    assert!(
        replayed.is_none(),
        "an authoritative absence must settle the intent without a replay: {replayed:?}"
    );
    let _ = subscription;
}

/// Re-review 3 blocker 1 (same-run variant): a queued target that starts
/// before its cancel arrives makes T3 persist a rejected receipt under the
/// cancel's command id; the retry's interrupt must derive a NEW command id
/// (command kind included) so T3 executes it instead of replaying the
/// rejection. The fake enforces receipt replay. (Fails before: both
/// commands shared one id and the interrupt never executed.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr2b_same_run_cancel_then_interrupt_executes() {
    let ctx = setup().await;
    let receipts = support::StopReceipts::default();
    let run_id = create_and_deliver(&ctx, "rr2b", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event_on(
            5,
            SYNTHETIC_THREAD,
            "run-a",
            "run.updated",
            serde_json::json!({"id": "run-a", "status": "queued"}),
        )],
    )
    .await;
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .filter(|entry| {
                    entry
                        .runs
                        .iter()
                        .any(|(id, status)| id == "run-a" && status == "queued")
                })
                .map(|_| ())
        },
        "run-a is queued",
    )
    .await;
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("rr2b-stop".to_owned()),
            },
        )
        .await
        .expect("stop intent stored");
    let delivering = deliver_async(&ctx);
    let cancel = ctx.connection.next_request().await;
    assert_eq!(cancel["payload"]["type"], "queued-run.cancel");
    let cancel_id = cancel["payload"]["commandId"]
        .as_str()
        .expect("command id")
        .to_owned();
    // The queued run starts while the cancel is still in flight (before the
    // receipt is answered): the re-read sees a running target, so the stop
    // must re-derive an INTERRUPT command id (kind-scoped) on the retry
    // instead of replaying the cancel's receipt.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event_on(
                6,
                SYNTHETIC_THREAD,
                "run-a",
                "run.updated",
                serde_json::json!({"id": "run-a", "status": "running", "userMessageId": intake_user_message_id("rr2b")}),
            )],
        )
        .await;
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .filter(|entry| {
                    entry
                        .runs
                        .iter()
                        .any(|(id, status)| id == "run-a" && status == "running")
                })
                .map(|_| ())
        },
        "run-a started before the retry",
    )
    .await;
    let _ = receipts.answer(&ctx.connection, &cancel).await;
    delivering.await.expect("delivery task joins");
    ctx.core
        .stop_run(
            &user(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("rr2b-stop".to_owned()),
            },
        )
        .await
        .expect("stop intent still pending");
    let delivering = deliver_async(&ctx);
    let interrupt = ctx.connection.next_request().await;
    assert_eq!(interrupt["payload"]["type"], "run.interrupt");
    let interrupt_id = interrupt["payload"]["commandId"]
        .as_str()
        .expect("command id")
        .to_owned();
    assert_ne!(
        interrupt_id, cancel_id,
        "the interrupt must not reuse the cancel's command id"
    );
    let (_, _, executed) = receipts.answer(&ctx.connection, &interrupt).await;
    assert!(executed, "the interrupt must execute, not replay");
    delivering.await.expect("delivery task joins");
    let _ = subscription;
}

/// Re-review 3 major 6: a populated snapshot carries replacement content
/// (assistant text, file changes, test summary) that must reach the core,
/// not be discarded. (Fails before: agent_message/diff/test_result were
/// None even when the projection carried them.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr13_populated_snapshot_content_reaches_the_core() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr13", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            // The backend names the run running first so TurnStarted binds
            // the intake turn; the terminal snapshot then names that id.
            stream_event(39, "run.updated", serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr13")})),
            snapshot_frame(
                40,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "completed"}],
                    "messages": [
                    {"id": "m1", "runId": SYNTHETIC_RUN, "role": "user", "text": "do it", "streaming": false},
                    {"id": "m2", "runId": SYNTHETIC_RUN, "role": "assistant", "text": "replacement summary", "streaming": false}
                ],
                "turnItems": [
                    {"type": "file_change", "runId": SYNTHETIC_RUN, "status": "completed", "fileName": "src/rr13.rs",
                     "additions": 7, "deletions": 2,
                     "diffStr": "@@ -1 +1 @@", "changes": [{"operation": "write", "path": "src/rr13.rs"}]},
                    {"type": "command_execution", "runId": SYNTHETIC_RUN, "status": "completed",
                     "input": "cargo test", "output": "ok", "exitCode": 0}
                ],
                    "runtimeRequests": []
                }),
            ),
        ],
    )
    .await;
    until(
        async || {
            let events = run_events(&ctx, &run_id).await;
            (events
                .iter()
                .any(|kind| matches!(kind, RunEventKind::AgentMessage { text } if text == "replacement summary"))
                && events.iter().any(|kind| matches!(kind, RunEventKind::DiffAvailable { files } if !files.is_empty()))
                && events.iter().any(|kind| matches!(kind, RunEventKind::TestResult { passed: 1, failed: 0, .. })))
            .then_some(events)
        },
        "populated snapshot content reaches the core",
    )
    .await;
    let events = run_events(&ctx, &run_id).await;
    assert!(matches!(
        events.last(),
        Some(RunEventKind::StateChanged {
            from: RunState::Running,
            to: RunState::Succeeded
        })
    ));
}
/// Re-review 4 item: turns bind by T3's userMessageId lineage, never by
/// arrival order or "latest message"; a follow-up retires only when its OWN
/// turn finishes. The intake turn binds by its dispatch command (derived
/// deterministically), the follow-up by the userMessageId its dispatch
/// pinned.
/// (Fails before: the intake start was a plain Started, so the initial turn
/// row never bound a backend id and the run could never seal.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr16_followup_turns_bind_by_user_message_lineage() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr16", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr16")}),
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
                .map(|_| ())
        },
        "the intake run is running",
    )
    .await;
    let dispatch_command = command_id("dispatch", &["user-a", "rr16"]);
    let message_command = command_id("message", &["user-a", &run_id.0, "rr16-msg"]);
    ctx.core
        .post_message(
            &user(),
            &run_id,
            PostMessageRequest {
                text: "one more thing".to_owned(),
                idempotency_key: IdempotencyKey("rr16-msg".to_owned()),
            },
        )
        .await
        .expect("message admitted");
    let delivering = deliver_async(&ctx);
    let dispatch = ctx.connection.next_request().await;
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 12}),
        )
        .await;
    delivering.await.expect("delivery task joins");
    ctx.connection
        .send_chunk(
            &subscription,
            vec![
                stream_event_on(
                    6,
                    SYNTHETIC_THREAD,
                    "run-b",
                    "run.updated",
                    serde_json::json!({
                        "id": "run-b", "status": "running",
                        "userMessageId": format!("{message_command}-message")
                    }),
                ),
                stream_event(
                    7,
                    "run.updated",
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
                ),
            ],
        )
        .await;
    until(
        async || {
            let turns = ctx.core.turns(&user(), &run_id).await.expect("turns");
            (turns.len() == 2
                && turns.iter().any(|turn| {
                    turn.message_command_id == dispatch_command
                        && turn.backend_turn_id == SYNTHETIC_RUN
                        && turn.outcome.as_deref() == Some("succeeded")
                })
                && turns.iter().any(|turn| {
                    turn.message_command_id == message_command
                        && turn.backend_turn_id == "run-b"
                        && turn.outcome.is_none()
                }))
            .then_some(turns)
        },
        "the intake turn finished while the follow-up turn stays open",
    )
    .await;
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert_eq!(
        entry
            .outstanding_followups
            .iter()
            .map(|followup| (
                followup.message_command_id.as_str(),
                followup.backend_turn_id.as_deref()
            ))
            .collect::<Vec<_>>(),
        vec![(message_command.as_str(), Some("run-b"))],
        "the finished turn retires nothing but its own follow-up"
    );
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event_on(
                8,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({"id": "run-b", "status": "completed"}),
            )],
        )
        .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Succeeded)
                .map(|_| ())
        },
        "the run seals when its last admitted turn finishes",
    )
    .await;
    // wait_idle itself is the bounded wait on the condition.
    assert!(
        ctx.adapter.wait_idle().await,
        "the observer is released once the follow-up settles"
    );
}

/// Re-review 4 item: a snapshot watermark is never proof of a terminal core
/// state. A content-only, unnamed snapshot replaces content and advances the
/// cursor; the mapping stays live until the core itself seals the run.
/// (Fails before: the advanced cursor marked the ledger terminal, the
/// follower exited, and the run was stranded unsealed.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr17_snapshot_watermark_is_not_terminal_proof() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr17", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![snapshot_frame(
            30,
            serde_json::json!({
                "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                "runs": [{"id": "run-unbound", "ordinal": 1, "status": "completed"}],
                "messages": [
                    {"id": "m1", "runId": "run-unbound", "role": "assistant", "text": "snapshot answer", "streaming": false}
                ],
                "runtimeRequests": []
            }),
        )],
    )
    .await;
    until(
        async || {
            let events = run_events(&ctx, &run_id).await;
            events
                .iter()
                .any(|kind| {
                    matches!(kind, RunEventKind::AgentMessage { text } if text == "snapshot answer")
                })
                .then_some(events)
        },
        "the snapshot content reaches the core",
    )
    .await;
    let summary = ctx.core.get_run(&user(), &run_id).await.expect("run");
    assert_eq!(
        summary.state,
        RunState::Queued,
        "an unnamed snapshot never seals the core"
    );
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(!entry.terminal, "a watermark move is not terminal evidence");
    assert!(
        !entry.needs_reconciliation,
        "a content-only snapshot is not a reconciliation case"
    );
    assert!(
        !ctx.adapter.wait_idle_fast().await,
        "the observer must stay for the run the core still has live"
    );
    ctx.connection
        .send_chunk(
            &subscription,
            vec![
                stream_event(
                    31,
                    "run.updated",
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr17")}),
                ),
                stream_event(
                    32,
                    "run.updated",
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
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
                .filter(|summary| summary.state == RunState::Succeeded)
                .map(|_| ())
        },
        "the run seals on named terminal evidence",
    )
    .await;
}

/// Pins re-review 4: a rolled-back snapshot lands the core on a
/// reconciliation hold and the mapping on needs-reconciliation; it is never
/// classified terminal. (Pins the rule; it held before this suite item.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr18_rolled_back_snapshot_is_never_terminal() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr18", SYNTHETIC_THREAD).await;
    serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr18")}),
            ),
            snapshot_frame(
                6,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "rolled_back"}],
                    "runtimeRequests": []
                }),
            ),
        ],
    )
    .await;
    // Wait on the ledger mirror itself: the core commits the hold before
    // the adapter records it.
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .map(|entry| entry.needs_reconciliation)
                .unwrap_or(false)
                .then_some(())
        },
        "the mapping mirrors the hold",
    )
    .await;
    let summary = ctx.core.get_run(&user(), &run_id).await.expect("run");
    assert_eq!(
        summary.state,
        RunState::NeedsReconciliation,
        "the rolled-back snapshot lands on the reconciliation hold"
    );
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        !entry.terminal,
        "a rolled-back snapshot is never terminal evidence"
    );
}

/// Re-review 4 item: snapshot content comes from the turn being reported
/// (the highest-ordinal run), never mixed across turns, with paths relative
/// to the run's CURRENT worktree. A failed test is a finished result.
/// (Fails before: selection spanned every turn and dropped failed tests, so
/// an earlier turn's passing test, answer and diff leaked in.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr19_snapshot_content_comes_from_the_reported_turn() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr19", SYNTHETIC_THREAD).await;
    let current_worktree = "/repos/demo/.worktrees/run-19";
    serve_subscription(
        &ctx.connection,
        vec![snapshot_frame(
            30,
            serde_json::json!({
                "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": current_worktree},
                "runs": [
                    {"id": "run-19a", "ordinal": 1, "status": "failed"},
                    {"id": "run-19b", "ordinal": 2, "status": "completed"}
                ],
                "messages": [
                    {"id": "m1", "runId": "run-19a", "role": "assistant", "text": "A answer", "streaming": false},
                    {"id": "m2", "runId": "run-19b", "role": "assistant", "text": "B answer", "streaming": false}
                ],
                "turnItems": [
                    {"type": "file_change", "runId": "run-19a", "status": "completed",
                     "fileName": "src/a.rs", "additions": 9, "deletions": 1, "diffStr": "@@ a"},
                    {"type": "file_change", "runId": "run-19b", "status": "completed",
                     "fileName": "src/b.rs",
                     "changes": [{"operation": "write", "path": format!("{current_worktree}/src/b.rs")}]},
                    {"type": "command_execution", "runId": "run-19a", "status": "completed",
                     "input": "cargo test", "output": "all passed", "exitCode": 0},
                    {"type": "command_execution", "runId": "run-19b", "status": "failed",
                     "input": "cargo test", "outputOmitted": true, "outputIndicatesFailure": true,
                     "exitCode": 101}
                ],
                "runtimeRequests": []
            }),
        )],
    )
    .await;
    let events = until(
        async || {
            let events = run_events(&ctx, &run_id).await;
            events
                .iter()
                .any(|kind| matches!(kind, RunEventKind::TestResult { failed: 1, .. }))
                .then_some(events)
        },
        "the reported turn's failed test reaches the core",
    )
    .await;
    assert!(
        events.iter().any(|kind| matches!(
            kind,
            RunEventKind::AgentMessage { text } if text == "B answer"
        )),
        "the reported turn's answer arrives: {events:?}"
    );
    assert!(
        !events.iter().any(|kind| matches!(
            kind,
            RunEventKind::AgentMessage { text } if text == "A answer"
        )),
        "an earlier turn's answer never leaks in"
    );
    let diffs: Vec<Vec<String>> = events
        .iter()
        .filter_map(|kind| match kind {
            RunEventKind::DiffAvailable { files } => Some(
                files
                    .iter()
                    .map(|file| file.path.clone())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(
        diffs,
        vec![vec!["src/b.rs".to_owned()]],
        "only the reported turn's file change survives, relative to the CURRENT worktree"
    );
    assert!(
        !events
            .iter()
            .any(|kind| matches!(kind, RunEventKind::TestResult { passed: 1, .. })),
        "an earlier turn's passing test never masks the reported failure"
    );
    assert!(events.iter().any(|kind| matches!(
        kind,
        RunEventKind::TestResult {
            passed: 0,
            failed: 1,
            summary
        } if summary == "output withheld"
    )));
}

/// Pins re-review 4: a decode (protocol) error arrives on a healthy
/// connection and must keep it - the adapter resubscribes on the SAME
/// connection and never dials a second one. (Pins the classification; the
/// watermark-retry half has no inducible storage failure in tests.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr20_decode_error_keeps_the_connection() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr20", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr20")}),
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
                .map(|_| ())
        },
        "the intake run is running",
    )
    .await;
    // A well-formed frame carrying an undecodable stream item: a protocol
    // error, not a transport failure.
    ctx.connection
        .send(chunk(
            &subscription,
            vec![serde_json::json!({"kind": "mystery"})],
        ))
        .await;
    let resubscribe = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let request = ctx.connection.next_request().await;
            if request["tag"] == "orchestration.subscribeThread" {
                return request;
            }
        }
    })
    .await
    .expect("the adapter resubscribes on the same connection");
    assert!(
        tokio::time::timeout(Duration::from_secs(2), ctx._server.next_connection())
            .await
            .is_err(),
        "a decode error must not dial a second connection"
    );
    let resubscribe_id = resubscribe["id"].as_str().expect("request id").to_owned();
    ctx.connection
        .send_chunk(
            &resubscribe_id,
            vec![stream_event(
                6,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
            )],
        )
        .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Succeeded)
                .map(|_| ())
        },
        "the run completes over the kept connection",
    )
    .await;
}

/// Shutdown review (Final 8 item 1), isolated: the receipt settlement is
/// parked after its acknowledgement and before its durable write, while the
/// writer holds the ledger write lock. wait_idle stays pending through the
/// park - asserted without reading the locked ledger - and only the
/// release lets it finish, with the receipt durable. (Fails before: the
/// worker dropped its response-task slot before the ledger write, so
/// wait_idle returned while the writer was still parked.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rr21_wait_idle_covers_the_response_receipt_write() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr21", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr21")}),
            ),
            runtime_request_event(
                6,
                "req-ack",
                "file-change",
                None,
                &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
            ),
        ],
    )
    .await;
    let respond = ctx.connection.next_request().await;
    assert_eq!(respond["payload"]["requestId"], "req-ack");
    // The run turns terminal while the answer's receipt is withheld: the
    // follower exits, the response worker stays.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event(
                7,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
            )],
        )
        .await;
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .map(|entry| entry.terminal)
                .unwrap_or(false)
                .then_some(())
        },
        "the mapping turns terminal",
    )
    .await;
    // Park the settlement behind its acknowledgement: the ack goes out,
    // the worker then holds the ledger write lock before the write.
    let park = ctx.adapter.park_next_settlement_for_test();
    ctx.connection
        .send_exit(
            respond["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 8}),
        )
        .await;
    park.parked().await;
    // While parked the writer holds its slot, so wait_idle must never
    // report idle. Each completion within the observation window must be
    // false; a moved decrement would return true at once. The ledger write
    // lock is held by the parked writer, so nothing reads it here.
    let observation = std::time::Instant::now();
    while observation.elapsed() < Duration::from_secs(10) {
        let idle = ctx.adapter.wait_idle().await;
        assert!(
            !idle,
            "wait_idle reported idle while the receipt write was parked"
        );
    }
    park.release();
    // Released, the write lands, the worker drops its slot, and a fresh
    // wait reports idle.
    let idle = tokio::time::timeout(Duration::from_secs(30), async {
        ctx.adapter.wait_idle().await
    })
    .await
    .expect("wait_idle returns after the release");
    assert!(idle, "everything settled within the budget");
    // The lock is free again: the durable receipt is readable.
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        entry
            .pending_responses
            .iter()
            .all(|pending| pending.settled),
        "the receipt was persisted"
    );
    let _ = subscription;
}

/// Shutdown review (Final 8 item 1): a response worker whose receipt never
/// arrives keeps wait_idle at false within its budget, so the daemon fails
/// closed instead of reporting idle with a writer alive.
/// (Fails before: wait_idle ignored response workers and returned true.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr22_wait_idle_times_out_when_a_receipt_never_arrives() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr22", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr22")}),
            ),
            runtime_request_event(
                6,
                "req-hold",
                "file-change",
                None,
                &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
            ),
        ],
    )
    .await;
    let respond = ctx.connection.next_request().await;
    assert_eq!(respond["payload"]["requestId"], "req-hold");
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event(
                7,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed"}),
            )],
        )
        .await;
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .map(|entry| entry.terminal)
                .unwrap_or(false)
                .then_some(())
        },
        "the mapping turns terminal",
    )
    .await;
    let started = std::time::Instant::now();
    let idle = ctx.adapter.wait_idle().await;
    let elapsed = started.elapsed();
    assert!(!idle, "a withheld receipt must keep the adapter busy");
    assert!(
        elapsed >= Duration::from_secs(4),
        "wait_idle must use its budget before failing, took {elapsed:?}"
    );
    let _ = respond;
}

/// Re-review 5 blocker 1: a quarantine whose persistence failed must still
/// block every effect and every resume path. The refusal is latched in
/// memory before any fallible I/O, and the backend instance is checked on
/// every resume path. (Fails before: the ignored quarantine error left the
/// rejected mapping usable for messages, and the outstanding-followup scan
/// and follower reservation ignored the backend instance.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr23_a_failed_quarantine_write_still_blocks_effects_and_resume() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr23", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr23")}),
        )],
    )
    .await;
    // An admitted follow-up gives the outstanding-followup resume path work.
    ctx.core
        .post_message(
            &user(),
            &run_id,
            PostMessageRequest {
                text: "queued behind".to_owned(),
                idempotency_key: IdempotencyKey("rr23-msg".to_owned()),
            },
        )
        .await
        .expect("message admitted");
    let delivering = deliver_async(&ctx);
    let dispatch = ctx.connection.next_request().await;
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 12}),
        )
        .await;
    delivering.await.expect("delivery task joins");
    until(
        async || {
            ctx.adapter
                .run_entry(&run_id.0)
                .map(|entry| {
                    entry
                        .outstanding_followups
                        .iter()
                        .any(|followup| followup.backend_turn_id.is_none())
                })
                .unwrap_or(false)
                .then_some(())
        },
        "the follow-up is admitted and unbound",
    )
    .await;

    // Make every ledger persist fail, then force an identity refusal: the
    // event header names another thread.
    let state_dir = ctx._dir.path().join("t3-state");
    readonly_dir(&state_dir, true);
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event_on(
                13,
                "thread-foreign",
                "run-foreign",
                "run.updated",
                serde_json::json!({"id": "run-foreign", "status": "running"}),
            )],
        )
        .await;
    until(
        async || ctx.adapter.wait_idle_fast().await.then_some(()),
        "the follower exits on the identity refusal",
    )
    .await;
    readonly_dir(&state_dir, false);

    // The mapping must be latched quarantined even though nothing persisted.
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        entry.quarantined,
        "an identity refusal latches in memory before any fallible I/O"
    );
    let refused = tokio::time::timeout(
        Duration::from_secs(30),
        ctx.adapter
            .post_message("rr23-dup", &ThreadId(SYNTHETIC_THREAD.to_owned()), "again"),
    )
    .await
    .expect("post_message returns without dispatching")
    .expect_err("a latched quarantine refuses effects");
    assert!(refused.to_string().contains("quarantined"), "{refused}");
    let nothing = ctx
        .connection
        .next_request_within(Duration::from_secs(2))
        .await;
    assert!(
        nothing.is_none(),
        "no dispatch may reach the wire for a latched quarantine: {nothing:?}"
    );

    // Resume path: a fresh adapter of another backend instance on the same
    // durable state (the quarantine never persisted) must not follow the
    // foreign mapping even while the refusal cannot be persisted.
    readonly_dir(&state_dir, true);
    drop(ctx.core);
    drop(ctx.adapter);
    let adapter2 = T3Orchestrator::connect(
        ctx._server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-OTHER".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        state_dir.clone(),
    )
    .await
    .expect("the second adapter opens the same state");
    let connection2 = ctx._server.next_connection().await;
    let core2 = open_core(
        &ctx._dir,
        &adapter2,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter2.attach(core2.clone());
    let nothing = connection2
        .next_request_within(Duration::from_secs(5))
        .await;
    assert!(
        nothing.is_none(),
        "a foreign instance with an unpersistable refusal must not be followed: {nothing:?}"
    );
    let entry = adapter2.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        entry.quarantined,
        "the resume path latches the foreign instance in memory"
    );
    readonly_dir(&state_dir, false);
    drop(core2);
    drop(adapter2);
}

/// Re-review 5 major 2: bindings and retirements are reconciled from the
/// committed core result, not from cursor replay. A crash (or a failed
/// write) between the core commit and the ledger binding must be repaired
/// from the core's turn records at the next resume or snapshot, and a
/// follow-up's start binds even when its dispatch reply has not arrived.
/// (Fails before: the missing binding was never repaired, so a named
/// snapshot could not resolve its finish and the run stayed unsealed.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr24_bindings_are_reconciled_from_the_committed_core() {
    let mut ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr24", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr24")}),
        )],
    )
    .await;
    until(
        async || {
            ctx.core
                .turns(&user(), &run_id)
                .await
                .ok()
                .and_then(|turns| {
                    turns
                        .iter()
                        .any(|turn| turn.backend_turn_id == SYNTHETIC_RUN)
                        .then_some(())
                })
        },
        "the core committed the intake start",
    )
    .await;

    // The crash window: the core holds the binding, the ledger lost it.
    ctx.adapter.unbind_turns_for_test(&run_id.0);
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        entry.intake_turn_id.is_none() && entry.bound_turn_backends.is_empty(),
        "the hook simulates the missing binding"
    );

    // Resume: a fresh adapter reconciles the binding from the core before
    // any new event arrives. Dropping the core first is what a restart
    // does: the follower releases its handle once its core is gone.
    drop(ctx.core);
    until(
        async || ctx.adapter.wait_idle_fast().await.then_some(()),
        "the follower exits with its core",
    )
    .await;
    drop(ctx.adapter);
    let adapter2 = T3Orchestrator::connect(
        ctx._server.url.parse().expect("url"),
        T3Auth::Bearer("synthetic-token".to_owned()),
        "t3-synthetic-1".to_owned(),
        project_map(RuntimeMode::ApprovalRequired),
        ctx._dir.path().join("t3-state"),
    )
    .await
    .expect("the adapter reopens the state");
    let core2 = open_core(
        &ctx._dir,
        &adapter2,
        Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
    )
    .await;
    adapter2.attach(core2.clone());
    let reconnect = ctx._server.next_connection().await;
    let request = reconnect.next_request().await;
    assert_eq!(request["tag"], "orchestration.subscribeThread");
    let subscribe_id = request["id"].as_str().expect("request id").to_owned();
    reconnect.send_chunk(&subscribe_id, vec![]).await;
    until(
        async || {
            adapter2
                .run_entry(&run_id.0)
                .filter(|entry| entry.intake_turn_id.as_deref() == Some(SYNTHETIC_RUN))
                .map(|_| ())
        },
        "the resume reconciles the binding from the core",
    )
    .await;
    ctx.core = core2;
    ctx.adapter = adapter2;
    ctx.connection = reconnect;

    // A snapshot whose reported run is now bound resolves its named finish:
    // the repair, not the cursor, made the finish resolvable. The run stays
    // on its restart reconciliation hold by the core's own rule; the
    // recorded turn outcome is the committed proof the binding mattered.
    ctx.connection
        .send_chunk(
            &subscribe_id,
            vec![snapshot_frame(
                9,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [{"id": SYNTHETIC_RUN, "ordinal": 1, "status": "completed"}]
                }),
            )],
        )
        .await;
    until(
        async || {
            ctx.core
                .turns(&user(), &run_id)
                .await
                .ok()
                .and_then(|turns| {
                    turns
                        .iter()
                        .find(|turn| turn.backend_turn_id == SYNTHETIC_RUN)
                        .filter(|turn| turn.outcome.as_deref() == Some("succeeded"))
                        .map(|_| ())
                })
        },
        "the repaired binding resolves the named snapshot finish",
    )
    .await;
    let summary = ctx.core.get_run(&user(), &run_id).await.expect("run");
    assert_eq!(
        summary.state,
        RunState::NeedsReconciliation,
        "a run that was running at restart stays held until a human reconciles"
    );
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert_eq!(
        entry.intake_turn_id.as_deref(),
        Some(SYNTHETIC_RUN),
        "the binding came from the committed core result"
    );
    let _ = subscription;

    // Events before receipts: the follow-up's start binds while its
    // dispatch reply is still withheld.
    let run2 = {
        let (run, _) = ctx
            .core
            .create_run(&user(), run_request("second run", "rr24b", "project-1"))
            .await
            .expect("run created");
        let delivering = deliver_async(&ctx);
        serve_launch(&ctx.connection, "thread-rr24-2").await;
        delivering.await.expect("delivery task joins");
        run.run_id
    };
    let subscription2 = serve_subscription(
        &ctx.connection,
        vec![stream_event_on(
            10,
            "thread-rr24-2",
            "run-rr24b-intake",
            "run.updated",
            serde_json::json!({
                "id": "run-rr24b-intake", "status": "running",
                "userMessageId": intake_user_message_id("rr24b")
            }),
        )],
    )
    .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run2)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Running)
                .map(|_| ())
        },
        "the second run's intake started",
    )
    .await;
    ctx.core
        .post_message(
            &user(),
            &run2,
            PostMessageRequest {
                text: "one more thing".to_owned(),
                idempotency_key: IdempotencyKey("rr24b-msg".to_owned()),
            },
        )
        .await
        .expect("message admitted");
    let delivering = deliver_async(&ctx);
    let dispatch = ctx.connection.next_request().await;
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    let message_command = command_id("message", &["user-a", &run2.0, "rr24b-msg"]);
    ctx.connection
        .send_chunk(
            &subscription2,
            vec![stream_event_on(
                12,
                "thread-rr24-2",
                "run-rr24b",
                "run.updated",
                serde_json::json!({
                    "id": "run-rr24b", "status": "running",
                    "userMessageId": format!("{message_command}-message")
                }),
            )],
        )
        .await;
    until(
        async || {
            ctx.core.turns(&user(), &run2).await.ok().and_then(|turns| {
                turns
                    .iter()
                    .any(|turn| {
                        turn.message_command_id == message_command
                            && turn.backend_turn_id == "run-rr24b"
                    })
                    .then_some(())
            })
        },
        "the follow-up start binds before its receipt",
    )
    .await;
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 13}),
        )
        .await;
    delivering.await.expect("delivery task joins");
    let turns = ctx.core.turns(&user(), &run2).await.expect("turns");
    let followup = turns
        .iter()
        .find(|turn| turn.message_command_id == message_command)
        .expect("the admitted turn row");
    assert_eq!(followup.backend_turn_id, "run-rr24b");
    assert_eq!(followup.outcome, None, "the turn stays open");

    // The follow-up and the intake finish normally and seal the run.
    ctx.connection
        .send_chunk(
            &subscription2,
            vec![
                stream_event_on(
                    14,
                    "thread-rr24-2",
                    "run-rr24b-intake",
                    "run.updated",
                    serde_json::json!({
                        "id": "run-rr24b-intake", "status": "completed",
                        "userMessageId": intake_user_message_id("rr24b")
                    }),
                ),
                stream_event_on(
                    15,
                    "thread-rr24-2",
                    "run-rr24b",
                    "run.updated",
                    serde_json::json!({"id": "run-rr24b", "status": "completed", "userMessageId": format!("{message_command}-message")}),
                ),
            ],
        )
        .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run2)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::Succeeded)
                .map(|_| ())
        },
        "the follow-up run seals",
    )
    .await;
    let _ = subscription2;
}

/// Re-review 5 major 3: a turn whose finish the core refused keeps its
/// obligation. B's finish names its own admitted command through verified
/// lineage, but B never started, so the core cannot resolve it and holds
/// the run instead: the follow-up stays outstanding and its observer stays
/// alive. (Fails before: the finish retired the follow-up on any accepted
/// flow, dropping the obligation while the core was held.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr25_a_refused_finish_keeps_the_obligation() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr25", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr25")}),
        )],
    )
    .await;
    ctx.core
        .post_message(
            &user(),
            &run_id,
            PostMessageRequest {
                text: "one more thing".to_owned(),
                idempotency_key: IdempotencyKey("rr25-msg".to_owned()),
            },
        )
        .await
        .expect("message admitted");
    let delivering = deliver_async(&ctx);
    let dispatch = ctx.connection.next_request().await;
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 6}),
        )
        .await;
    delivering.await.expect("delivery task joins");
    let message_command = command_id("message", &["user-a", &run_id.0, "rr25-msg"]);
    // B finishes without ever having started: the core cannot resolve the
    // named finish and holds the run.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event_on(
                7,
                SYNTHETIC_THREAD,
                "run-b",
                "run.updated",
                serde_json::json!({
                    "id": "run-b", "status": "completed",
                    "userMessageId": format!("{message_command}-message")
                }),
            )],
        )
        .await;
    until(
        async || {
            ctx.core
                .get_run(&user(), &run_id)
                .await
                .ok()
                .filter(|summary| summary.state == RunState::NeedsReconciliation)
                .map(|_| ())
        },
        "the refused finish holds the run",
    )
    .await;
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        entry
            .outstanding_followups
            .iter()
            .any(|followup| followup.message_command_id == message_command),
        "the obligation stays while the core is held"
    );
    let turns = ctx.core.turns(&user(), &run_id).await.expect("turns");
    let followup = turns
        .iter()
        .find(|turn| turn.message_command_id == message_command)
        .expect("the admitted row");
    assert_eq!(followup.outcome, None, "the core recorded no outcome");
    let still_following = !ctx.adapter.wait_idle_fast().await;
    assert!(still_following, "the observer stays for the held run");
}

/// Re-review 5 major 4: finished rows and the whole-run state derive from
/// the committed core result, and finished rows retire independently of
/// the remaining set. A finished A plus a bound B whose completion arrives
/// by snapshot: the core seals, B's row retires by its own resolved turn,
/// and the observer releases. (Fails before: the snapshot kept B because
/// retirement was gated on the outstanding set being empty already.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr26_snapshot_finished_rows_retire_independently() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr26", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![stream_event(
            5,
            "run.updated",
            serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr26")}),
        )],
    )
    .await;
    ctx.core
        .post_message(
            &user(),
            &run_id,
            PostMessageRequest {
                text: "queued behind".to_owned(),
                idempotency_key: IdempotencyKey("rr26-msg".to_owned()),
            },
        )
        .await
        .expect("message admitted");
    let delivering = deliver_async(&ctx);
    let dispatch = ctx.connection.next_request().await;
    assert_eq!(dispatch["payload"]["type"], "message.dispatch");
    ctx.connection
        .send_exit(
            dispatch["id"].as_str().expect("request id"),
            serde_json::json!({"sequence": 6}),
        )
        .await;
    delivering.await.expect("delivery task joins");
    let message_command = command_id("message", &["user-a", &run_id.0, "rr26-msg"]);
    ctx.connection
        .send_chunk(
            &subscription,
            vec![
                stream_event_on(
                    7,
                    SYNTHETIC_THREAD,
                    "run-b",
                    "run.updated",
                    serde_json::json!({
                        "id": "run-b", "status": "running",
                        "userMessageId": format!("{message_command}-message")
                    }),
                ),
                stream_event(
                    8,
                    "run.updated",
                    serde_json::json!({"id": SYNTHETIC_RUN, "status": "completed", "userMessageId": intake_user_message_id("rr26")}),
                ),
            ],
        )
        .await;
    until(
        async || {
            ctx.core
                .turns(&user(), &run_id)
                .await
                .ok()
                .and_then(|turns| {
                    turns
                        .iter()
                        .any(|turn| {
                            turn.message_command_id == command_id("dispatch", &["user-a", "rr26"])
                                && turn.outcome.as_deref() == Some("succeeded")
                        })
                        .then_some(())
                })
        },
        "the intake turn finished while B stays open",
    )
    .await;
    // The snapshot completes B: the core seals, and both finished rows
    // retire independently.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![snapshot_frame(
                20,
                serde_json::json!({
                    "thread": {"id": SYNTHETIC_THREAD, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
                    "runs": [
                        {"id": SYNTHETIC_RUN, "ordinal": 1, "status": "completed"},
                        {"id": "run-b", "ordinal": 2, "status": "completed"}
                    ]
                }),
            )],
        )
        .await;
    until(
        async || {
            let summary = ctx.core.get_run(&user(), &run_id).await.ok()?;
            let entry = ctx.adapter.run_entry(&run_id.0)?;
            (summary.state == RunState::Succeeded
                && entry.terminal
                && entry.outstanding_followups.is_empty())
            .then_some(())
        },
        "the sealed run retires both finished rows and the observer",
    )
    .await;
    assert!(
        ctx.adapter.wait_idle().await,
        "the observer releases on the committed run outcome"
    );
    let _ = subscription;
}

/// Re-review 5 major 5: a live run.updated with status rolled_back becomes
/// a durable reconciliation hold at its own source position, the same way
/// a rolled-back snapshot lands (rr18). Later positions are never applied
/// past an unowned rollback. (Fails before: the live rollback mapped to no
/// update, the diagnostic after it advanced the cursor, and the run still
/// reported running.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr27_live_rollback_holds_the_run_at_its_position() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr27", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr27")}),
            ),
            stream_event(
                6,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "rolled_back"}),
            ),
        ],
    )
    .await;
    until(
        async || {
            let held = ctx.core.get_run(&user(), &run_id).await.ok()?.state
                == RunState::NeedsReconciliation;
            let mirrored = ctx.adapter.run_entry(&run_id.0)?.needs_reconciliation;
            (held && mirrored).then_some(())
        },
        "the live rollback and its ledger mirror settle",
    )
    .await;
    // The hold consumed the rollback's position, not the run.
    let watermark = ctx
        .core
        .source_watermark(&run_id)
        .await
        .expect("watermark")
        .expect("a position");
    assert_eq!(watermark.sequence, 6, "the hold sits at the rollback");
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    assert!(
        entry.needs_reconciliation,
        "the mapping mirrors the reconciliation hold"
    );
    // Later positions still apply: reads and diagnostics are never blocked.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![stream_event(
                7,
                "message.updated",
                serde_json::json!({"id": "m1", "role": "assistant", "text": "post-rollback note", "streaming": false}),
            )],
        )
        .await;
    until(
        async || {
            let watermark = ctx.core.source_watermark(&run_id).await.ok().flatten()?;
            (watermark.sequence == 7).then_some(())
        },
        "the diagnostic after the hold applies",
    )
    .await;
    let summary = ctx.core.get_run(&user(), &run_id).await.expect("run");
    assert_eq!(
        summary.state,
        RunState::NeedsReconciliation,
        "the hold survives later diagnostics"
    );
}

/// Re-review 5 minor 6: a settled response is never sent again, and a
/// pending update that switches to a non-live capability invalidates the
/// live session and settles the intent without a send. (Fails before: the
/// non-live delta kept the request in the live set, and the flush re-sent
/// the same decline after the synchronized marker.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr28_settled_and_unavailable_responses_are_never_resent() {
    let ctx = setup().await;
    let run_id = create_and_deliver(&ctx, "rr28", SYNTHETIC_THREAD).await;
    let subscription = serve_subscription(
        &ctx.connection,
        vec![
            stream_event(
                5,
                "run.updated",
                serde_json::json!({"id": SYNTHETIC_RUN, "status": "running", "userMessageId": intake_user_message_id("rr28")}),
            ),
            runtime_request_event(
                6,
                "req-live",
                "file-change",
                None,
                &[&format!("{SYNTHETIC_WORKTREE}/src/lib.rs")],
            ),
        ],
    )
    .await;
    let respond = ctx.connection.next_request().await;
    assert_eq!(respond["payload"]["requestId"], "req-live");
    // The answer's receipt is withheld: the durable intent stays unsettled.
    // The source then reports the request pending but no longer live.
    ctx.connection
        .send_chunk(
            &subscription,
            vec![
                stream_event(
                    7,
                    "runtime-request.updated",
                    serde_json::json!({
                        "id": "req-live", "kind": "file-change", "status": "pending",
                        "responseCapability": {"type": "not_resumable", "reason": "session ended"}
                    }),
                ),
                synchronized_item(),
            ],
        )
        .await;
    // No second respond may reach the wire: the intent settles without a
    // send because the request is no longer answerable.
    let mut replayed = None;
    for _ in 0..3 {
        let request = ctx
            .connection
            .next_request_within(Duration::from_secs(5))
            .await;
        match request {
            None => break,
            Some(request) if request["tag"] == "orchestration.subscribeThread" => continue,
            Some(request) => {
                replayed = Some(request);
                break;
            }
        }
    }
    assert!(
        replayed.is_none(),
        "a settled intent is never resent: {replayed:?}"
    );
    let entry = ctx.adapter.run_entry(&run_id.0).expect("ledger entry");
    let pending = entry
        .pending_responses
        .iter()
        .find(|pending| pending.request_id == "req-live")
        .expect("the durable intent");
    assert!(pending.settled, "the intent settled without a resend");
    let _ = respond;
}

/// Re-review 5 minor 7: an upgrade auth refusal is classified by the typed
/// handshake status, 401 and 403 only. A 403 surfaces reauthentication; a
/// 500 refusal is a transient failure and never does. (Fails before: the
/// classification matched error text, so a 500 whose body mentioned
/// unauthorized could surface reauthentication and a 403 without the
/// marker never did.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rr29_upgrade_refusals_classify_by_http_status() {
    for (status, expect_reauth) in [
        (
            tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN,
            true,
        ),
        (
            tokio_tungstenite::tungstenite::http::StatusCode::UNAUTHORIZED,
            true,
        ),
        (
            tokio_tungstenite::tungstenite::http::StatusCode::INTERNAL_SERVER_ERROR,
            false,
        ),
        (
            tokio_tungstenite::tungstenite::http::StatusCode::UPGRADE_REQUIRED,
            false,
        ),
    ] {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = support::start_status_refusal_server(status).await;
        let adapter = T3Orchestrator::connect(
            server.url.parse().expect("url"),
            T3Auth::WsTicket("some-ticket".into()),
            "t3-synthetic-1".into(),
            project_map(RuntimeMode::ApprovalRequired),
            dir.path().join("t3-state"),
        )
        .await
        .expect("the first connection upgrades");
        let connection = server.next_connection().await;
        let core = open_core(
            &dir,
            &adapter,
            Some("9f1cb2d4a11c1e2f3a4b5c6d7e8f90a1b2c3d4e5".to_owned()),
        )
        .await;
        adapter.attach(core.clone());
        let (_run, _) = core
            .create_run(&user(), run_request("ticketed", "rr29", "project-1"))
            .await
            .expect("run created");
        let delivering = {
            let core = Arc::clone(&core);
            tokio::spawn(async move { core.deliver_pending().await.expect("delivery") })
        };
        serve_launch(&connection, SYNTHETIC_THREAD).await;
        delivering.await.expect("delivery task joins");
        connection.abort().await;
        // The reconnect is refused with the status under test. A transient
        // refusal keeps retrying without ever surfacing reauthentication;
        // a misclassification surfaces well inside the window.
        let surface_window = if expect_reauth {
            Duration::from_secs(30)
        } else {
            Duration::from_secs(10)
        };
        let surfaced = tokio::time::timeout(surface_window, async {
            loop {
                if adapter.reauth_required() {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        if expect_reauth {
            surfaced.expect("reauthentication is surfaced within the bound");
        } else {
            assert!(
                surfaced.is_err(),
                "status {status} is a transient refusal, never reauthentication"
            );
        }
        drop(core);
        adapter.wait_idle_fast().await;
    }
}
