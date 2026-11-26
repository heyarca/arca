//! State machine and recovery tests for the Harness core, using the fake orchestrator,
//! the fake executor and an advancing test clock against temporary SQLite databases.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arca_harness::HarnessCore;
use arca_harness::clock::TestClock;
use arca_harness::executor::{
    ActionExecutor, ApprovedExecution, ExecuteError, ExecutorBehavior, FakeExecutor,
};
use arca_harness::orchestrator::{
    DispatchBehavior, FakeOrchestrator, OrchestratorUpdate, RecordedCall, SourcePosition,
    command_id,
};
use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{
    ApprovalAction, ApprovalDecision, ApprovalRespondRequest, ApprovalState, ApprovalSummary,
    CreateRunRequest, EventsPage, HarnessError, HarnessService, IdempotencyKey, PostMessageRequest,
    ProjectId, RUN_TITLE_MAX_CHARS, RunEventKind, RunId, RunState, StopRunRequest, ThreadId,
    UserId,
};
use time::Duration;
use time::OffsetDateTime;

struct AllowAllPolicy;

impl ProjectPolicy for AllowAllPolicy {
    fn authorize(
        &self,
        _user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        Ok(AuthorizedProject {
            id: project.clone(),
            repo_path: PathBuf::from("/tmp/synthetic-repo"),
            base_ref: Some("main".into()),
        })
    }
}

/// Denies every project; used to prove a refused project leaves nothing behind.
struct DenyAllPolicy;

impl ProjectPolicy for DenyAllPolicy {
    fn authorize(
        &self,
        _user: &UserId,
        _project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        Err(HarnessError::Forbidden)
    }
}

/// Executor double whose execute call blocks until the test releases the gate, so claims,
/// stop races and retries can be observed mid-flight.
struct GatedExecutor {
    senders: std::sync::Mutex<Vec<tokio::sync::watch::Sender<bool>>>,
    receivers: tokio::sync::Mutex<Vec<tokio::sync::watch::Receiver<bool>>>,
    calls: std::sync::atomic::AtomicUsize,
}

impl GatedExecutor {
    fn new(holds: usize) -> Self {
        let mut senders = Vec::new();
        let mut receivers = Vec::new();
        for _ in 0..holds {
            let (sender, receiver) = tokio::sync::watch::channel(false);
            senders.push(sender);
            receivers.push(receiver);
        }
        Self {
            senders: std::sync::Mutex::new(senders),
            receivers: tokio::sync::Mutex::new(receivers),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn release(&self) {
        for sender in self.senders.lock().unwrap().drain(..) {
            let _ = sender.send(true);
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl ActionExecutor for GatedExecutor {
    async fn execute(&self, _execution: &ApprovedExecution) -> Result<(), ExecuteError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut receiver = self
            .receivers
            .lock()
            .await
            .pop()
            .expect("a gate is available for every execution");
        while !*receiver.borrow_and_update() {
            receiver
                .changed()
                .await
                .expect("the test harness keeps the gate sender alive");
        }
        Ok(())
    }
}

struct Ctx {
    _dir: tempfile::TempDir,
    db_path: PathBuf,
    orchestrator: Arc<FakeOrchestrator>,
    executor: Arc<FakeExecutor>,
    clock: Arc<TestClock>,
    core: Arc<HarnessCore>,
}

async fn setup() -> Ctx {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(FakeExecutor::new());
    let clock = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    Ctx {
        _dir: dir,
        db_path,
        orchestrator,
        executor,
        clock,
        core,
    }
}

fn user_a() -> UserId {
    UserId("user-a".into())
}

fn user_b() -> UserId {
    UserId("user-b".into())
}

fn run_request(text: &str, key: &str) -> CreateRunRequest {
    CreateRunRequest {
        project_id: ProjectId("project-1".into()),
        text: text.into(),
        idempotency_key: IdempotencyKey(key.into()),
    }
}

fn approve_request(key: &str) -> ApprovalRespondRequest {
    ApprovalRespondRequest {
        decision: ApprovalDecision::Approve,
        idempotency_key: IdempotencyKey(key.into()),
    }
}

fn reject_request(key: &str) -> ApprovalRespondRequest {
    ApprovalRespondRequest {
        decision: ApprovalDecision::Reject,
        idempotency_key: IdempotencyKey(key.into()),
    }
}

fn push_action() -> ApprovalAction {
    ApprovalAction::GitPush {
        remote: "origin".into(),
        branch: "feature/synthetic".into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
    }
}

/// A source position on the run's own mapped thread.
async fn source_for(
    core: &Arc<HarnessCore>,
    user: &UserId,
    run_id: &RunId,
    sequence: u64,
) -> SourcePosition {
    let run = core.get_run(user, run_id).await.unwrap();
    let thread_id: ThreadId = run.thread_id.expect("dispatched run has a thread");
    SourcePosition {
        backend_instance: "test-backend".into(),
        thread_id,
        sequence,
    }
}

async fn apply(
    core: &Arc<HarnessCore>,
    user: &UserId,
    run_id: &RunId,
    sequence: u64,
    update: OrchestratorUpdate,
) {
    let source = source_for(core, user, run_id, sequence).await;
    core.apply_update(run_id, source, update).await.unwrap();
}

async fn apply_err(
    core: &Arc<HarnessCore>,
    user: &UserId,
    run_id: &RunId,
    sequence: u64,
    update: OrchestratorUpdate,
) -> HarnessError {
    let source = source_for(core, user, run_id, sequence).await;
    core.apply_update(run_id, source, update).await.unwrap_err()
}

async fn expect_events(
    core: &Arc<HarnessCore>,
    user: &UserId,
    run_id: &RunId,
) -> Vec<RunEventKind> {
    let page = core.events_after(user, run_id, None).await.unwrap();
    let EventsPage::Events { events } = page else {
        panic!("expected an events page");
    };
    events.into_iter().map(|event| event.kind).collect()
}

/// Creates a run for user-a and drives it to `running`.
async fn running_run(ctx: &Ctx) -> RunId {
    let (summary, created) = ctx
        .core
        .create_run(&user_a(), run_request("build the thing", "key-run"))
        .await
        .unwrap();
    assert!(created);
    ctx.core.deliver_pending().await.unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    summary.run_id
}

/// Creates a run for user-a, drives it to `awaiting_approval` and returns the approval.
async fn pending_approval(ctx: &Ctx, key: &str) -> ApprovalSummary {
    let (summary, created) = ctx
        .core
        .create_run(
            &user_a(),
            run_request("ship the change", format!("key-{key}").as_str()),
        )
        .await
        .unwrap();
    assert!(created);
    ctx.core.deliver_pending().await.unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    let events = expect_events(&ctx.core, &user_a(), &summary.run_id).await;
    for kind in events {
        let RunEventKind::ApprovalRequested { approval } = kind else {
            continue;
        };
        return approval;
    }
    panic!("no approval was requested");
}

fn dispatch_command_id(call: &RecordedCall) -> &str {
    let RecordedCall::Dispatch { command_id, .. } = call else {
        panic!("a dispatch call was expected");
    };
    command_id.as_str()
}

#[tokio::test]
async fn create_run_reaches_queued_with_two_events() {
    let ctx = setup().await;
    let (summary, created) = ctx
        .core
        .create_run(&user_a(), run_request("build the login page", "key-1"))
        .await
        .unwrap();
    assert!(created);
    // The dispatch intent is delivered by the worker; drive one pass explicitly.
    ctx.core.deliver_pending().await.unwrap();
    let summary = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(summary.state, RunState::Queued);
    assert!(summary.thread_id.is_some());
    assert_eq!(summary.last_event_sequence, 2);
    let page = ctx
        .core
        .events_after(&user_a(), &summary.run_id, None)
        .await
        .unwrap();
    let EventsPage::Events { events } = page else {
        panic!("expected an events page");
    };
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].sequence, 1);
    assert_eq!(events[1].sequence, 2);
    assert!(
        matches!(&events[0].kind, RunEventKind::UserMessage { text } if text == "build the login page")
    );
    assert!(matches!(
        events[1].kind,
        RunEventKind::StateChanged {
            from: RunState::Accepted,
            to: RunState::Queued,
        }
    ));
}

#[tokio::test]
async fn same_key_same_body_returns_the_same_run() {
    let ctx = setup().await;
    let (first, created_first) = ctx
        .core
        .create_run(&user_a(), run_request("ship it", "key-2"))
        .await
        .unwrap();
    assert!(created_first);
    ctx.core.deliver_pending().await.unwrap();
    let first = ctx.core.get_run(&user_a(), &first.run_id).await.unwrap();
    let (second, created_second) = ctx
        .core
        .create_run(&user_a(), run_request("ship it", "key-2"))
        .await
        .unwrap();
    assert!(!created_second);
    assert_eq!(first.run_id, second.run_id);
    assert_eq!(second.state, RunState::Queued);
    assert_eq!(first.last_event_sequence, second.last_event_sequence);
}

#[tokio::test]
async fn same_key_different_body_conflicts() {
    let ctx = setup().await;
    ctx.core
        .create_run(&user_a(), run_request("first text", "key-3"))
        .await
        .unwrap();
    let error = ctx
        .core
        .create_run(&user_a(), run_request("second text", "key-3"))
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::IdempotencyConflict));
}

#[tokio::test]
async fn other_user_is_not_found() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("private work", "key-4"))
        .await
        .unwrap();
    assert!(matches!(
        ctx.core.get_run(&user_b(), &summary.run_id).await,
        Err(HarnessError::NotFound)
    ));
    assert!(matches!(
        ctx.core
            .events_after(&user_b(), &summary.run_id, None)
            .await,
        Err(HarnessError::NotFound)
    ));
    let stop = StopRunRequest {
        idempotency_key: IdempotencyKey("stop-b".into()),
    };
    assert!(matches!(
        ctx.core.stop_run(&user_b(), &summary.run_id, stop).await,
        Err(HarnessError::NotFound)
    ));
    let message = PostMessageRequest {
        text: "hello".into(),
        idempotency_key: IdempotencyKey("message-b".into()),
    };
    assert!(matches!(
        ctx.core
            .post_message(&user_b(), &summary.run_id, message)
            .await,
        Err(HarnessError::NotFound)
    ));
    let approval = pending_approval(&ctx, "4-approval").await;
    assert!(matches!(
        ctx.core
            .respond_approval(
                &user_b(),
                &approval.approval_id,
                approve_request("approve-b")
            )
            .await,
        Err(HarnessError::NotFound)
    ));
}

#[tokio::test]
async fn dispatch_rejection_fails_the_run_with_an_error_event() {
    let ctx = setup().await;
    ctx.orchestrator
        .set_dispatch_behavior(DispatchBehavior::Rejected);
    let (summary, created) = ctx
        .core
        .create_run(&user_a(), run_request("doomed work", "key-5"))
        .await
        .unwrap();
    assert!(created);
    // Intake is accepted; the rejection arrives with the delivered dispatch.
    assert_eq!(summary.state, RunState::Accepted);
    ctx.core.deliver_pending().await.unwrap();
    let summary = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(summary.state, RunState::Failed);
    let kinds = expect_events(&ctx.core, &user_a(), &summary.run_id).await;
    assert_eq!(kinds.len(), 3);
    // The terminal transition is the last event; the diagnostic precedes it.
    assert!(
        matches!(&kinds[1], RunEventKind::Error { code, .. } if code == "orchestratorRejected")
    );
    assert!(matches!(
        kinds[2],
        RunEventKind::StateChanged {
            from: RunState::Accepted,
            to: RunState::Failed,
        }
    ));
}

#[tokio::test]
async fn update_sequence_reaches_succeeded_with_contiguous_sequences() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::AgentMessage {
            text: "editing now".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::Completed,
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    assert_eq!(run.last_event_sequence, 5);
    let page = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    let EventsPage::Events { events } = page else {
        panic!("expected an events page");
    };
    let sequences: Vec<u64> = events.iter().map(|event| event.sequence).collect();
    assert_eq!(sequences, vec![1, 2, 3, 4, 5]);
    assert!(matches!(
        events[1].kind,
        RunEventKind::StateChanged {
            from: RunState::Accepted,
            to: RunState::Queued,
        }
    ));
    assert!(matches!(
        events[2].kind,
        RunEventKind::StateChanged {
            from: RunState::Queued,
            to: RunState::Running,
        }
    ));
    assert!(matches!(events[3].kind, RunEventKind::AgentMessage { .. }));
    assert!(matches!(
        events[4].kind,
        RunEventKind::StateChanged {
            from: RunState::Running,
            to: RunState::Succeeded,
        }
    ));
}

#[tokio::test]
async fn completed_on_a_queued_run_is_rejected_without_change() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("queued work", "key-8"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Completed,
    )
    .await;
    assert!(matches!(
        error,
        HarnessError::InvalidTransition {
            from: RunState::Queued,
            to: RunState::Succeeded,
        }
    ));
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert_eq!(run.last_event_sequence, 2);
}

#[tokio::test]
async fn approval_approve_runs_the_executor_once_and_returns_to_running() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "9").await;
    let summary = ctx
        .core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("approve-9"),
        )
        .await
        .unwrap();
    assert_eq!(summary.state, ApprovalState::Succeeded);
    let calls = ctx.executor.calls();
    assert_eq!(calls.len(), 1);
    let ApprovedExecution {
        run_id,
        project,
        action,
        action_digest,
        approver,
    } = &calls[0];
    assert_eq!(run_id, &approval.run_id);
    assert_eq!(action, &push_action());
    assert_eq!(approver, &user_a());
    assert_eq!(project.id, ProjectId("project-1".into()));
    assert_eq!(project.repo_path, Path::new("/tmp/synthetic-repo"));
    assert_eq!(action_digest.len(), 64);
    let run = ctx.core.get_run(&user_a(), &approval.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let kinds = expect_events(&ctx.core, &user_a(), &approval.run_id).await;
    assert!(matches!(
        kinds[kinds.len() - 4],
        RunEventKind::ApprovalResolved { .. }
    ));
    assert!(matches!(
        kinds[kinds.len() - 3],
        RunEventKind::ApprovalResolved { .. }
    ));
    assert!(matches!(
        kinds[kinds.len() - 2],
        RunEventKind::ApprovalResolved { .. }
    ));
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::AwaitingApproval,
            to: RunState::Running,
        }
    ));
}

#[tokio::test]
async fn approve_with_unknown_outcome_needs_reconciliation() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "10").await;
    ctx.executor.set_behavior(ExecutorBehavior::Unknown);
    let summary = ctx
        .core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("approve-10"),
        )
        .await
        .unwrap();
    assert_eq!(summary.state, ApprovalState::NeedsReconciliation);
    let run = ctx.core.get_run(&user_a(), &approval.run_id).await.unwrap();
    // The run goes on a reconciliation hold instead of resuming.
    assert_eq!(run.state, RunState::AwaitingApproval);
}

#[tokio::test]
async fn approval_rejection_never_runs_the_executor() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "11").await;
    let summary = ctx
        .core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            reject_request("reject-11"),
        )
        .await
        .unwrap();
    assert_eq!(summary.state, ApprovalState::Rejected);
    assert!(ctx.executor.calls().is_empty());
    let run = ctx.core.get_run(&user_a(), &approval.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
}

#[tokio::test]
async fn expired_approval_returns_approval_expired() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "12").await;
    ctx.clock.advance(Duration::seconds(601));
    let error = ctx
        .core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("approve-12"),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::ApprovalExpired));
    let run = ctx.core.get_run(&user_a(), &approval.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let kinds = expect_events(&ctx.core, &user_a(), &approval.run_id).await;
    assert!(matches!(
        kinds[kinds.len() - 2],
        RunEventKind::ApprovalResolved {
            state: ApprovalState::Expired,
            ..
        }
    ));
    let retry = ctx
        .core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("approve-12"),
        )
        .await
        .unwrap_err();
    assert!(matches!(retry, HarnessError::ApprovalExpired));
}

#[tokio::test]
async fn consumed_approval_answers_by_key() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "13").await;
    let first = ctx
        .core
        .respond_approval(&user_a(), &approval.approval_id, approve_request("key-a"))
        .await
        .unwrap();
    let conflict = ctx
        .core
        .respond_approval(&user_a(), &approval.approval_id, approve_request("key-b"))
        .await
        .unwrap_err();
    assert!(matches!(conflict, HarnessError::ApprovalConsumed));
    let again = ctx
        .core
        .respond_approval(&user_a(), &approval.approval_id, approve_request("key-a"))
        .await
        .unwrap();
    assert_eq!(first, again);
    assert_eq!(ctx.executor.calls().len(), 1);
}

#[tokio::test]
async fn stop_persists_an_intent_and_terminal_proof_moves_the_run() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let stop = StopRunRequest {
        idempotency_key: IdempotencyKey("stop-1".into()),
    };
    let summary = ctx.core.stop_run(&user_a(), &run_id, stop).await.unwrap();
    // The receipt alone does not stop the run; the state holds until terminal proof.
    assert_eq!(summary.state, RunState::Running);
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // The persisted stop intent bars new messages immediately.
    let message = PostMessageRequest {
        text: "late message".into(),
        idempotency_key: IdempotencyKey("message-after-stop".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        HarnessError::InvalidTransition {
            from: RunState::Running,
            to: RunState::Running,
        }
    ));
    // Terminal proof from the orchestrator completes the stop.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Stopped,
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
}

#[tokio::test]
async fn message_posting_is_idempotent_per_key() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("queued work", "key-15"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let summary = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    let message = PostMessageRequest {
        text: "continue".into(),
        idempotency_key: IdempotencyKey("message-1".into()),
    };
    let first = ctx
        .core
        .post_message(&user_a(), &summary.run_id, message.clone())
        .await
        .unwrap();
    assert_eq!(first.last_event_sequence, 3);
    let again = ctx
        .core
        .post_message(&user_a(), &summary.run_id, message)
        .await
        .unwrap();
    assert_eq!(first, again);
    let conflict = PostMessageRequest {
        text: "changed".into(),
        idempotency_key: IdempotencyKey("message-1".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &summary.run_id, conflict)
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::IdempotencyConflict));
    let kinds = expect_events(&ctx.core, &user_a(), &summary.run_id).await;
    let user_messages = kinds
        .iter()
        .filter(|kind| matches!(kind, RunEventKind::UserMessage { .. }))
        .count();
    assert_eq!(user_messages, 2);
}

#[tokio::test]
async fn reopen_marks_running_runs_needs_reconciliation() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let run = reopened.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    let kinds = expect_events(&reopened, &user_a(), &run_id).await;
    // The diagnostic precedes the non-terminal state change.
    let RunEventKind::Error { code, .. } = &kinds[kinds.len() - 2] else {
        panic!("expected an error event");
    };
    assert_eq!(code, "processRestarted");
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::Running,
            to: RunState::NeedsReconciliation,
        }
    ));
    assert_eq!(ctx.orchestrator.dispatch_calls().len(), 1);
}

#[tokio::test]
async fn events_after_a_future_cursor_returns_a_snapshot() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("snapshot work", "key-17"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let page = ctx
        .core
        .events_after(&user_a(), &summary.run_id, Some(2))
        .await
        .unwrap();
    let EventsPage::Events { events } = page else {
        panic!("expected an events page for the current cursor");
    };
    assert!(events.is_empty());
    let page = ctx
        .core
        .events_after(&user_a(), &summary.run_id, Some(3))
        .await
        .unwrap();
    let EventsPage::Snapshot { run, events } = page else {
        panic!("expected a snapshot for a future cursor");
    };
    assert_eq!(run.run_id, summary.run_id);
    assert_eq!(run.last_event_sequence, 2);
    assert_eq!(events.len(), 2);
}

#[tokio::test]
async fn broadcast_delivers_committed_events_in_order() {
    let ctx = setup().await;
    let mut receiver = ctx.core.subscribe();
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("streamed work", "key-18"))
        .await
        .unwrap();
    let first = receiver.recv().await.unwrap();
    assert_eq!(first.run_id, summary.run_id);
    assert_eq!(first.sequence, 1);
    // The dispatch receipt commits the second event from the delivery pass.
    ctx.core.deliver_pending().await.unwrap();
    let second = receiver.recv().await.unwrap();
    assert_eq!(second.sequence, 2);
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    let third = receiver.recv().await.unwrap();
    assert_eq!(third.sequence, 3);
    assert!(receiver.try_recv().is_err());
}

#[tokio::test]
async fn replayed_source_positions_are_deduplicated() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    // Sequence 1 (Started) was already applied; the replay changes nothing.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        1,
        OrchestratorUpdate::AgentMessage {
            text: "replayed text".into(),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    assert_eq!(run.last_event_sequence, 3);
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, 1);
    assert_eq!(watermark.backend_instance, "test-backend");
    // A fresh position applies and advances the watermark in the same commit.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Completed,
    )
    .await;
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, 2);
    let kinds = expect_events(&ctx.core, &user_a(), &run_id).await;
    assert!(
        !kinds
            .iter()
            .any(|kind| matches!(kind, RunEventKind::AgentMessage { .. }))
    );
}

#[tokio::test]
async fn run_lists_are_scoped_ordered_and_titles_are_cut() {
    let ctx = setup().await;
    let (old_run, _) = ctx
        .core
        .create_run(&user_a(), run_request("first run text", "key-list-1"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    ctx.clock.advance(Duration::seconds(1));
    let (b_run, _) = ctx
        .core
        .create_run(&user_b(), run_request("user b run", "key-list-b"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    ctx.clock.advance(Duration::seconds(1));
    let long_title = "\u{ac00}".repeat(150);
    let (new_run, _) = ctx
        .core
        .create_run(&user_a(), run_request(long_title.as_str(), "key-list-2"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();

    let list = ctx.core.list_runs(&user_a()).await.unwrap();
    assert_eq!(list.runs.len(), 2);
    assert_eq!(list.runs[0].run.run_id, new_run.run_id);
    assert_eq!(list.runs[1].run.run_id, old_run.run_id);
    let cut_title = list.runs[0].title.clone().unwrap();
    assert_eq!(cut_title.chars().count(), RUN_TITLE_MAX_CHARS);
    assert_eq!(cut_title, "\u{ac00}".repeat(RUN_TITLE_MAX_CHARS));
    assert_eq!(list.runs[1].title.as_deref(), Some("first run text"));

    let b_list = ctx.core.list_runs(&user_b()).await.unwrap();
    assert_eq!(b_list.runs.len(), 1);
    assert_eq!(b_list.runs[0].run.run_id, b_run.run_id);
    assert_eq!(b_list.runs[0].title.as_deref(), Some("user b run"));
}

// ---- Milestone B: per-finding tests -----------------------------------------------

/// Finding 1: a denied project causes neither intake nor dispatch.
#[tokio::test]
async fn denied_project_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(FakeExecutor::new());
    let clock = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(DenyAllPolicy),
    )
    .await
    .unwrap();
    let error = core
        .create_run(&user_a(), run_request("should not exist", "key-deny"))
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    let list = core.list_runs(&user_a()).await.unwrap();
    assert!(list.runs.is_empty());
    assert!(orchestrator.dispatch_calls().is_empty());
}

/// Finding 7: a dispatch outage leaves the run accepted with a pending intent, and delivery
/// is retried until the receipt, with the same command id.
#[tokio::test]
async fn dispatch_intents_are_delivered_by_the_worker_after_outages() {
    let ctx = setup().await;
    ctx.orchestrator
        .set_dispatch_behavior(DispatchBehavior::Unavailable);
    let (summary, created) = ctx
        .core
        .create_run(&user_a(), run_request("queued work", "key-outbox-1"))
        .await
        .unwrap();
    assert!(created);
    // Intake made no RPC at all; the intent is pending.
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Accepted);
    assert_eq!(ctx.orchestrator.dispatch_calls().len(), 0);
    // The first pass attempts with the outage still in place and keeps the intent.
    ctx.core.deliver_pending().await.unwrap();
    assert_eq!(ctx.orchestrator.dispatch_calls().len(), 1);
    assert_eq!(
        ctx.core
            .get_run(&user_a(), &summary.run_id)
            .await
            .unwrap()
            .state,
        RunState::Accepted
    );
    ctx.orchestrator
        .set_dispatch_behavior(DispatchBehavior::Succeed);
    ctx.core.wait_for_outbox().await.unwrap();
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert!(run.thread_id.is_some());
    // Both attempts carried the same stable command id.
    let calls = ctx.orchestrator.dispatch_calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        dispatch_command_id(&calls[0]),
        dispatch_command_id(&calls[1])
    );
    // A restart of the service finds the same pending intents; the second message of the
    // same run is dispatched after the first one.
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let message = PostMessageRequest {
        text: "follow up".into(),
        idempotency_key: IdempotencyKey("message-outbox-1".into()),
    };
    reopened
        .post_message(&user_a(), &summary.run_id, message)
        .await
        .unwrap();
    reopened.wait_for_outbox().await.unwrap();
    let calls = ctx.orchestrator.calls();
    let posts: Vec<&RecordedCall> = calls
        .iter()
        .filter(|call| matches!(call, RecordedCall::PostMessage { .. }))
        .collect();
    assert_eq!(posts.len(), 1);
}

/// Finding 7: a message is cached with its intent, delivered independently of the HTTP
/// caller, and same-key retries see the stored summary before and after delivery.
#[tokio::test]
async fn message_delivery_retries_until_receipt_without_double_rpc() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let message = PostMessageRequest {
        text: "later".into(),
        idempotency_key: IdempotencyKey("message-outbox-2".into()),
    };
    let summary = ctx
        .core
        .post_message(&user_a(), &run_id, message.clone())
        .await
        .unwrap();
    assert_eq!(summary.last_event_sequence, 4);
    // The event is committed even though the delivery is still pending; a same-key retry
    // returns the stored summary.
    let again = ctx
        .core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap();
    assert_eq!(summary, again);
    ctx.core.wait_for_outbox().await.unwrap();
    let calls = ctx.orchestrator.calls();
    let posts: Vec<&RecordedCall> = calls
        .iter()
        .filter(|call| matches!(call, RecordedCall::PostMessage { .. }))
        .collect();
    assert_eq!(posts.len(), 1);
    let again = ctx
        .core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "later".into(),
                idempotency_key: IdempotencyKey("message-outbox-2".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(summary, again);
    assert_eq!(posts.len(), 1);
}

/// Finding 2: the stop intent bars new work immediately, the cancellation is delivered with
/// retries, and only terminal proof stops the run.
#[tokio::test]
async fn stop_delivery_retries_until_receipt_and_blocks_new_work() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.orchestrator
        .fail_stop_with(Some("synthetic stop outage".into()));
    let stop = StopRunRequest {
        idempotency_key: IdempotencyKey("stop-outbox-1".into()),
    };
    let summary = ctx.core.stop_run(&user_a(), &run_id, stop).await.unwrap();
    assert_eq!(summary.state, RunState::Running);
    // The first delivery attempt fails against the outage and stays pending.
    ctx.core.deliver_pending().await.unwrap();
    assert_eq!(ctx.orchestrator.stop_calls().len(), 1);
    // New work is barred the moment the intent is persisted.
    let message = PostMessageRequest {
        text: "after stop".into(),
        idempotency_key: IdempotencyKey("message-stopped".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        HarnessError::InvalidTransition {
            from: RunState::Running,
            to: RunState::Running,
        }
    ));
    ctx.orchestrator.fail_stop_with(None);
    ctx.core.wait_for_outbox().await.unwrap();
    // One receipt total: the failed attempt plus the successful one, then no more retries.
    let attempts = ctx.orchestrator.stop_calls().len();
    assert_eq!(attempts, 2);
    ctx.core.deliver_pending().await.unwrap();
    assert_eq!(ctx.orchestrator.stop_calls().len(), attempts);
    // The same key replays the stored answer without touching the orchestrator.
    let stop = StopRunRequest {
        idempotency_key: IdempotencyKey("stop-outbox-1".into()),
    };
    ctx.core.stop_run(&user_a(), &run_id, stop).await.unwrap();
    assert_eq!(ctx.orchestrator.stop_calls().len(), attempts);
    // Terminal proof moves the run.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Stopped,
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
}

/// Finding 6: a stop completing during an approval execution leaves the terminal transition
/// as the last event of the run.
#[tokio::test]
async fn terminal_stays_last_event_when_a_stop_races_an_approval() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(GatedExecutor::new(1));
    let clock = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();

    let (summary, created) = core
        .create_run(&user_a(), run_request("race work", "key-race"))
        .await
        .unwrap();
    assert!(created);
    core.deliver_pending().await.unwrap();
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    let events = expect_events(&core, &user_a(), &summary.run_id).await;
    let approval = events
        .iter()
        .find_map(|kind| match kind {
            RunEventKind::ApprovalRequested { approval } => Some(approval.clone()),
            _ => None,
        })
        .expect("an approval was requested");

    // The claim is in flight while the user stops the run.
    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-race"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        3,
        OrchestratorUpdate::Stopped,
    )
    .await;
    executor.release();
    let responded = responder.await.unwrap().unwrap();
    assert_eq!(responded.state, ApprovalState::Succeeded);

    // The terminal transition is the last committed event; the approval resolution did not
    // append anything after it.
    let run = core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    let kinds = expect_events(&core, &user_a(), &summary.run_id).await;
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::AwaitingApproval,
            to: RunState::Stopped,
        }
    ));
    assert_eq!(kinds.len(), 8);
    // The decision itself is still durably recorded for the approver's key.
    let replayed = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-race"),
        )
        .await
        .unwrap();
    assert_eq!(replayed.state, ApprovalState::Succeeded);
    assert_eq!(executor.calls(), 1);
}

/// Finding 3 and 9: the claim binds the request key and digest in one transaction; a
/// same-key caller during execution joins the pending result instead of seeing "consumed",
/// a different key stays single-use, and the action digest and approver reach the executor.
#[tokio::test]
async fn approval_claim_binds_the_key_while_executing() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(GatedExecutor::new(1));
    let clock = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();

    let (summary, created) = core
        .create_run(&user_a(), run_request("claim work", "key-claim"))
        .await
        .unwrap();
    assert!(created);
    core.deliver_pending().await.unwrap();
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    let events = expect_events(&core, &user_a(), &summary.run_id).await;
    let approval = events
        .iter()
        .find_map(|kind| match kind {
            RunEventKind::ApprovalRequested { approval } => Some(approval.clone()),
            _ => None,
        })
        .expect("an approval was requested");

    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-claim"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // Same key during execution joins the pending result.
    let joined = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-claim"),
        )
        .await
        .unwrap();
    assert_eq!(joined.state, ApprovalState::Executing);
    // A different key is still single-use and cannot double-claim.
    let conflict = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-other"),
        )
        .await
        .unwrap_err();
    assert!(matches!(conflict, HarnessError::ApprovalConsumed));
    // A different body under the same key is a conflict, not a join.
    let changed = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            ApprovalRespondRequest {
                decision: ApprovalDecision::Reject,
                idempotency_key: IdempotencyKey("key-claim".into()),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(changed, HarnessError::IdempotencyConflict));

    executor.release();
    let finished = responder.await.unwrap().unwrap();
    assert_eq!(finished.state, ApprovalState::Succeeded);
    let calls = executor.calls();
    assert_eq!(calls, 1);
    let replayed = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-claim"),
        )
        .await
        .unwrap();
    assert_eq!(replayed.state, ApprovalState::Succeeded);
}

/// Finding 3 and 9: a crash between the claim and the executor outcome is finalized by
/// recovery; the reserved key joins the recovered result and the run goes on a hold.
#[tokio::test]
async fn recovered_claim_finalizes_the_reserved_key_and_holds_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(GatedExecutor::new(1));
    let clock = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();

    let (summary, created) = core
        .create_run(&user_a(), run_request("crash claim work", "key-crash"))
        .await
        .unwrap();
    assert!(created);
    core.deliver_pending().await.unwrap();
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        &core,
        &user_a(),
        &summary.run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    let events = expect_events(&core, &user_a(), &summary.run_id).await;
    let approval = events
        .iter()
        .find_map(|kind| match kind {
            RunEventKind::ApprovalRequested { approval } => Some(approval.clone()),
            _ => None,
        })
        .expect("an approval was requested");

    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-crash"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    // Simulate the crash: drop the whole service while the executor is gated.
    drop(responder);
    drop(core);

    let reopened = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let run = reopened.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    // The recovered claim finalizes the reserved key to the recovered outcome.
    let joined = reopened
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-crash"),
        )
        .await
        .unwrap();
    assert_eq!(joined.state, ApprovalState::NeedsReconciliation);
    // The executor effect is never repeated.
    assert_eq!(executor.calls(), 1);
    // The hold blocks new work but keeps reads.
    let message = PostMessageRequest {
        text: "during hold".into(),
        idempotency_key: IdempotencyKey("message-hold".into()),
    };
    let error = reopened
        .post_message(&user_a(), &summary.run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        HarnessError::InvalidTransition {
            from: RunState::AwaitingApproval,
            to: RunState::AwaitingApproval,
        }
    ));
    let still_readable = reopened.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(still_readable.state, RunState::AwaitingApproval);
}

/// Finding 9: an approval recovery-expired at reopen answers ApprovalExpired to a fresh
/// key, not ApprovalConsumed.
#[tokio::test]
async fn recovery_expired_approval_answers_expired() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "rexp").await;
    ctx.clock.advance(Duration::seconds(601));
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let error = reopened
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-rexp"),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::ApprovalExpired));
    // The same key replays the same answer.
    let replayed = reopened
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-rexp"),
        )
        .await
        .unwrap_err();
    assert!(matches!(replayed, HarnessError::ApprovalExpired));
}

/// Finding 8: an unknown executor outcome puts the run on a reconciliation hold that blocks
/// new effects and turns but keeps reads.
#[tokio::test]
async fn unknown_outcome_holds_the_run_against_new_work() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "hold").await;
    ctx.executor.set_behavior(ExecutorBehavior::Unknown);
    let summary = ctx
        .core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-hold"),
        )
        .await
        .unwrap();
    assert_eq!(summary.state, ApprovalState::NeedsReconciliation);
    let run = ctx.core.get_run(&user_a(), &approval.run_id).await.unwrap();
    // The run does not silently resume from awaiting approval.
    assert_eq!(run.state, RunState::AwaitingApproval);
    let message = PostMessageRequest {
        text: "while held".into(),
        idempotency_key: IdempotencyKey("message-hold-2".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &approval.run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        HarnessError::InvalidTransition {
            from: RunState::AwaitingApproval,
            to: RunState::AwaitingApproval,
        }
    ));
    // A new approval request cannot start over the hold.
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &approval.run_id,
        3,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    assert!(matches!(
        error,
        HarnessError::InvalidTransition {
            from: RunState::AwaitingApproval,
            to: RunState::AwaitingApproval,
        }
    ));
    // Reads keep working.
    let kinds = expect_events(&ctx.core, &user_a(), &approval.run_id).await;
    assert!(kinds.iter().any(|kind| matches!(
        kind,
        RunEventKind::ApprovalResolved {
            state: ApprovalState::NeedsReconciliation,
            ..
        }
    )));
}

/// Finding 10: a queued run whose backend state is unknown at reopen is reconciled, not
/// left untouched.
#[tokio::test]
async fn queued_runs_are_reconciled_on_reopen() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("queued at restart", "key-qr"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let run = reopened.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
}

/// Finding 12: command ids separate operation domains and encode fields with lengths, so
/// separator-bearing fields cannot collide across domains or arities.
#[tokio::test]
async fn command_ids_domain_separate_and_length_delimited() {
    let a = command_id("dispatch", &["user\n1", "key"]);
    let b = command_id("message", &["user", "run\n1key"]);
    assert_ne!(a, b);
    let c = command_id(
        "dispatch",
        &[
            "user", "1
key",
        ],
    );
    assert_ne!(a, c);
    assert_ne!(b, c);
    // Same fields, different domain: different ids.
    assert_ne!(
        command_id("stop", &["u", "r", "k"]),
        command_id("message", &["u", "r", "k"])
    );
    // Stable for identical inputs.
    assert_eq!(
        command_id("dispatch", &["u", "k"]),
        command_id("dispatch", &["u", "k"])
    );
}
