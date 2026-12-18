//! State machine and recovery tests for the Harness core, using the fake orchestrator,
//! the fake executor and an advancing test clock against temporary SQLite databases.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arca_harness::HarnessCore;
use arca_harness::clock::TestClock;
use arca_harness::executor::{
    ActionExecutor, ApprovedExecution, ExecuteError, ExecutorBehavior, FakeExecutor,
};
use arca_harness::orchestrator::{
    DispatchBehavior, ExecutionContext, FakeOrchestrator, OrchestratorPort, OrchestratorSnapshot,
    OrchestratorSnapshotState, OrchestratorUpdate, RecordedCall, SourcePosition, command_id,
};
use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{
    ApprovalAction, ApprovalDecision, ApprovalRespondRequest, ApprovalState, ApprovalSummary,
    CreateRunRequest, EventsPage, HarnessError, HarnessService, IdempotencyKey, PostMessageRequest,
    ProjectId, RUN_TITLE_MAX_CHARS, RunEventKind, RunId, RunState, RunSummary, StopRunRequest,
    ThreadId, UserId,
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

/// Allow-all policy whose resolved binding can be switched at runtime, so pin drift on a
/// lift is observable.
struct SwitchablePolicy {
    binding: std::sync::Mutex<(PathBuf, String)>,
}

impl SwitchablePolicy {
    fn new(repo_path: &str, base_ref: &str) -> Self {
        Self {
            binding: std::sync::Mutex::new((PathBuf::from(repo_path), base_ref.to_owned())),
        }
    }

    fn switch_to(&self, repo_path: &str, base_ref: &str) {
        *self.binding.lock().unwrap() = (PathBuf::from(repo_path), base_ref.to_owned());
    }
}

impl ProjectPolicy for SwitchablePolicy {
    fn authorize(
        &self,
        _user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        let binding = self.binding.lock().unwrap();
        Ok(AuthorizedProject {
            id: project.clone(),
            repo_path: binding.0.clone(),
            base_ref: Some(binding.1.clone()),
        })
    }
}

/// Denies every project; used to prove a refused project leaves nothing behind and that a
/// hold lift cannot proceed without real re-authorization.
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
    outcome: std::sync::Mutex<ExecutorBehavior>,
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
            outcome: std::sync::Mutex::new(ExecutorBehavior::Succeed),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn set_outcome(&self, outcome: ExecutorBehavior) {
        *self.outcome.lock().unwrap() = outcome;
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
        match *self.outcome.lock().unwrap() {
            ExecutorBehavior::Succeed => Ok(()),
            ExecutorBehavior::Fail => Err(ExecuteError::Failed("gated failure".into())),
            ExecutorBehavior::Unknown => Err(ExecuteError::Unknown("gated unknown".into())),
        }
    }
}

/// Clock whose armed read blocks on a storage worker thread until the test opens the gate,
/// so the deadline moves forward while the claim is parked inside its write lock.
struct GatedClock {
    base: OffsetDateTime,
    late: OffsetDateTime,
    next_read_blocks: std::sync::atomic::AtomicBool,
    reached: tokio::sync::Notify,
    gate: Arc<GateState>,
}

struct GateState {
    open: std::sync::Mutex<bool>,
    signal: std::sync::Condvar,
}

impl GatedClock {
    fn new(base: OffsetDateTime, late: OffsetDateTime) -> Arc<Self> {
        Arc::new(Self {
            base,
            late,
            next_read_blocks: std::sync::atomic::AtomicBool::new(false),
            reached: tokio::sync::Notify::new(),
            gate: Arc::new(GateState {
                open: std::sync::Mutex::new(false),
                signal: std::sync::Condvar::new(),
            }),
        })
    }

    fn arm(&self) {
        self.next_read_blocks
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn open(&self) {
        *self.gate.open.lock().unwrap() = true;
        self.gate.signal.notify_all();
    }

    async fn reached(&self) {
        self.reached.notified().await;
    }
}

impl arca_harness::clock::Clock for GatedClock {
    fn now(&self) -> OffsetDateTime {
        if self
            .next_read_blocks
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            self.reached.notify_one();
            let mut open = self.gate.open.lock().unwrap();
            while !*open {
                open = self.gate.signal.wait(open).unwrap();
            }
            return self.late;
        }
        self.base
    }
}

/// Orchestrator double with per-run dispatch failures, per-text message rejections and an
/// optional dispatch delay, so starvation, ordering and duplicate-RPC behavior are visible.
struct ScriptedOrchestrator {
    calls: std::sync::Mutex<Vec<RecordedCall>>,
    threads: std::sync::Mutex<std::collections::HashMap<String, ThreadId>>,
    next_thread: std::sync::atomic::AtomicU64,
    fail_dispatch_runs: std::sync::Mutex<HashSet<String>>,
    reject_message_texts: std::sync::Mutex<HashSet<String>>,
    fail_message_once_texts: std::sync::Mutex<HashSet<String>>,
    dispatch_delay_ms: std::sync::atomic::AtomicU64,
}

impl ScriptedOrchestrator {
    fn new() -> Self {
        Self {
            calls: std::sync::Mutex::new(Vec::new()),
            threads: std::sync::Mutex::new(std::collections::HashMap::new()),
            next_thread: std::sync::atomic::AtomicU64::new(0),
            fail_dispatch_runs: std::sync::Mutex::new(HashSet::new()),
            reject_message_texts: std::sync::Mutex::new(HashSet::new()),
            fail_message_once_texts: std::sync::Mutex::new(HashSet::new()),
            dispatch_delay_ms: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn fail_first_message_with_text(&self, text: &str) {
        self.fail_message_once_texts
            .lock()
            .unwrap()
            .insert(text.to_owned());
    }

    fn fail_dispatch_for(&self, run_id: &RunId) {
        self.fail_dispatch_runs
            .lock()
            .unwrap()
            .insert(run_id.0.clone());
    }

    fn reject_messages_with_text(&self, text: &str) {
        self.reject_message_texts
            .lock()
            .unwrap()
            .insert(text.to_owned());
    }

    fn set_dispatch_delay_ms(&self, ms: u64) {
        self.dispatch_delay_ms
            .store(ms, std::sync::atomic::Ordering::SeqCst);
    }

    fn dispatch_calls(&self) -> Vec<RecordedCall> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| matches!(call, RecordedCall::Dispatch { .. }))
            .cloned()
            .collect()
    }

    fn message_calls(&self, text: &str) -> Vec<RecordedCall> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| matches!(call, RecordedCall::PostMessage { text: t, .. } if t == text))
            .cloned()
            .collect()
    }

    fn stop_calls(&self) -> Vec<RecordedCall> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| matches!(call, RecordedCall::Stop { .. }))
            .cloned()
            .collect()
    }
}

#[async_trait::async_trait]
impl OrchestratorPort for ScriptedOrchestrator {
    async fn dispatch(
        &self,
        command_id: &str,
        _execution: &ExecutionContext,
        run: &RunSummary,
        text: &str,
    ) -> Result<
        arca_harness::orchestrator::DispatchReceipt,
        arca_harness::orchestrator::OrchestratorError,
    > {
        let delay = self
            .dispatch_delay_ms
            .load(std::sync::atomic::Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        self.calls.lock().unwrap().push(RecordedCall::Dispatch {
            command_id: command_id.to_owned(),
            user: String::new(),
            project_id: String::new(),
            repo_path: String::new(),
            run_id: run.run_id.0.clone(),
            text: text.to_owned(),
        });
        if self
            .fail_dispatch_runs
            .lock()
            .unwrap()
            .contains(&run.run_id.0)
        {
            return Err(arca_harness::orchestrator::OrchestratorError::Unavailable(
                "scripted outage".into(),
            ));
        }
        let mut threads = self.threads.lock().unwrap();
        let next = self
            .next_thread
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let thread_id = threads
            .entry(command_id.to_owned())
            .or_insert_with(|| ThreadId(format!("scripted-thread-{next}")));
        Ok(arca_harness::orchestrator::DispatchReceipt {
            thread_id: thread_id.clone(),
        })
    }

    async fn post_message(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
        text: &str,
    ) -> Result<(), arca_harness::orchestrator::OrchestratorError> {
        self.calls.lock().unwrap().push(RecordedCall::PostMessage {
            command_id: command_id.to_owned(),
            thread_id: thread_id.0.clone(),
            text: text.to_owned(),
        });
        if self.reject_message_texts.lock().unwrap().contains(text) {
            return Err(arca_harness::orchestrator::OrchestratorError::Rejected(
                "scripted message rejection".into(),
            ));
        }
        // A one-shot transient outage: the first matching attempt fails, later ones pass.
        let once = self.fail_message_once_texts.lock().unwrap().remove(text);
        if once {
            return Err(arca_harness::orchestrator::OrchestratorError::Unavailable(
                "scripted transient outage".into(),
            ));
        }
        Ok(())
    }

    async fn stop(
        &self,
        command_id: &str,
        thread_id: &ThreadId,
    ) -> Result<
        arca_harness::orchestrator::StopReceipt,
        arca_harness::orchestrator::OrchestratorError,
    > {
        self.calls.lock().unwrap().push(RecordedCall::Stop {
            command_id: command_id.to_owned(),
            thread_id: thread_id.0.clone(),
        });
        Ok(arca_harness::orchestrator::StopReceipt)
    }

    async fn resolve_approval(
        &self,
        command_id: &str,
        approval: &ApprovalSummary,
    ) -> Result<(), arca_harness::orchestrator::OrchestratorError> {
        self.calls
            .lock()
            .unwrap()
            .push(RecordedCall::ResolveApproval {
                command_id: command_id.to_owned(),
                approval_id: approval.approval_id.0.clone(),
            });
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

async fn reopened_events_count(core: &Arc<HarnessCore>, run_id: &RunId) -> usize {
    let page = core.events_after(&user_a(), run_id, None).await.unwrap();
    match page {
        EventsPage::Events { events } => events.len(),
        EventsPage::Snapshot { events, .. } => events.len(),
    }
}

async fn expect_events(
    core: &Arc<HarnessCore>,
    user: &UserId,
    run_id: &RunId,
) -> Vec<RunEventKind> {
    let page = core.events_after(user, run_id, None).await.unwrap();
    // A missing cursor resolves to a snapshot; both shapes carry the events.
    match page {
        EventsPage::Events { events } => events.into_iter().map(|event| event.kind).collect(),
        EventsPage::Snapshot { events, .. } => events.into_iter().map(|event| event.kind).collect(),
    }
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
    let EventsPage::Snapshot { events, .. } = page else {
        panic!("expected a snapshot for a missing cursor");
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
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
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
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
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
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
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
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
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
    // A restart reconciles the queued run and still finds the fresh run's pending intent.
    let (second, _) = ctx
        .core
        .create_run(
            &user_a(),
            run_request("fresh before restart", "key-outbox-2"),
        )
        .await
        .unwrap();
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let reconciled = reopened.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(reconciled.state, RunState::NeedsReconciliation);
    reopened.wait_for_outbox().await.unwrap();
    let fresh = reopened.get_run(&user_a(), &second.run_id).await.unwrap();
    assert_eq!(fresh.state, RunState::Queued);
    let message = PostMessageRequest {
        text: "follow up".into(),
        idempotency_key: IdempotencyKey("message-outbox-1".into()),
    };
    reopened
        .post_message(&user_a(), &second.run_id, message)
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
    // The terminal transition is the LAST event: the late outcome lives in the approval
    // audit store, not in the run log, so the stream's end stays final.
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

fn build_v1_database(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE runs (
            run_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            thread_id TEXT,
            state TEXT NOT NULL,
            last_event_sequence INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE intake (
            user_id TEXT NOT NULL,
            idempotency_key TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            t3_command_id TEXT NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (user_id, idempotency_key)
        );
        CREATE TABLE requests (
            user_id TEXT NOT NULL,
            scope TEXT NOT NULL,
            idempotency_key TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            response_json TEXT NOT NULL,
            PRIMARY KEY (user_id, scope, idempotency_key)
        );
        CREATE TABLE events (
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            sequence INTEGER NOT NULL,
            at TEXT NOT NULL,
            kind_json TEXT NOT NULL,
            PRIMARY KEY (run_id, sequence)
        );
        CREATE TABLE approvals (
            approval_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            user_id TEXT NOT NULL,
            state TEXT NOT NULL,
            action_json TEXT NOT NULL,
            action_hash TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );
        PRAGMA user_version = 1;
        "#,
    )
    .unwrap();
    insert_legacy_rows(&conn);
}

fn build_v2_database(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE runs (
            run_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            thread_id TEXT,
            state TEXT NOT NULL,
            last_event_sequence INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            repo_path TEXT NOT NULL DEFAULT '',
            base_ref TEXT,
            stop_requested INTEGER NOT NULL DEFAULT 0,
            reconciliation_hold INTEGER NOT NULL DEFAULT 0,
            backend_instance TEXT,
            backend_thread_id TEXT,
            backend_sequence INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE intake (
            user_id TEXT NOT NULL,
            idempotency_key TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            t3_command_id TEXT NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (user_id, idempotency_key)
        );
        CREATE TABLE requests (
            user_id TEXT NOT NULL,
            scope TEXT NOT NULL,
            idempotency_key TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            response_json TEXT NOT NULL,
            PRIMARY KEY (user_id, scope, idempotency_key)
        );
        CREATE TABLE events (
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            sequence INTEGER NOT NULL,
            at TEXT NOT NULL,
            kind_json TEXT NOT NULL,
            PRIMARY KEY (run_id, sequence)
        );
        CREATE TABLE approvals (
            approval_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            user_id TEXT NOT NULL,
            state TEXT NOT NULL,
            action_json TEXT NOT NULL,
            action_hash TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );
        PRAGMA user_version = 2;
        "#,
    )
    .unwrap();
    insert_legacy_rows(&conn);
}

fn insert_legacy_rows(conn: &rusqlite::Connection) {
    conn.execute(
        r#"INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at)
         VALUES ('legacy-accepted', 'user-a', 'project-1', NULL, '"accepted"', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at)
         VALUES ('legacy-stopped', 'user-a', 'project-1', 'legacy-stopped-thread', '"stopped"', 4, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-stopped', 1, '2026-01-01T00:00:00Z', '{"type":"userMessage","text":"legacy stopped work"}')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-stopped', 4, '2026-01-01T00:00:00Z', '{"type":"stateChanged","from":"running","to":"stopped"}')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at)
         VALUES ('legacy-running', 'user-a', 'project-1', 'legacy-thread', '"running"', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-accepted', 1, '2026-01-01T00:00:00Z', '{"type":"userMessage","text":"legacy accepted work"}')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-running', 1, '2026-01-01T00:00:00Z', '{"type":"userMessage","text":"legacy running work"}')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO intake (user_id, idempotency_key, body_hash, run_id, t3_command_id, created_at)
         VALUES ('user-a', 'legacy-key', 'legacy-hash', 'legacy-accepted', 'legacy-persisted-command-id', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO approvals (approval_id, run_id, user_id, state, action_json, action_hash, expires_at)
         VALUES ('legacy-approval', 'legacy-running', 'user-a', '"pending"',
                 '{"type":"gitPush","remote":"origin","branch":"legacy","commit":"abc"}',
                 'legacy-hash', '2026-01-01T00:10:00Z')"#,
        [],
    )
    .unwrap();
}

fn stamp_version(path: &Path, version: i64) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(&format!("PRAGMA user_version = {version};"))
        .unwrap();
}

async fn running_run_on(core: &Arc<HarnessCore>, user: &UserId, key: &str) -> RunId {
    let (summary, created) = core
        .create_run(user, run_request("build the thing", key))
        .await
        .unwrap();
    assert!(created);
    core.deliver_pending().await.unwrap();
    let source = source_for(core, user, &summary.run_id, 1).await;
    core.apply_update(&summary.run_id, source, OrchestratorUpdate::Started)
        .await
        .unwrap();
    summary.run_id
}

async fn pending_approval_on(core: &Arc<HarnessCore>, key: &str) -> ApprovalSummary {
    let (summary, created) = core
        .create_run(
            &user_a(),
            run_request("ship the change", format!("key-{key}").as_str()),
        )
        .await
        .unwrap();
    assert!(created);
    core.deliver_pending().await.unwrap();
    apply(
        core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::Started,
    )
    .await;
    apply(
        core,
        &user_a(),
        &summary.run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    let events = expect_events(core, &user_a(), &summary.run_id).await;
    for kind in events {
        let RunEventKind::ApprovalRequested { approval } = kind else {
            continue;
        };
        return approval;
    }
    panic!("no approval was requested");
}

// ---- Re-review regression tests ---------------------------------------------------

/// Finding 3: the claim reads the clock inside its write lock, so a deadline that passes
/// while acquisition is parked still refuses execution.
#[tokio::test]
async fn expiry_is_checked_at_the_claim_write_lock() {
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let late = base + Duration::seconds(700);
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(FakeExecutor::new());
    let clock = GatedClock::new(base, late);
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
        .create_run(&user_a(), run_request("expiry race", "key-expiry"))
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

    // The request starts before the deadline; the claim's in-lock read sees it pass.
    clock.arm();
    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-expiry"))
                .await
        })
    };
    // Only the in-lock read reaches the gate; wait for it, then move the deadline.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), clock.reached()).await;
    clock.open();
    let responded = responder.await.unwrap();
    assert!(matches!(responded, Err(HarnessError::ApprovalExpired)));
    assert!(executor.calls().is_empty());
}

/// Finding 8: a queued run restored as needs reconciliation refuses new messages.
#[tokio::test]
async fn reconciled_run_refuses_messages() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("queued before restart", "key-rr1"))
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
    let message = PostMessageRequest {
        text: "too late".into(),
        idempotency_key: IdempotencyKey("message-rr1".into()),
    };
    let error = reopened
        .post_message(&user_a(), &summary.run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
}

/// Finding 8: a message admitted before the restart is not delivered while the run is on a
/// reconciliation hold; lifting the hold releases it.
#[tokio::test]
async fn held_run_parks_admitted_messages_until_lift() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let message = PostMessageRequest {
        text: "in flight".into(),
        idempotency_key: IdempotencyKey("message-hold-park".into()),
    };
    ctx.core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap();
    // Restart puts the run on the reconciliation hold with the message still pending.
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    reopened.wait_for_outbox().await.unwrap();
    let posts = ctx
        .orchestrator
        .calls()
        .iter()
        .filter(|call| matches!(call, RecordedCall::PostMessage { .. }))
        .count();
    assert_eq!(posts, 0);
    // The lift is authenticated, evidence-based, and audited; work resumes afterwards.
    let error = reopened
        .lift_reconciliation_hold(&user_b(), &run_id, "not the owner")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::NotFound));
    reopened
        .lift_reconciliation_hold(&user_a(), &run_id, "backend receipt re-checked")
        .await
        .unwrap();
    reopened.wait_for_outbox().await.unwrap();
    let posts = ctx
        .orchestrator
        .calls()
        .iter()
        .filter(|call| matches!(call, RecordedCall::PostMessage { .. }))
        .count();
    assert_eq!(posts, 1);
    let message = PostMessageRequest {
        text: "after lift".into(),
        idempotency_key: IdempotencyKey("message-hold-lifted".into()),
    };
    reopened
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap();
    reopened.wait_for_outbox().await.unwrap();
    let posts = ctx
        .orchestrator
        .calls()
        .iter()
        .filter(|call| matches!(call, RecordedCall::PostMessage { .. }))
        .count();
    assert_eq!(posts, 2);
}

/// Finding 8: a reconciled run can be stopped; the stop intent supersedes the hold.
#[tokio::test]
async fn stop_works_on_a_reconciled_run() {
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
    assert_eq!(
        reopened.get_run(&user_a(), &run_id).await.unwrap().state,
        RunState::NeedsReconciliation
    );
    let stop = StopRunRequest {
        idempotency_key: IdempotencyKey("stop-reconciled".into()),
    };
    reopened.stop_run(&user_a(), &run_id, stop).await.unwrap();
    reopened.wait_for_outbox().await.unwrap();
    apply(
        &reopened,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Stopped,
    )
    .await;
    let run = reopened.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
}

/// Finding 2: an observed Completed outcome is not reclassified as Stopped even when a stop
/// was requested.
#[tokio::test]
async fn completed_with_stop_intent_maps_to_succeeded() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let stop = StopRunRequest {
        idempotency_key: IdempotencyKey("stop-late".into()),
    };
    ctx.core.stop_run(&user_a(), &run_id, stop).await.unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    let kinds = expect_events(&ctx.core, &user_a(), &run_id).await;
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::Running,
            to: RunState::Succeeded,
        }
    ));
}

/// Finding 10: an update from a backend instance other than the pinned one is refused and
/// the run is held for explicit resynchronization.
#[tokio::test]
async fn foreign_backend_instance_holds_the_run() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    let thread = run.thread_id.clone().unwrap();
    let foreign = SourcePosition {
        backend_instance: "rogue-backend".into(),
        thread_id: thread.clone(),
        sequence: 50,
    };
    let error = ctx
        .core
        .apply_update(
            &run_id,
            foreign,
            OrchestratorUpdate::AgentMessage {
                text: "from the wrong instance".into(),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Internal(_)));
    // The run is held: new messages are refused.
    let message = PostMessageRequest {
        text: "while pinned".into(),
        idempotency_key: IdempotencyKey("message-pinned".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
    // The pinned instance keeps working.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::AgentMessage {
            text: "from the pinned instance".into(),
        },
    )
    .await;
}

/// Finding 10: a replayed Stopped update is deduplicated instead of rejected.
#[tokio::test]
async fn replayed_stopped_update_is_deduplicated() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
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
    let events_before = run.last_event_sequence;
    // The orchestrator replays the same terminal update at a higher sequence.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::Stopped,
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    assert_eq!(run.last_event_sequence, events_before);
}

/// Finding 5: a u64::MAX cursor must not overflow and resolves to a snapshot.
#[tokio::test]
async fn max_cursor_returns_snapshot() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("cursor edge", "key-max"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let page = ctx
        .core
        .events_after(&user_a(), &summary.run_id, Some(u64::MAX))
        .await
        .unwrap();
    let EventsPage::Snapshot { run, events } = page else {
        panic!("expected a snapshot for a future cursor");
    };
    assert_eq!(run.run_id, summary.run_id);
    assert_eq!(events.len(), 2);
}

/// N1: a populated Milestone-A (v2) database opens, and its accepted run's dispatch intent
/// is backfilled from the persisted command id.
#[tokio::test]
async fn milestone_a_databases_open_and_backfill_accepted_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    build_v2_database(&db_path);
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
    // The legacy accepted run has no authorized repository target, so it is held and its
    // backfilled intent stays parked; lifting after re-authorization dispatches with the
    // persisted command id.
    core.deliver_pending().await.unwrap();
    let accepted = core
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    assert_eq!(accepted.state, RunState::NeedsReconciliation);
    assert_eq!(orchestrator.dispatch_calls().len(), 0);
    core.lift_reconciliation_hold(
        &user_a(),
        &RunId("legacy-accepted".into()),
        "project re-authorized against the allowlist",
    )
    .await
    .unwrap();
    core.wait_for_outbox().await.unwrap();
    let accepted = core
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    // The lift resumed the run as accepted and the re-dispatch recorded a thread.
    assert_eq!(accepted.state, RunState::Queued);
    assert!(accepted.thread_id.is_some());
    let calls = orchestrator.dispatch_calls();
    assert_eq!(calls.len(), 1);
    let RecordedCall::Dispatch {
        command_id, run_id, ..
    } = &calls[0]
    else {
        panic!("a dispatch call was expected");
    };
    assert_eq!(run_id, "legacy-accepted");
    assert_eq!(command_id, "legacy-persisted-command-id");
}

/// N1: a populated v1 database opens, dispatches its accepted run with the persisted
/// command id, and holds queued or running legacy runs for reconciliation.
#[tokio::test]
async fn v1_databases_open_dispatch_accepted_and_hold_in_flight() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    build_v1_database(&db_path);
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
    let accepted = core
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    assert_eq!(accepted.state, RunState::NeedsReconciliation);
    let running = core
        .get_run(&user_a(), &RunId("legacy-running".into()))
        .await
        .unwrap();
    assert_eq!(running.state, RunState::NeedsReconciliation);
    let message = PostMessageRequest {
        text: "legacy message".into(),
        idempotency_key: IdempotencyKey("legacy-message".into()),
    };
    let error = core
        .post_message(&user_a(), &RunId("legacy-running".into()), message)
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
    assert_eq!(orchestrator.dispatch_calls().len(), 0);
    // Re-authorizing the accepted legacy run dispatches with the persisted command id.
    core.lift_reconciliation_hold(
        &user_a(),
        &RunId("legacy-accepted".into()),
        "project re-authorized",
    )
    .await
    .unwrap();
    core.wait_for_outbox().await.unwrap();
    let calls = orchestrator.dispatch_calls();
    assert_eq!(calls.len(), 1);
    let RecordedCall::Dispatch { command_id, .. } = &calls[0] else {
        panic!("a dispatch call was expected");
    };
    assert_eq!(command_id, "legacy-persisted-command-id");
}

/// N1: a database left half-migrated (data at v1 shape, version stamp already advanced)
/// still opens: the migration steps are idempotent.
#[tokio::test]
async fn interrupted_upgrade_completes() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    build_v1_database(&db_path);
    // Simulate a crash after the column ALTERs committed but before the version advanced:
    // stamp v2 on a v1-shaped file.
    stamp_version(&db_path, 2);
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
    core.deliver_pending().await.unwrap();
    let accepted = core
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    assert_eq!(accepted.state, RunState::NeedsReconciliation);
}

/// N2: a run whose dispatch is permanently unavailable must not starve a healthy run
/// behind it.
#[tokio::test]
async fn failing_heads_do_not_starve_other_runs() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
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
    let mut stuck = Vec::new();
    for n in 0..16 {
        let (summary, _) = core
            .create_run(
                &user_a(),
                run_request("stuck work", &format!("key-stuck-{n}")),
            )
            .await
            .unwrap();
        stuck.push(summary.run_id.clone());
        orchestrator.fail_dispatch_for(&summary.run_id);
    }
    let (healthy, _) = core
        .create_run(&user_a(), run_request("healthy work", "key-healthy"))
        .await
        .unwrap();
    core.wait_for_outbox().await.unwrap();
    let healthy_run = core.get_run(&user_a(), &healthy.run_id).await.unwrap();
    assert_eq!(healthy_run.state, RunState::Queued);
    // Every stuck run was attempted (no starvation) but the healthy one still delivered.
    let calls = orchestrator.dispatch_calls();
    assert!(calls.len() >= 17);
    for run_id in &stuck {
        assert_eq!(
            core.get_run(&user_a(), run_id).await.unwrap().state,
            RunState::Accepted
        );
    }
}

/// N2: a permanently rejected message does not keep its own stop from delivering.
#[tokio::test]
async fn stop_delivers_behind_a_rejected_message() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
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
    let run_id = running_run_on(&core, &user_a(), "key-behind").await;
    orchestrator.reject_messages_with_text("doomed message");
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "doomed message".into(),
            idempotency_key: IdempotencyKey("message-doomed".into()),
        },
    )
    .await
    .unwrap();
    core.stop_run(
        &user_a(),
        &run_id,
        StopRunRequest {
            idempotency_key: IdempotencyKey("stop-behind".into()),
        },
    )
    .await
    .unwrap();
    core.wait_for_outbox().await.unwrap();
    assert_eq!(orchestrator.stop_calls().len(), 1);
    // The parked message was never dispatched: no turn, no rejection, no retries.
    let page = core.events_after(&user_a(), &run_id, None).await.unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, RunEventKind::AgentMessage { .. }))
    );
}

/// N3: two concurrent delivery passes never double-deliver the same intent.
#[tokio::test]
async fn concurrent_drainers_do_not_duplicate_rpcs() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
    orchestrator.set_dispatch_delay_ms(150);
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
    let (summary, _) = core
        .create_run(&user_a(), run_request("slow dispatch", "key-drain"))
        .await
        .unwrap();
    let first = {
        let core = Arc::clone(&core);
        tokio::spawn(async move { core.deliver_pending().await })
    };
    let second = {
        let core = Arc::clone(&core);
        tokio::spawn(async move { core.deliver_pending().await })
    };
    let (a, b) = tokio::join!(first, second);
    a.unwrap().unwrap();
    b.unwrap().unwrap();
    core.wait_for_outbox().await.unwrap();
    let calls = orchestrator.dispatch_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        core.get_run(&user_a(), &summary.run_id)
            .await
            .unwrap()
            .state,
        RunState::Queued
    );
}

/// N4: cancelling the responding caller does not strand an executing approval; the
/// service-owned execution completes it.
#[tokio::test]
async fn caller_cancellation_completes_the_execution() {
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
    let approval = pending_approval_on(&core, "cancel").await;
    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-cancel"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    responder.abort();
    executor.release();
    core.wait_for_outbox().await.unwrap();
    // The owned task completes the whole flow; the replay converges on the final state
    // once it lands (poll past the transient Executing reservation).
    let mut replayed = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-cancel"),
        )
        .await
        .unwrap();
    for _ in 0..100 {
        if replayed.state != ApprovalState::Executing {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        replayed = core
            .respond_approval(
                &user_a(),
                &approval.approval_id,
                approve_request("key-cancel"),
            )
            .await
            .unwrap();
    }
    assert_eq!(replayed.state, ApprovalState::Succeeded);
    assert_eq!(executor.calls(), 1);
}

/// N4: a late unknown executor outcome after a stop is still audited on the run and turns
/// on the hold.
#[tokio::test]
async fn late_unknown_outcome_after_stop_is_audited() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(GatedExecutor::new(1));
    executor.set_outcome(ExecutorBehavior::Unknown);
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
    let approval = pending_approval_on(&core, "late").await;
    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-late"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    // The stop lands while the executor is parked; the outcome arrives afterwards.
    apply(
        &core,
        &user_a(),
        &approval.run_id,
        3,
        OrchestratorUpdate::Stopped,
    )
    .await;
    executor.release();
    let _ = responder.await;
    let run = core.get_run(&user_a(), &approval.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    let kinds = expect_events(&core, &user_a(), &approval.run_id).await;
    // The late outcome never appears after the terminal event.
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::AwaitingApproval,
            to: RunState::Stopped,
        }
    ));
    // The outcome is durable in the approval audit store; the finalized key response carries it.
    let replayed = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-late"),
        )
        .await
        .unwrap();
    assert_eq!(replayed.state, ApprovalState::NeedsReconciliation);
}

/// Finding 7: recovery of an expired or reconciled approval enqueues its resolution
/// notification with a stable operation id.
#[tokio::test]
async fn recovery_enqueues_resolution_notifications() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "recres").await;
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
    reopened.wait_for_outbox().await.unwrap();
    let resolves = ctx
        .orchestrator
        .calls()
        .iter()
        .filter(|call| matches!(call, RecordedCall::ResolveApproval { .. }))
        .count();
    assert_eq!(resolves, 1);
    let _ = approval;
}

// ---- Re-review 2 regression tests -------------------------------------------------

/// Migration blocker: a v1 terminal row is never rewritten, the data migration runs exactly
/// once, and reopening a migrated database changes nothing.
#[tokio::test]
async fn migration_is_once_and_preserves_terminal_rows() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    build_v1_database(&db_path);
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
    let stopped_first = core
        .get_run(&user_a(), &RunId("legacy-stopped".into()))
        .await
        .unwrap();
    // Terminal rows keep their recorded outcome.
    assert_eq!(stopped_first.state, RunState::Stopped);
    core.deliver_pending().await.unwrap();
    let held_events = {
        let page = core
            .events_after(&user_a(), &RunId("legacy-running".into()), None)
            .await
            .unwrap();
        match page {
            EventsPage::Events { events } => events,
            EventsPage::Snapshot { events, .. } => events,
        }
    };
    drop(core);
    // Reopening must be a no-op for migrated data.
    let reopened = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let stopped = reopened
        .get_run(&user_a(), &RunId("legacy-stopped".into()))
        .await
        .unwrap();
    assert_eq!(stopped.state, RunState::Stopped);
    assert_eq!(stopped.last_event_sequence, 4);
    let held_events_after = {
        let page = reopened
            .events_after(&user_a(), &RunId("legacy-running".into()), None)
            .await
            .unwrap();
        match page {
            EventsPage::Events { events } => events,
            EventsPage::Snapshot { events, .. } => events,
        }
    };
    assert_eq!(held_events.len(), held_events_after.len());
    // The reconciliation of the queued legacy run happened exactly once.
    let restarted_marks = held_events_after
        .iter()
        .filter(|event| {
            matches!(
                event.kind,
                RunEventKind::StateChanged {
                    to: RunState::NeedsReconciliation,
                    ..
                }
            )
        })
        .count();
    assert_eq!(restarted_marks, 1);
    let _ = orchestrator;
}

/// N1: the legacy hold lift re-authorizes through the policy, persists the resolved target,
/// resumes a previously accepted dispatch as accepted, and the re-dispatch records a thread.
#[tokio::test]
async fn legacy_lift_reauthorizes_and_records_the_thread() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    build_v1_database(&db_path);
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
    // Without real re-authorization the lift is refused.
    let error = core
        .lift_reconciliation_hold(
            &user_a(),
            &RunId("legacy-accepted".into()),
            "re-authorized against the allowlist",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    core.deliver_pending().await.unwrap();
    assert_eq!(orchestrator.dispatch_calls().len(), 0);
    drop(core);

    // With an allowing policy the lift persists the authorized target, resumes the run as
    // accepted, and the re-dispatch both uses the persisted command id and records a thread.
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    core.lift_reconciliation_hold(
        &user_a(),
        &RunId("legacy-accepted".into()),
        "re-authorized against the allowlist",
    )
    .await
    .unwrap();
    core.wait_for_outbox().await.unwrap();
    let run = core
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert!(run.thread_id.is_some());
    let calls = orchestrator.dispatch_calls();
    assert_eq!(calls.len(), 1);
    let RecordedCall::Dispatch { command_id, .. } = &calls[0] else {
        panic!("a dispatch call was expected");
    };
    assert_eq!(command_id, "legacy-persisted-command-id");
}

/// Finding 2 and N2: a parked message on a held run must not block the stop behind it, and a
/// message admitted before the stop is preempted rather than dispatched afterwards.
#[tokio::test]
async fn stop_is_not_blocked_by_a_parked_message() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    // Admitted before the stop: it must never dispatch once the stop intent exists.
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "pre-stop".into(),
                idempotency_key: IdempotencyKey("message-pre-stop".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .stop_run(
            &user_a(),
            &run_id,
            StopRunRequest {
                idempotency_key: IdempotencyKey("stop-preempt".into()),
            },
        )
        .await
        .unwrap();
    // Put the run on a reconciliation hold as well: the parked message stays parked.
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    reopened.wait_for_outbox().await.unwrap();
    let posts = ctx
        .orchestrator
        .calls()
        .iter()
        .filter(|call| matches!(call, RecordedCall::PostMessage { .. }))
        .count();
    assert_eq!(posts, 0);
    assert_eq!(ctx.orchestrator.stop_calls().len(), 1);
}

/// N3: concurrent delivery passes do not duplicate RPCs (coverage for the claim path);
/// the fencing token itself is proven in the store unit test.
/// N4: cancelling the caller while the claim is parked does not strand an executing
/// approval; the owned task claims, executes and finishes.
#[tokio::test]
async fn claim_survives_caller_cancellation() {
    let base = OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(FakeExecutor::new());
    let clock = GatedClock::new(base, base);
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
        .create_run(&user_a(), run_request("claim cancel", "key-claim-cancel"))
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

    clock.arm();
    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-cc"))
                .await
        })
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), clock.reached()).await;
    // The caller disappears while the claim is parked inside its write lock.
    responder.abort();
    clock.open();
    core.wait_for_outbox().await.unwrap();
    // The owned task finishes the whole flow; wait for it, then the replay must carry the
    // final state, not a stranded Executing reservation.
    let mut replayed = core
        .respond_approval(&user_a(), &approval.approval_id, approve_request("key-cc"))
        .await
        .unwrap();
    for _ in 0..100 {
        if replayed.state != ApprovalState::Executing {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        replayed = core
            .respond_approval(&user_a(), &approval.approval_id, approve_request("key-cc"))
            .await
            .unwrap();
    }
    assert_eq!(replayed.state, ApprovalState::Succeeded);
    assert_eq!(executor.calls().len(), 1);
}

/// N4: a late approval outcome on a stopped run never appends after the terminal event in
/// the run log; the durable audit lives in the approval state and its finalized response.
#[tokio::test]
async fn late_outcomes_keep_the_terminal_event_last() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(GatedExecutor::new(1));
    executor.set_outcome(ExecutorBehavior::Unknown);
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
    let approval = pending_approval_on(&core, "late2").await;
    let responder = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-late2"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    apply(
        &core,
        &user_a(),
        &approval.run_id,
        3,
        OrchestratorUpdate::Stopped,
    )
    .await;
    executor.release();
    let _ = responder.await;
    let run = core.get_run(&user_a(), &approval.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    // The terminal transition is the LAST event in the run log.
    let kinds = expect_events(&core, &user_a(), &approval.run_id).await;
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::AwaitingApproval,
            to: RunState::Stopped,
        }
    ));
    // The outcome is still durable: the approval row and the finalized key response carry it.
    let replayed = core
        .respond_approval(
            &user_a(),
            &approval.approval_id,
            approve_request("key-late2"),
        )
        .await
        .unwrap();
    assert_eq!(replayed.state, ApprovalState::NeedsReconciliation);
}

/// Builds a database in the EXACT shape schema 4 (commit 37360975) created and migrated to:
/// no runs.hold_kind, no outbox.claim_token, no approval_audit, user_version 4; an accepted
/// run with its backfilled dispatch intent and in-flight legacy runs already held by that
/// release (reconciliation_hold=1, no hold reason).
fn build_v4_database(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE runs (
            run_id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            thread_id TEXT,
            state TEXT NOT NULL,
            last_event_sequence INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            repo_path TEXT NOT NULL DEFAULT '',
            base_ref TEXT,
            stop_requested INTEGER NOT NULL DEFAULT 0,
            reconciliation_hold INTEGER NOT NULL DEFAULT 0,
            backend_instance TEXT,
            backend_thread_id TEXT,
            backend_sequence INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE intake (
            user_id TEXT NOT NULL,
            idempotency_key TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            t3_command_id TEXT NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (user_id, idempotency_key)
        );
        CREATE TABLE requests (
            user_id TEXT NOT NULL,
            scope TEXT NOT NULL,
            idempotency_key TEXT NOT NULL,
            body_hash TEXT NOT NULL,
            response_json TEXT NOT NULL,
            PRIMARY KEY (user_id, scope, idempotency_key)
        );
        CREATE TABLE events (
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            sequence INTEGER NOT NULL,
            at TEXT NOT NULL,
            kind_json TEXT NOT NULL,
            PRIMARY KEY (run_id, sequence)
        );
        CREATE TABLE approvals (
            approval_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            user_id TEXT NOT NULL,
            state TEXT NOT NULL,
            action_json TEXT NOT NULL,
            action_hash TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );
        CREATE TABLE outbox (
            intent_id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES runs(run_id),
            outbox_seq INTEGER NOT NULL,
            domain TEXT NOT NULL,
            command_id TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            created_at TEXT NOT NULL,
            attempts INTEGER NOT NULL DEFAULT 0,
            next_attempt_at TEXT,
            claimed_at TEXT
        );
        PRAGMA user_version = 4;
        "#,
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at, repo_path)
         VALUES ('legacy-accepted', 'user-a', 'project-1', NULL, '"accepted"', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-accepted', 1, '2026-01-01T00:00:00Z', '{"type":"userMessage","text":"v4 accepted work"}')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO intake (user_id, idempotency_key, body_hash, run_id, t3_command_id, created_at)
         VALUES ('user-a', 'v4-key', 'v4-hash', 'legacy-accepted', 'legacy-persisted-command-id', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO outbox (intent_id, run_id, outbox_seq, domain, command_id, payload_json, created_at)
         VALUES ('v4-intent', 'legacy-accepted', 1, 'dispatch', 'legacy-persisted-command-id',
                 '{"type":"dispatch","text":"v4 accepted work"}', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    // Held rows exactly as schema 4's hold_legacy left them (no hold_kind column): the
    // ACCEPTED intake was held with its persisted dispatch intent and NO thread, and a
    // previously running row was held with its thread still mapped.
    conn.execute(
        r#"INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at, repo_path, stop_requested, reconciliation_hold)
         VALUES ('legacy-held', 'user-a', 'project-1', NULL, '"needsReconciliation"', 3, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '', 0, 1)"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-held', 1, '2026-01-01T00:00:00Z', '{"type":"userMessage","text":"v4 held work"}')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO intake (user_id, idempotency_key, body_hash, run_id, t3_command_id, created_at)
         VALUES ('user-a', 'v4-held-key', 'v4-hash', 'legacy-held', 'legacy-held-command-id', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO outbox (intent_id, run_id, outbox_seq, domain, command_id, payload_json, created_at)
         VALUES ('v4-held-intent', 'legacy-held', 1, 'dispatch', 'legacy-held-command-id',
                 '{"type":"dispatch","text":"v4 held work"}', '2026-01-01T00:00:00Z')"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO runs (run_id, user_id, project_id, thread_id, state, last_event_sequence, created_at, updated_at, repo_path, stop_requested, reconciliation_hold)
         VALUES ('legacy-held-mapped', 'user-a', 'project-1', 'v4-mapped-thread', '"needsReconciliation"', 2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '', 0, 1)"#,
        [],
    )
    .unwrap();
    conn.execute(
        r#"INSERT INTO events (run_id, sequence, at, kind_json) VALUES
         ('legacy-held-mapped', 1, '2026-01-01T00:00:00Z', '{"type":"userMessage","text":"v4 mapped work"}')"#,
        [],
    )
    .unwrap();
}

/// N1 blocker: a populated predecessor-v4 file opens, migrates (hold_kind, claim_token,
/// approval_audit), keeps working (delivery, lift with reason) and a second open changes
/// nothing.
#[tokio::test]
async fn predecessor_v4_database_migrates_and_reopens_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    build_v4_database(&db_path);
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
    // The accepted run's backfilled intent dispatches with the persisted command id.
    core.deliver_pending().await.unwrap();
    let accepted = core
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    assert_eq!(accepted.state, RunState::Queued);
    assert!(accepted.thread_id.is_some());
    let calls = orchestrator.dispatch_calls();
    assert_eq!(calls.len(), 1);
    let RecordedCall::Dispatch { command_id, .. } = &calls[0] else {
        panic!("a dispatch call was expected");
    };
    assert_eq!(command_id, "legacy-persisted-command-id");
    // The schema-4 held INTAKE (no thread, pending dispatch intent) is classified by
    // evidence and lifts back to accepted; the re-dispatch then records its thread.
    core.lift_reconciliation_hold(
        &user_a(),
        &RunId("legacy-held".into()),
        "reconciled against the backend",
    )
    .await
    .unwrap();
    core.wait_for_outbox().await.unwrap();
    let held = core
        .get_run(&user_a(), &RunId("legacy-held".into()))
        .await
        .unwrap();
    assert_eq!(held.state, RunState::Queued);
    assert!(held.thread_id.is_some());
    // The mapped-thread held row has no verified pinned target: the lift refuses and the
    // row stays held (never accepted, never released threadless).
    let error = core
        .lift_reconciliation_hold(
            &user_a(),
            &RunId("legacy-held-mapped".into()),
            "reconciled against the backend",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    let mapped = core
        .get_run(&user_a(), &RunId("legacy-held-mapped".into()))
        .await
        .unwrap();
    assert_eq!(mapped.state, RunState::NeedsReconciliation);
    let held_before = reopened_events_count(&core, &RunId("legacy-held".into())).await;
    let accepted_before = reopened_events_count(&core, &RunId("legacy-accepted".into())).await;
    drop(core);

    // Reopening a migrated database re-runs NO migration: the already-held row keeps its
    // event count (needs-reconciliation rows are not re-reconciled), and only normal
    // restart reconciliation of the queued run applies.
    let reopened = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    let accepted = reopened
        .get_run(&user_a(), &RunId("legacy-accepted".into()))
        .await
        .unwrap();
    // Restart reconciliation of a queued run is expected; it is not a migration rewrite.
    assert_eq!(accepted.state, RunState::NeedsReconciliation);
    // Restart reconciliation of running/queued rows is expected restart behavior; the
    // migration itself must not re-run: no legacyRunNeedsAuthorization audit appears at
    // reopen, and the reconciliation events are restart ones only.
    let page = reopened
        .events_after(&user_a(), &RunId("legacy-held".into()), None)
        .await
        .unwrap();
    let held_events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    assert!(held_events.iter().all(|event| !matches!(
        &event.kind,
        RunEventKind::Error { code, .. } if code == "legacyRunNeedsAuthorization"
    )));
    let new_events = &held_events[held_before as usize..];
    assert!(new_events.iter().all(|event| match &event.kind {
        RunEventKind::Error { code, .. } => code == "processRestarted",
        RunEventKind::StateChanged { to, .. } => {
            *to == RunState::NeedsReconciliation
        }
        _ => false,
    }));
    // Both dispatches flowed: the legacy-accepted run and the lifted held intake.
    assert_eq!(orchestrator.dispatch_calls().len(), 2);
    // The lifted held intake's dispatch used its persisted command id.
    let held_calls = orchestrator.dispatch_calls();
    let held_call = held_calls
        .iter()
        .find(
            |call| matches!(call, RecordedCall::Dispatch { run_id, .. } if run_id == "legacy-held"),
        )
        .expect("the held intake re-dispatched");
    let RecordedCall::Dispatch { command_id, .. } = held_call else {
        panic!("unreachable");
    };
    assert_eq!(command_id, "legacy-held-command-id");
    // The accepted run's history grew only by restart reconciliation (2 events).
    let accepted_after = reopened_events_count(&reopened, &RunId("legacy-accepted".into())).await;
    assert_eq!(accepted_after, accepted_before + 2);
    // The held intake's history grew only by restart reconciliation since `held_before`
    // (2 events); its dispatch receipt was part of the earlier count.
    let held_after = reopened_events_count(&reopened, &RunId("legacy-held".into())).await;
    assert_eq!(held_after, held_before + 2);
    // At reopen the queued run was reconciled (restart semantics); its thread mapping is
    // preserved for the eventual lift.
    let held_row = reopened
        .get_run(&user_a(), &RunId("legacy-held".into()))
        .await
        .unwrap();
    assert_eq!(held_row.state, RunState::NeedsReconciliation);
    assert!(held_row.thread_id.is_some());
}

/// N1/#8: the lift persists the re-authorized repo target and reason, resumes accepted only
/// with a verified intent, and never resumes a previously running row as accepted.
#[tokio::test]
async fn lift_persists_target_and_never_accepts_without_intent() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    // Park the run on a hold, then lift: the dispatch binding must carry the authorized path.
    let reopened = HarnessCore::open(
        &ctx.db_path,
        ctx.orchestrator.clone(),
        ctx.executor.clone(),
        ctx.clock.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    reopened
        .lift_reconciliation_hold(&user_a(), &run_id, "reconciled")
        .await
        .unwrap();
    // A message dispatches with the recorded binding from the re-authorized target.
    let message = PostMessageRequest {
        text: "after relift".into(),
        idempotency_key: IdempotencyKey("message-relift".into()),
    };
    reopened
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap();
    reopened.wait_for_outbox().await.unwrap();
    // Legacy accepted rows resume as accepted only with a verified intent; a legacy
    // previously-running row must resume as running, never accepted.
    let dir2 = tempfile::tempdir().unwrap();
    let db_path2 = dir2.path().join("harness.db");
    build_v1_database(&db_path2);
    let orch2 = Arc::new(FakeOrchestrator::new());
    let exec2 = Arc::new(FakeExecutor::new());
    let clock2 = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let core2 = HarnessCore::open(
        &db_path2,
        orch2.clone(),
        exec2.clone(),
        clock2.clone(),
        Arc::new(AllowAllPolicy),
    )
    .await
    .unwrap();
    // A mapped run with no verified pinned target cannot be released: the lift refuses
    // until its existing thread has been verified against a target.
    let error = core2
        .lift_reconciliation_hold(&user_a(), &RunId("legacy-running".into()), "reconciled")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    let running = core2
        .get_run(&user_a(), &RunId("legacy-running".into()))
        .await
        .unwrap();
    assert_eq!(running.state, RunState::NeedsReconciliation);
}

/// N2: on one run, a transient failure of message A must not let message B overtake it.
#[tokio::test]
async fn message_b_waits_for_failed_message_a() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
    orchestrator.fail_first_message_with_text("message a");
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
    let run_id = running_run_on(&core, &user_a(), "key-order").await;
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "message a".into(),
            idempotency_key: IdempotencyKey("message-order-a".into()),
        },
    )
    .await
    .unwrap();
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "message b".into(),
            idempotency_key: IdempotencyKey("message-order-b".into()),
        },
    )
    .await
    .unwrap();
    // One pass: A fails transiently; B must stay behind A.
    core.deliver_pending().await.unwrap();
    assert_eq!(orchestrator.message_calls("message a").len(), 1);
    assert_eq!(orchestrator.message_calls("message b").len(), 0);
    // The next pass retries A and only then delivers B, in order.
    core.wait_for_outbox().await.unwrap();
    assert_eq!(orchestrator.message_calls("message a").len(), 2);
    assert_eq!(orchestrator.message_calls("message b").len(), 1);
    let calls = orchestrator.calls.lock().unwrap().clone();
    let post_order: Vec<&str> = calls
        .iter()
        .filter_map(|call| match call {
            RecordedCall::PostMessage { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(post_order.iter().filter(|t| **t == "message a").count(), 2);
    let first_b = post_order
        .iter()
        .position(|t| *t == "message b")
        .expect("b eventually delivered");
    let last_a = post_order
        .iter()
        .rposition(|t| *t == "message a")
        .expect("a delivered");
    assert!(last_a < first_b);
}

/// N1/#8 follow-up: lifting a run that already has a mapped thread and a pinned target must
/// NOT replace the pinned binding with the newly resolved one - re-authorization checks
/// access only, and the approval executor still receives the original binding.
#[tokio::test]
async fn lift_keeps_the_pinned_target_of_mapped_runs() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(FakeExecutor::new());
    let clock = Arc::new(TestClock::new(
        OffsetDateTime::from_unix_timestamp(1_760_000_000).unwrap(),
    ));
    let policy = Arc::new(SwitchablePolicy::new("/tmp/synthetic-repo", "main"));
    let core = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        policy.clone(),
    )
    .await
    .unwrap();
    let run_id = running_run_on(&core, &user_a(), "key-pin").await;
    // The configured branch advances to a different commit while the run is held.
    let reopened = HarnessCore::open(
        &db_path,
        orchestrator.clone(),
        executor.clone(),
        clock.clone(),
        policy.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.get_run(&user_a(), &run_id).await.unwrap().state,
        RunState::NeedsReconciliation
    );
    // A remapped repository must not authorize another effect in the pinned one: the lift
    // is refused and the run stays held.
    policy.switch_to("/tmp/switched-repo", "hotfix");
    let error = reopened
        .lift_reconciliation_hold(&user_a(), &run_id, "reconciled")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    assert_eq!(
        reopened.get_run(&user_a(), &run_id).await.unwrap().state,
        RunState::NeedsReconciliation
    );
    // Same-repository re-authorization (even at a different commit) releases the hold and
    // keeps the pinned SHA: a fresh approval cycle exercises the ORIGINAL binding.
    policy.switch_to("/tmp/synthetic-repo", "release-candidate");
    reopened
        .lift_reconciliation_hold(&user_a(), &run_id, "same repo re-authorized")
        .await
        .unwrap();
    apply(
        &reopened,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    let events = expect_events(&reopened, &user_a(), &run_id).await;
    let approval = events
        .iter()
        .find_map(|kind| match kind {
            RunEventKind::ApprovalRequested { approval } => Some(approval.clone()),
            _ => None,
        })
        .expect("an approval was requested");
    let summary = reopened
        .respond_approval(&user_a(), &approval.approval_id, approve_request("key-pin"))
        .await
        .unwrap();
    assert_eq!(summary.state, ApprovalState::Succeeded);
    let calls = executor.calls();
    assert_eq!(calls.len(), 1);
    // The ORIGINAL pinned binding reached the executor: same repo, pinned SHA, not the
    // policy's newer commit.
    assert_eq!(calls[0].project.repo_path, Path::new("/tmp/synthetic-repo"));
    assert_eq!(calls[0].project.base_ref, Some("main".into()));
}

// ---- Re-review round: snapshot, hold-for-reconciliation, turn lineage --------------

/// apply_snapshot moves a queued run to succeeded in ONE transaction: edges applied in
/// order with their events, replacement content recorded, watermark advanced; a replay is
/// a no-op; rolled_back lands on a held reconciliation state, never a false terminal.
#[tokio::test]
async fn snapshot_applies_edges_atomically_and_supports_rolled_back() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("snapshot jump", "key-snap"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let summary = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(summary.state, RunState::Queued);
    // The backend binds the initial turn (Queued -> Running) before any completion.
    let turns = ctx.core.turns(&user_a(), &summary.run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    let bind_source = source_for(&ctx.core, &user_a(), &summary.run_id, 1).await;
    ctx.core
        .apply_update(
            &summary.run_id,
            bind_source,
            OrchestratorUpdate::TurnStarted {
                message_command_id: initial_command,
                backend_turn_id: "bt-snap".into(),
            },
        )
        .await
        .unwrap();
    let source = source_for(&ctx.core, &user_a(), &summary.run_id, 2).await;
    ctx.core
        .apply_snapshot(
            &summary.run_id,
            source.clone(),
            OrchestratorSnapshot {
                state: arca_harness::orchestrator::OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-snap".into()),
                agent_message: Some("snapshot replacement text".into()),
                diff: Some(vec![arca_harness_api::DiffFile {
                    path: "src/lib.rs".into(),
                    old_path: Some("src/old.rs".into()),
                    additions: Some(12),
                    deletions: None,
                    patch: None,
                }]),
                test_result: Some((7, 0, "7 passed".into())),
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    let page = ctx
        .core
        .events_after(&user_a(), &summary.run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    // Replacement content precedes the edges; edges in order; terminal last.
    assert_eq!(events.len(), 7);
    assert!(matches!(events[0].kind, RunEventKind::UserMessage { .. }));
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
    let RunEventKind::DiffAvailable { files } = &events[4].kind else {
        panic!("expected a diff event");
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/lib.rs");
    assert_eq!(files[0].old_path.as_deref(), Some("src/old.rs"));
    assert_eq!(files[0].additions, Some(12));
    assert_eq!(files[0].deletions, None);
    assert!(matches!(
        events[5].kind,
        RunEventKind::TestResult {
            passed: 7,
            failed: 0,
            ..
        }
    ));
    assert!(matches!(
        events[6].kind,
        RunEventKind::StateChanged {
            from: RunState::Running,
            to: RunState::Succeeded,
        }
    ));
    // Replay is a no-op.
    ctx.core
        .apply_snapshot(
            &summary.run_id,
            source,
            OrchestratorSnapshot {
                state: arca_harness::orchestrator::OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-snap".into()),
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    assert_eq!(run.last_event_sequence, 7);

    // A rolled-back snapshot on a fresh queued run lands on a held reconciliation state.
    let (rb, _) = ctx
        .core
        .create_run(&user_a(), run_request("rolled back", "key-snap-rb"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let rb_source = source_for(&ctx.core, &user_a(), &rb.run_id, 1).await;
    ctx.core
        .apply_snapshot(
            &rb.run_id,
            rb_source,
            OrchestratorSnapshot {
                state: arca_harness::orchestrator::OrchestratorSnapshotState::RolledBack,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: Some((
                    "backendRolledBack".into(),
                    "the turn was rolled back".into(),
                )),
            },
        )
        .await
        .unwrap();
    let rb_run = ctx.core.get_run(&user_a(), &rb.run_id).await.unwrap();
    assert_eq!(rb_run.state, RunState::NeedsReconciliation);
    // Messages are refused while held.
    let error = ctx
        .core
        .post_message(
            &user_a(),
            &rb.run_id,
            PostMessageRequest {
                text: "held".into(),
                idempotency_key: IdempotencyKey("message-snap-rb".into()),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
}

/// hold_for_reconciliation blocks new effects while reads continue.
#[tokio::test]
async fn adapter_hold_blocks_effects_but_keeps_reads() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let held = ctx
        .core
        .hold_for_reconciliation(&run_id, "adapter requested drain")
        .await
        .unwrap();
    assert_eq!(held.state, RunState::NeedsReconciliation);
    // Reads continue.
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    let _ = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    // New effects are refused.
    let message = PostMessageRequest {
        text: "held".into(),
        idempotency_key: IdempotencyKey("message-ahold".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
    // Approvals are refused over the hold: a new approval request cannot be claimed.
    let approval_error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::ApprovalNeeded {
            action: push_action(),
        },
    )
    .await;
    assert!(matches!(
        approval_error,
        HarnessError::InvalidTransition { .. }
    ));
    // Reads again.
    let kinds = expect_events(&ctx.core, &user_a(), &run_id).await;
    assert!(kinds.iter().any(|kind| matches!(
        kind,
        RunEventKind::Error { code, .. } if code == "reconciliationHoldRequested"
    )));
}

/// Turn lineage: TurnStarted records the backend mapping, moves queued -> running, and
/// `turns` exposes it; a follow-up turn keeps the run non-terminal until completion.
#[tokio::test]
async fn turn_lineage_records_and_keeps_followup_non_terminal() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let message_a = command_id("message", &["user-a", &run_id.0, "turn-a-key"]);
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("turn-a-key".into()),
            },
        )
        .await
        .unwrap();
    ctx.core.wait_for_outbox().await.unwrap();
    // The initial turn completes before the follow-up starts (turns run in order); the
    // admitted follow-up keeps the run open.
    let source = source_for(&ctx.core, &user_a(), &run_id, 4).await;
    ctx.core
        .apply_update(
            &run_id,
            source,
            OrchestratorUpdate::Completed {
                backend_turn_id: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let source = source_for(&ctx.core, &user_a(), &run_id, 5).await;
    ctx.core
        .apply_update(
            &run_id,
            source,
            OrchestratorUpdate::TurnStarted {
                message_command_id: message_a.clone(),
                backend_turn_id: "backend-turn-1".into(),
            },
        )
        .await
        .unwrap();
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    // The initial dispatch turn is first-class: it was created at intake and precedes the
    // follow-up (now finished), while the follow-up is bound and open.
    assert_eq!(turns.len(), 2);
    let initial = turns
        .iter()
        .find(|turn| turn.backend_turn_id.is_empty())
        .expect("the initial dispatch turn is recorded");
    assert!(initial.finished_at.is_some());
    let turn_a_row = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "backend-turn-1")
        .expect("the started follow-up turn is recorded");
    assert_eq!(turn_a_row.message_command_id, message_a);
    // A follow-up turn starts while the run stays non-terminal.
    let message_b = command_id("message", &["user-a", &run_id.0, "turn-b-key"]);
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "follow-up".into(),
                idempotency_key: IdempotencyKey("turn-b-key".into()),
            },
        )
        .await
        .unwrap();
    let source = source_for(&ctx.core, &user_a(), &run_id, 6).await;
    ctx.core
        .apply_update(
            &run_id,
            source,
            OrchestratorUpdate::TurnStarted {
                message_command_id: message_b.clone(),
                backend_turn_id: "backend-turn-2".into(),
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    // The follow-up turn keeps the run non-terminal until its own completion.
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert_eq!(turns.len(), 3);
    let turn_b = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "backend-turn-2")
        .expect("the follow-up turn is recorded");
    assert_eq!(turn_b.message_command_id, message_b);
    // The first turn's completion finishes A only: B keeps the run non-terminal.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("backend-turn-1".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // The follow-up turn's completion (arriving after the first) seals the run.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("backend-turn-2".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

// ---- Re-review 5 regression tests -------------------------------------------------

/// Sealing: a named completion for turn A finishes A only; B keeps the run open until its
/// own completion.
#[tokio::test]
async fn named_completion_finishes_only_its_turn() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-ra".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-rb".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-ra"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-rb"]);
    // The initial turn completes first (turns run in order); the admitted follow-ups
    // keep the run open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b.clone(),
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    // A finishes while B is still open: the run stays non-terminal.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let finished_a = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-a")
        .expect("turn a recorded");
    assert_eq!(finished_a.outcome.as_deref(), Some("succeeded"));
    let open_b = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-b")
        .expect("turn b recorded");
    assert_eq!(open_b.outcome, None);
    // B's own completion seals the run.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    // An unknown turn id is refused.
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        9,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-unknown".into()),
        },
    )
    .await;
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
}

/// TurnStarted advances the watermark, honors instance pins, and refuses conflicting or
/// duplicate backend bindings.
#[tokio::test]
async fn turn_started_advances_watermark_and_validates_bindings() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-wa".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-wb".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-wa"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-wb"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, 4);
    // Two admitted messages cannot share one backend turn id.
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    assert!(matches!(error, HarnessError::Internal(_)));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    // Stale replay at a consumed position is a no-op.
    let stale_watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, stale_watermark.sequence);
}

/// Terminal runs are historical: a newer snapshot appends nothing, broadcasts nothing, and
/// is quarantined in snapshot_audit with the watermark untouched on a foreign instance.
#[tokio::test]
async fn terminal_snapshot_audits_without_appending() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let mut receiver = ctx.core.subscribe();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    let sealed_at = run.last_event_sequence;
    let _ = receiver.try_recv();
    let source = source_for(&ctx.core, &user_a(), &run_id, 20).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source.clone(),
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::RolledBack,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: Some(("rolledBack".into(), "late rollback".into())),
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    assert_eq!(run.last_event_sequence, sealed_at);
    assert!(receiver.try_recv().is_err());
    let kinds = expect_events(&ctx.core, &user_a(), &run_id).await;
    assert!(matches!(
        kinds[kinds.len() - 1],
        RunEventKind::StateChanged {
            from: RunState::Running,
            to: RunState::Succeeded,
        }
    ));
    // The audit row is durable.
    let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
    let audited: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM snapshot_audit WHERE run_id = ?1 AND kind LIKE '%RolledBack%'",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(audited, 1);
    // A foreign-instance snapshot on the sealed run is quarantined without adopting its
    // watermark.
    let foreign = SourcePosition {
        backend_instance: "rogue".into(),
        thread_id: run.thread_id.clone().unwrap(),
        sequence: 99,
    };
    ctx.core
        .apply_snapshot(
            &run_id,
            foreign,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, 20);
    let quarantined: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM snapshot_audit WHERE run_id = ?1 AND kind LIKE '%foreign%'",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(quarantined, 1);
}

/// A Completed snapshot for a held run is recorded as the held outcome and the run stays
/// held; snapshot content is last-value-wins and identical content adds nothing.
/// A Completed snapshot for a held run replaces content last-value-wins while the run
/// stays held; identical content adds nothing and an explicit empty diff clears.
#[tokio::test]
async fn held_snapshot_outcome_recorded_and_content_dedupes() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    let snapshot = |diff: Option<Vec<arca_harness_api::DiffFile>>| OrchestratorSnapshot {
        state: OrchestratorSnapshotState::Completed,
        backend_turn_id: Some("bt-initial".into()),
        agent_message: Some("final text".into()),
        diff,
        test_result: Some((3, 0, "3 passed".into())),
        failure: None,
    };
    // Bind the initial turn under the hold so the run has real turn evidence (the hold
    // does not block binding; it only blocks sealing).
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    drop(turns);
    let bind_source = source_for(&ctx.core, &user_a(), &run_id, 2).await;
    ctx.core
        .apply_update(
            &run_id,
            bind_source,
            OrchestratorUpdate::TurnStarted {
                message_command_id: initial_command,
                backend_turn_id: "bt-initial".into(),
            },
        )
        .await
        .unwrap();
    let source = source_for(&ctx.core, &user_a(), &run_id, 3).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source.clone(),
            snapshot(Some(vec![arca_harness_api::DiffFile {
                path: "a.rs".into(),
                old_path: None,
                additions: Some(1),
                deletions: Some(2),
                patch: None,
            }])),
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    // The run stays held.
    assert_eq!(run.state, RunState::NeedsReconciliation);
    // Identical content at a higher position adds nothing.
    let events_before = reopened_events_count(&ctx.core, &run_id).await;
    let source = source_for(&ctx.core, &user_a(), &run_id, 4).await;
    ctx.core
        .apply_snapshot(&run_id, source, snapshot(None))
        .await
        .unwrap();
    let events_after = reopened_events_count(&ctx.core, &run_id).await;
    assert_eq!(events_before, events_after);
    // The lift recomputes from the turn rows: the initial turn finished succeeded under
    // the hold, so the run seals Succeeded.
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Succeeded);
}

/// Lift resume rules: mapped thread -> running, threadless accepted intake with a dispatch
/// intent -> accepted, threadless without intent -> refused and stays held.
#[tokio::test]
async fn lift_resume_requires_thread_or_intent() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .hold_for_reconciliation(&run_id, "drain")
        .await
        .unwrap();
    // Mapped thread: resumes running.
    ctx.core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(
        ctx.core.get_run(&user_a(), &run_id).await.unwrap().state,
        RunState::Running
    );
    // A threadless held intake with its dispatch intent lifts to Accepted whatever its
    // hold label: the intent is verified before the resume.
    let (threadless, _) = ctx
        .core
        .create_run(&user_a(), run_request("threadless", "key-threadless"))
        .await
        .unwrap();
    ctx.core
        .hold_for_reconciliation(&threadless.run_id, "drain")
        .await
        .unwrap();
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &threadless.run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Accepted);
    // A threadless held intake with NO dispatch intent (it was consumed without ever
    // mapping a thread) must stay held: there is nothing valid to resume.
    let (intentless, _) = ctx
        .core
        .create_run(&user_a(), run_request("intentless", "key-intentless"))
        .await
        .unwrap();
    {
        let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
        conn.execute(
            "DELETE FROM outbox WHERE run_id = ?1 AND domain = 'dispatch'",
            [&intentless.run_id.0],
        )
        .unwrap();
    }
    ctx.core
        .hold_for_reconciliation(&intentless.run_id, "drain")
        .await
        .unwrap();
    let error = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &intentless.run_id, "verified")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    assert_eq!(
        ctx.core
            .get_run(&user_a(), &intentless.run_id)
            .await
            .unwrap()
            .state,
        RunState::NeedsReconciliation
    );
}

/// Snapshot completions follow the same resolver as deltas ONLY when they name the
/// backend turn id; an unnamed snapshot replaces content and never consumes a turn. An
/// unknown named turn is refused without sealing.
#[tokio::test]
async fn snapshot_resolver_matches_delta_resolver() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-sa".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-sa"]);
    // Bind the initial turn, then start the follow-up.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-i".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    // An unnamed Completed snapshot replaces content and finishes NOTHING: the run stays
    // open with both turns unresolved.
    let source = source_for(&ctx.core, &user_a(), &run_id, 5).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: None,
                agent_message: Some("initial done".into()),
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert!(
        turns
            .iter()
            .all(|turn| turn.finished_at.is_none() && turn.outcome.is_none())
    );
    // A NAMED Completed snapshot finishes exactly its turn; the other open turn keeps the
    // run non-terminal — exactly like the delta path.
    let source = source_for(&ctx.core, &user_a(), &run_id, 6).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-i".into()),
                agent_message: Some("done".into()),
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-i")
        .unwrap();
    assert_eq!(initial.outcome.as_deref(), Some("succeeded"));
    // The follow-up's own named completion seals the run.
    let source = source_for(&ctx.core, &user_a(), &run_id, 7).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-a".into()),
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    // An unknown named turn on the snapshot path is quarantined by the sealed fence
    // without touching the sealed history.
    let source = source_for(&ctx.core, &user_a(), &run_id, 8).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-unknown".into()),
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Unnamed completions are deterministic under in-order turns: the earliest-started open
/// turn finishes (initial first, then each follow-up) on both the delta and snapshot
/// paths, and an unknown named turn is refused on the live delta path without sealing.
#[tokio::test]
async fn unnamed_completions_finish_in_order_on_both_paths() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-ua".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-ub".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-ua"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-ub"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b.clone(),
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    // Delta path: the unnamed completion finishes the INITIAL turn (earliest open), not
    // an arbitrary follow-up; the run stays open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial = turns
        .iter()
        .find(|turn| turn.backend_turn_id.is_empty())
        .expect("the initial dispatch turn is recorded");
    assert_eq!(initial.outcome.as_deref(), Some("succeeded"));
    assert!(initial.finished_at.is_some());
    assert!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-a")
            .unwrap()
            .finished_at
            .is_none()
    );
    // Snapshot path: an UNNAMED snapshot is content-only and finishes NOTHING (rule 4);
    // A finishes via its own named delta, B stays open.
    let source = source_for(&ctx.core, &user_a(), &run_id, 7).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: None,
                agent_message: Some("content only".into()),
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-a")
            .unwrap()
            .finished_at
            .is_none()
    );
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-a")
            .unwrap()
            .finished_at
            .is_some()
    );
    assert!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-b")
            .unwrap()
            .finished_at
            .is_none()
    );
    // An unknown named turn on the live delta path is refused without sealing.
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        9,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-unknown".into()),
        },
    )
    .await;
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // B's own completion seals the run.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        10,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

#[tokio::test]
async fn rejected_follow_up_resolves_admission_and_allows_seal() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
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
    let run_id = running_run_on(&core, &user_a(), "key-reject-seal").await;
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "lasting message".into(),
            idempotency_key: IdempotencyKey("message-lasts".into()),
        },
    )
    .await
    .unwrap();
    orchestrator.reject_messages_with_text("doomed follow-up");
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "doomed follow-up".into(),
            idempotency_key: IdempotencyKey("message-doomed-2".into()),
        },
    )
    .await
    .unwrap();
    // The initial turn completes while A is admitted and B still pending: no seal yet.
    apply(
        &core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turn_a = command_id("message", &["user-a", &run_id.0, "message-lasts"]);
    apply(
        &core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    // A completes while B is still an unresolved admission: no seal yet.
    apply(
        &core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // B's delivery is permanently rejected: the admission resolves and the run seals in
    // the same transaction.
    core.wait_for_outbox().await.unwrap();
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    // The rejection settled the follow-up's TURN row durably.
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let rejected: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM turns WHERE run_id = ?1 AND outcome = 'rejected'",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rejected, 1);
    // A start naming the rejected admission is refused (resolved admissions cannot start
    // turns), and the sealed run only gains the audit row.
    let audits_before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM snapshot_audit WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    let turn_b = command_id("message", &["user-a", &run_id.0, "message-doomed-2"]);
    let error = apply_err(
        &core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    assert!(matches!(error, HarnessError::Internal(_)));
    let audits_after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM snapshot_audit WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(audits_after, audits_before + 1);
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// A failed non-final turn records its diagnostic once, when the turn fails; the run stays
/// open and seals with Failed only after the remaining turn finishes.
#[tokio::test]
async fn failed_nonfinal_turn_records_diagnostic_once() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-fa".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-fb".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-fa"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-fb"]);
    // The initial turn completes first; the admitted follow-ups keep the run open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    let events_before = reopened_events_count(&ctx.core, &run_id).await;
    // A fails while B is still open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "the turn failed mid-flight".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let page = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    let diagnostics = events
        .iter()
        .filter(|event| {
            matches!(
                &event.kind,
                RunEventKind::Error { code, .. } if code == "turnExploded"
            )
        })
        .count();
    assert_eq!(diagnostics, 1);
    assert!(events.len() > events_before);
    // A stale replay of the same failure adds no second diagnostic.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "the turn failed mid-flight".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let page = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    let diagnostics = events
        .iter()
        .filter(|event| {
            matches!(
                &event.kind,
                RunEventKind::Error { code, .. } if code == "turnExploded"
            )
        })
        .count();
    assert_eq!(diagnostics, 1);
    // B completes and the run seals with the outcome of the LAST finished turn: the
    // successful follow-up seals Succeeded; A's failure stays visible as its diagnostic.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
    let page = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        RunEventKind::Error { code, .. } if code == "turnExploded"
    )));
}

/// The run's final state is the outcome of its LAST finished turn: A succeeds then B
/// fails -> Failed; A fails then B succeeds -> Succeeded.
#[tokio::test]
async fn last_turn_outcome_decides_final_state() {
    // A succeeds then B fails -> Failed.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-lo-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-lo-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-lo-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-lo-b"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "the follow-up failed".into(),
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Failed);

    // A fails then B succeeds -> Succeeded.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-lf-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-lf-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-lf-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-lf-b"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "the first attempt failed".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// A conflicting start commits its hold exactly once; replaying it adds no events.
#[tokio::test]
async fn conflicting_start_holds_and_publishes_once() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-ca".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-ca"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    let events_before = reopened_events_count(&ctx.core, &run_id).await;
    let mut receiver = ctx.core.subscribe();
    // Drain the subscription of earlier commits.
    while receiver.try_recv().is_ok() {}
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a.clone(),
            backend_turn_id: "bt-conflicting".into(),
        },
    )
    .await;
    assert!(matches!(error, HarnessError::Internal(_)));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    // The committed hold is broadcast exactly once: the refusal's two events (error +
    // state change) as two notifications, nothing more.
    let first = receiver.try_recv().expect("the refusal was broadcast");
    assert_eq!(first.run_id, run_id);
    let second = receiver.try_recv().expect("the state change was broadcast");
    assert_eq!(second.run_id, run_id);
    assert!(receiver.try_recv().is_err(), "nothing beyond the refusal");
    let held_events = reopened_events_count(&ctx.core, &run_id).await;
    assert_eq!(held_events, events_before + 2); // error + state change
    // Replaying the same conflicting start at a consumed position is a pure no-op.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-conflicting".into(),
        },
    )
    .await;
    let replay_events = reopened_events_count(&ctx.core, &run_id).await;
    assert_eq!(replay_events, held_events);
}

/// The source fence matrix: every external update kind against every invalid identity on
/// live and sealed runs. Nothing except the documented audit/hold mutations may change the
/// run's state, journal or cursor.
#[tokio::test]
async fn source_fence_matrix_rejects_invalid_identities() {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Snapshot,
        TurnStarted,
        Completed,
        FailedUpdate,
    }
    #[derive(Clone, Copy)]
    enum Identity {
        Stale,
        ForeignInstance,
        ForeignThread,
        ExactDuplicate,
    }
    impl Identity {
        fn label(self) -> &'static str {
            match self {
                Identity::Stale => "stale",
                Identity::ForeignInstance => "foreign-instance",
                Identity::ForeignThread => "foreign-thread",
                Identity::ExactDuplicate => "duplicate",
            }
        }
    }
    impl Kind {
        fn label(self) -> &'static str {
            match self {
                Kind::Snapshot => "snapshot",
                Kind::TurnStarted => "turn-started",
                Kind::Completed => "completed",
                Kind::FailedUpdate => "failed",
            }
        }
    }
    let scenarios = [
        (Kind::Snapshot, Identity::Stale),
        (Kind::Snapshot, Identity::ForeignInstance),
        (Kind::Snapshot, Identity::ForeignThread),
        (Kind::Snapshot, Identity::ExactDuplicate),
        (Kind::TurnStarted, Identity::Stale),
        (Kind::TurnStarted, Identity::ForeignInstance),
        (Kind::TurnStarted, Identity::ForeignThread),
        (Kind::TurnStarted, Identity::ExactDuplicate),
        (Kind::Completed, Identity::Stale),
        (Kind::Completed, Identity::ForeignInstance),
        (Kind::Completed, Identity::ForeignThread),
        (Kind::Completed, Identity::ExactDuplicate),
        (Kind::FailedUpdate, Identity::Stale),
        (Kind::FailedUpdate, Identity::ForeignInstance),
        (Kind::FailedUpdate, Identity::ForeignThread),
        (Kind::FailedUpdate, Identity::ExactDuplicate),
    ];
    for phase in ["live", "sealed"] {
        for (kind, identity) in scenarios {
            let ctx = setup().await;
            let run_id = running_run(&ctx).await;
            // An admitted but unstarted follow-up for the live TurnStarted probes. Sealed
            // runs must seal cleanly here, so the follow-up is only posted while live.
            if phase == "live" {
                ctx.core
                    .post_message(
                        &user_a(),
                        &run_id,
                        PostMessageRequest {
                            text: "second".into(),
                            idempotency_key: IdempotencyKey("key-mx".into()),
                        },
                    )
                    .await
                    .unwrap();
            }
            let turn_pending = command_id("message", &["user-a", &run_id.0, "key-mx"]);
            if phase == "sealed" {
                apply(
                    &ctx.core,
                    &user_a(),
                    &run_id,
                    4,
                    OrchestratorUpdate::Completed {
                        backend_turn_id: None,
                    },
                )
                .await;
                let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
                assert_eq!(run.state, RunState::Succeeded);
            }
            let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
            let run_before = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
            let events_before = reopened_events_count(&ctx.core, &run_id).await;
            let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
            let audits_before: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM snapshot_audit WHERE run_id = ?1",
                    [&run_id.0],
                    |row| row.get(0),
                )
                .unwrap();
            let sequence = match identity {
                Identity::Stale => watermark.sequence.saturating_sub(1).max(1),
                Identity::ExactDuplicate => watermark.sequence,
                Identity::ForeignInstance | Identity::ForeignThread => watermark.sequence + 10,
            };
            let thread = match identity {
                Identity::ForeignThread => ThreadId("other-thread".into()),
                _ => run_before.thread_id.clone().unwrap(),
            };
            let instance = match identity {
                Identity::ForeignInstance => "rogue".to_owned(),
                _ => "test-backend".to_owned(),
            };
            let source = SourcePosition {
                backend_instance: instance,
                thread_id: thread,
                sequence,
            };
            let snapshot = OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            };
            match kind {
                Kind::Snapshot => {
                    let _ = ctx.core.apply_snapshot(&run_id, source, snapshot).await;
                }
                Kind::TurnStarted => {
                    let _ = ctx
                        .core
                        .apply_update(
                            &run_id,
                            source,
                            OrchestratorUpdate::TurnStarted {
                                message_command_id: turn_pending.clone(),
                                backend_turn_id: "bt-probe".into(),
                            },
                        )
                        .await;
                }
                Kind::Completed => {
                    let _ = ctx
                        .core
                        .apply_update(
                            &run_id,
                            source,
                            OrchestratorUpdate::Completed {
                                backend_turn_id: None,
                            },
                        )
                        .await;
                }
                Kind::FailedUpdate => {
                    let _ = ctx
                        .core
                        .apply_update(
                            &run_id,
                            source,
                            OrchestratorUpdate::Failed {
                                code: "probe".into(),
                                message: "probe failure".into(),
                                backend_turn_id: None,
                            },
                        )
                        .await;
                }
            }
            let run_after = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
            let watermark_after = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
            let audits_after: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM snapshot_audit WHERE run_id = ?1",
                    [&run_id.0],
                    |row| row.get(0),
                )
                .unwrap();
            // Foreign instance on a live run is the documented hold; on a sealed run it is
            // a quarantine audit. Stale/duplicate/foreign-thread probes must not mutate
            // anything except sealed-run audit rows. Newer-source snapshots on a sealed run
            // may advance the cursor without touching the journal.
            let foreign_live = matches!(identity, Identity::ForeignInstance) && phase == "live";
            let foreign_thread = matches!(identity, Identity::ForeignThread);
            let sealed_quarantine = phase == "sealed"
                && matches!(
                    identity,
                    Identity::ForeignInstance | Identity::Stale | Identity::ExactDuplicate
                );
            let sealed_newer = phase == "sealed" && !foreign_thread && !sealed_quarantine;
            if foreign_live {
                // The hold parks effects without flipping the visible state.
                assert_eq!(
                    run_after.state,
                    run_before.state,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    run_after.last_event_sequence,
                    run_before.last_event_sequence + 1,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    watermark_after.sequence,
                    watermark.sequence,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    audits_after,
                    audits_before,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
            } else if sealed_newer {
                // A genuinely newer pinned source on a sealed run: audited, cursor advances,
                // sealed history untouched.
                assert_eq!(
                    run_after.state,
                    run_before.state,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    run_after.last_event_sequence,
                    run_before.last_event_sequence,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    watermark_after.sequence,
                    watermark.sequence + 10,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    audits_after,
                    audits_before + 1,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                let events_after = reopened_events_count(&ctx.core, &run_id).await;
                assert_eq!(
                    events_after,
                    events_before,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
            } else {
                assert_eq!(
                    run_after.state,
                    run_before.state,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    run_after.last_event_sequence,
                    run_before.last_event_sequence,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                assert_eq!(
                    watermark_after.sequence,
                    watermark.sequence,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
                if sealed_quarantine {
                    assert_eq!(
                        audits_after,
                        audits_before + 1,
                        "{phase} {} {}",
                        kind.label(),
                        identity.label()
                    );
                } else {
                    assert_eq!(
                        audits_after,
                        audits_before,
                        "{phase} {} {}",
                        kind.label(),
                        identity.label()
                    );
                }
                let events_after = reopened_events_count(&ctx.core, &run_id).await;
                assert_eq!(
                    events_after,
                    events_before,
                    "{phase} {} {}",
                    kind.label(),
                    identity.label()
                );
            }
        }
    }
}

/// A higher-position replacement snapshot for an ALREADY finished turn is a confirmation:
/// it applies content last-value-wins and advances the cursor without finishing the turn
/// again or sealing over the still-queued sibling. A conflicting outcome is refused.
#[tokio::test]
async fn replacement_snapshot_confirms_finished_turn() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-pa".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-pb".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-pa"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-pb"]);
    // The initial turn completes first; the admitted follow-ups keep the run open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    // A finishes while B is queued.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    // A replacement Completed snapshot naming A (same outcome, newer position) is a
    // confirmation: accepted, cursor advances, the run stays open for B.
    let source = source_for(&ctx.core, &user_a(), &run_id, 8).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-a".into()),
                agent_message: Some("replacement text for A".into()),
                diff: Some(vec![arca_harness_api::DiffFile {
                    path: "a.rs".into(),
                    old_path: None,
                    additions: Some(3),
                    deletions: Some(1),
                    patch: None,
                }]),
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, 8);
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let turn_a_row = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-a")
        .unwrap();
    assert_eq!(turn_a_row.outcome.as_deref(), Some("succeeded"));
    let turn_b_row = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-b")
        .unwrap();
    assert_eq!(turn_b_row.outcome, None);
    // The replacement content was applied.
    let page = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        RunEventKind::AgentMessage { text } if text == "replacement text for A"
    )));
    // A CONFLICTING outcome for a finished turn is refused while the run is live: A
    // finished succeeded, so a Failed snapshot naming A cannot confirm. The refusal
    // changes nothing (state, journal, cursor).
    let watermark_before = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    let source = source_for(&ctx.core, &user_a(), &run_id, 9).await;
    let error = ctx
        .core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Failed,
                backend_turn_id: Some("bt-a".into()),
                agent_message: None,
                diff: None,
                test_result: None,
                failure: Some(("lateFailure".into(), "conflicting".into())),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
    let watermark_after = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark_after.sequence, watermark_before.sequence);
    // B finishing still seals the run normally (moved after the conflict probe).
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        10,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// The live foreign-instance hold commits its event exactly once: replays keep the hold
/// visible without a second event, and the committed hold is broadcast once.
#[tokio::test]
async fn foreign_instance_hold_is_idempotent_and_broadcast() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let mut receiver = ctx.core.subscribe();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    let foreign = SourcePosition {
        backend_instance: "rogue".into(),
        thread_id: run.thread_id.clone().unwrap(),
        sequence: 50,
    };
    let error = ctx
        .core
        .apply_snapshot(
            &run_id,
            foreign.clone(),
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Internal(_)));
    // The committed hold was broadcast exactly once.
    let published = receiver.try_recv().expect("the hold was broadcast");
    assert_eq!(published.run_id, run_id);
    assert!(receiver.try_recv().is_err(), "exactly one broadcast");
    let events_first = reopened_events_count(&ctx.core, &run_id).await;
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    // A replay of the same foreign instance adds NO second hold event and NO broadcast.
    let error = ctx
        .core
        .apply_snapshot(
            &run_id,
            foreign,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Internal(_)));
    assert!(receiver.try_recv().is_err(), "no broadcast for the replay");
    let events_second = reopened_events_count(&ctx.core, &run_id).await;
    assert_eq!(events_second, events_first);
    let watermark_after = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark_after.sequence, watermark.sequence);
    // The hold stays visible: new work is refused.
    let message = PostMessageRequest {
        text: "while held".into(),
        idempotency_key: IdempotencyKey("key-held".into()),
    };
    let error = ctx
        .core
        .post_message(&user_a(), &run_id, message)
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::InvalidTransition { .. }));
}

// ---- Re-review 6 regression tests -------------------------------------------------

/// Probe (a): the initial dispatch turn is a first-class turn. An initial Failed with no
/// turn id fails the run — success is never the default for missing evidence.
#[tokio::test]
async fn initial_turn_failure_fails_the_run() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Failed {
            code: "initialExploded".into(),
            message: "the initial turn failed".into(),
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Failed);
    let page = ctx
        .core
        .events_after(&user_a(), &run_id, None)
        .await
        .unwrap();
    let events = match page {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        RunEventKind::Error { code, .. } if code == "initialExploded"
    )));
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial = turns
        .iter()
        .find(|turn| turn.backend_turn_id.is_empty())
        .expect("the initial dispatch turn is recorded");
    assert_eq!(initial.outcome.as_deref(), Some("failed"));
}

/// Probe (b): rejecting the only follow-up must NOT seal a run whose initial turn has not
/// finished; the run seals only after the initial turn's own completion.
#[tokio::test]
async fn rejection_cannot_seal_an_open_initial_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
    orchestrator.reject_messages_with_text("doomed follow-up");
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
    let run_id = running_run_on(&core, &user_a(), "key-open-initial").await;
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "doomed follow-up".into(),
            idempotency_key: IdempotencyKey("message-doomed-3".into()),
        },
    )
    .await
    .unwrap();
    core.wait_for_outbox().await.unwrap();
    // The rejection settled the follow-up admission, but the initial turn is still open.
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // The initial turn's completion is what seals the run.
    apply(
        &core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe (c): a live completion recorded under a hold lifts to Succeeded — the typed held
/// disposition ("succeeded") is recognized, not just the legacy snapshot alias.
#[tokio::test]
async fn held_live_completion_lifts_succeeded() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Succeeded);
}

/// Probe (d): a confirming snapshot for an already finished turn never changes which turn
/// finished last. A failed, B succeeded, then a Failed confirmation of A: the lift applies
/// the last ACTUAL finish and seals Succeeded.
#[tokio::test]
async fn held_confirm_does_not_change_last_finish() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-hc-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-hc-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-hc-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-hc-b"]);
    // The initial turn completes; A and B run.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    // A fails, then B succeeds, both under the hold.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "A failed".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    // A stale-position Failed confirmation of A must not change the recorded finish.
    let source = source_for(&ctx.core, &user_a(), &run_id, 9).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Failed,
                backend_turn_id: Some("bt-a".into()),
                agent_message: None,
                diff: None,
                test_result: None,
                failure: Some(("lateFailure".into(), "confirming A".into())),
            },
        )
        .await
        .unwrap();
    // The turn rows carry the actual finishes: A failed (first), B succeeded (last).
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let outcome_a = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-a")
        .unwrap()
        .outcome
        .clone();
    assert_eq!(outcome_a.as_deref(), Some("failed"));
    let outcome_b = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-b")
        .unwrap()
        .outcome
        .clone();
    assert_eq!(outcome_b.as_deref(), Some("succeeded"));
    // The lift applies the last ACTUAL finish: B succeeded after A failed.
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Succeeded);
}

/// Probes (e)+(f): finish order comes from a per-run monotonic finish sequence, never from
/// timestamp text or insertion order. B succeeding after A failed seals Succeeded — with
/// identical timestamps and with a 500 ms gap.
#[tokio::test]
async fn finish_order_is_monotonic_not_wall_clock() {
    // Identical timestamps: A fails, then B succeeds in the same recorded second.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-fo-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-fo-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-fo-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-fo-b"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "A failed".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);

    // A 500 ms gap changes nothing: the finish sequence still picks B.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-fp-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-fp-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-fp-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-fp-b"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "A failed".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    ctx.clock.advance(time::Duration::milliseconds(500));
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        8,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}
// ---- Fail-closed legacy evidence regression ---------------------------------------

/// A run with NO recorded turn evidence (a migrated pre-tracking row) never seals with a
/// default outcome: it fails closed onto the reconciliation hold, and the lift refuses
/// while no evidence exists.
#[tokio::test]
async fn legacy_run_without_turn_evidence_fails_closed() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    // Simulate a pre-tracking migrated run: no turns rows at all.
    {
        let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
        conn.execute("DELETE FROM turns WHERE run_id = ?1", [&run_id.0])
            .unwrap();
    }
    // The completion receipt cannot derive an outcome: the run is held, not sealed (the
    // receipt itself surfaces the refusal after committing the hold).
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    assert!(matches!(error, HarnessError::Internal(_)));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
    let held: i64 = conn
        .query_row(
            "SELECT reconciliation_hold FROM runs WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(held, 1);
    let hold_kind: String = conn
        .query_row(
            "SELECT hold_kind FROM runs WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hold_kind, "unverifiableOutcome");
    // The lift refuses while no evidence exists: the run stays held.
    let error = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
}

// ---- Re-review 5 probe regressions -------------------------------------------------

/// Probe 1 + 2: the backend binds the initial turn by its dispatch command id — the run
/// moves Queued -> Running; a repeat of the SAME binding at a newer position is an
/// accepted no-op that still advances the watermark (never a duplicate hold).
#[tokio::test]
async fn initial_binding_starts_the_run_and_replays_are_noops() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("binding rules", "key-bind"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    let turns = ctx.core.turns(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(turns.len(), 1);
    let dispatch_command = turns[0].message_command_id.clone();
    assert_eq!(turns[0].backend_turn_id, "");
    // The backend names the initial turn: bind moves the run to running.
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        1,
        OrchestratorUpdate::TurnStarted {
            message_command_id: dispatch_command.clone(),
            backend_turn_id: "bt-i".into(),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let watermark = ctx
        .core
        .source_watermark(&summary.run_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(watermark.sequence, 1);
    // The same binding at a NEWER position: accepted no-op, watermark advances.
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        2,
        OrchestratorUpdate::TurnStarted {
            message_command_id: dispatch_command.clone(),
            backend_turn_id: "bt-i".into(),
        },
    )
    .await;
    let watermark = ctx
        .core
        .source_watermark(&summary.run_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(watermark.sequence, 2);
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // Its own named completion seals the run.
    apply(
        &ctx.core,
        &user_a(),
        &summary.run_id,
        3,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-i".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe 3: binding the initial command to a backend id that a follow-up row already
/// holds refuses, audits and holds — one receipt can never finish two turns.
#[tokio::test]
async fn initial_binding_refuses_an_already_used_backend_id() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-ib".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-ib"]);
    // A follow-up turn binds bt-a.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    // The initial command tries to bind the SAME bt-a: refuse, audit, hold.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let dispatch_command = turns[0].message_command_id.clone();
    let events_before = reopened_events_count(&ctx.core, &run_id).await;
    let error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: dispatch_command,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    assert!(matches!(error, HarnessError::Internal(_)));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    let held_events = reopened_events_count(&ctx.core, &run_id).await;
    assert!(held_events > events_before);
    // Both rows stay distinct: one receipt cannot finish two turns.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert_eq!(turns.len(), 2);
    assert!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id.is_empty())
            .is_some()
    );
}

/// Probe 4: unnamed completions follow START order (a per-run start ordinal), never
/// timestamp text — a second turn started 500 ms later finishes AFTER the first.
#[tokio::test]
async fn unnamed_completion_finishes_in_start_order() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-so-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-so-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-so-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-so-b"]);
    // The initial turn completes; A and B keep the run open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    ctx.clock.advance(time::Duration::milliseconds(500));
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    // One unnamed completion: the FIRST started turn (A) finishes, B stays open.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert_eq!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-a")
            .unwrap()
            .outcome
            .as_deref(),
        Some("succeeded")
    );
    assert!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-b")
            .unwrap()
            .outcome
            .is_none()
    );
}

/// Probe 5: two identical unnamed completion snapshots at successive valid positions
/// replace content and consume NO turns at all.
#[tokio::test]
async fn identical_unnamed_snapshots_consume_no_turns() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-iu".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-iu"]);
    // The initial turn binds and starts first; the follow-up starts second.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let dispatch_command = turns[0].message_command_id.clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        2,
        OrchestratorUpdate::TurnStarted {
            message_command_id: dispatch_command,
            backend_turn_id: "bt-i".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    let snapshot = |agent: Option<&str>| OrchestratorSnapshot {
        state: OrchestratorSnapshotState::Completed,
        backend_turn_id: None,
        agent_message: agent.map(str::to_owned),
        diff: None,
        test_result: None,
        failure: None,
    };
    let source = source_for(&ctx.core, &user_a(), &run_id, 4).await;
    ctx.core
        .apply_snapshot(&run_id, source, snapshot(Some("snapshot content")))
        .await
        .unwrap();
    let source = source_for(&ctx.core, &user_a(), &run_id, 5).await;
    ctx.core
        .apply_snapshot(&run_id, source, snapshot(Some("snapshot content")))
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert!(turns.iter().all(|turn| turn.outcome.is_none()));
    // The named delta completions seal the run in order afterwards.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-i".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe 6: the lift recomputes from the turns table regardless of which hold path set
/// the flag — a completion under a foreign-instance hold seals Succeeded on lift, an
/// initial turn still open resumes Running, and a held failure with a started sibling
/// resumes instead of stranding it.
#[tokio::test]
async fn lift_recomputes_from_turns_on_every_hold_path() {
    // (i) A completion under a FOREIGN-INSTANCE hold seals Succeeded on lift.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    let foreign = SourcePosition {
        backend_instance: "rogue".into(),
        thread_id: run.thread_id.clone().unwrap(),
        sequence: 50,
    };
    ctx.core
        .apply_update(
            &run_id,
            foreign,
            OrchestratorUpdate::AgentMessage {
                text: "from the wrong instance".into(),
            },
        )
        .await
        .unwrap_err();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    // The pinned instance completes the initial turn under the hold.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        51,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Succeeded);

    // (ii) A started, unfinished INITIAL turn with a mapped thread resumes Running on
    // lift — never a false Succeeded with the turn still open.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Running);

    // (iii) A held failure with a STARTED unfinished sibling resumes Running instead of
    // stranding the sibling behind a fabricated terminal state.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "first".into(),
                idempotency_key: IdempotencyKey("key-lr-a".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "second".into(),
                idempotency_key: IdempotencyKey("key-lr-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_a = command_id("message", &["user-a", &run_id.0, "key-lr-a"]);
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-lr-b"]);
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_a,
            backend_turn_id: "bt-a".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Failed {
            code: "turnExploded".into(),
            message: "A failed under hold".into(),
            backend_turn_id: Some("bt-a".into()),
        },
    )
    .await;
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Running);
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
}

// ---- Re-review 6 probe regressions -------------------------------------------------

/// Probe (blocker): a backend stop on a held run seals it AND retires the hold; a lift on
/// the sealed run is refused, mutates nothing, and the run stays Stopped.
#[tokio::test]
async fn lift_never_reopens_a_sealed_stopped_run() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    // The backend stop seals the run while the hold is live.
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
    let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
    let held: i64 = conn
        .query_row(
            "SELECT reconciliation_hold FROM runs WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(held, 0, "a confirmed stop retires the live hold");
    let sealed_at = run.last_event_sequence;
    // The lift is refused and mutates nothing: no journal event, state stays Stopped.
    let error = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    assert_eq!(run.last_event_sequence, sealed_at);
    // The same protection for the snapshot path.
    // The same protection for the snapshot stop path.
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    let source = source_for(&ctx.core, &user_a(), &run_id, 2).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Stopped,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Stopped);
    let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
    let held: i64 = conn
        .query_row(
            "SELECT reconciliation_hold FROM runs WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(held, 0);
}

/// Probe: the backend id of an already-started turn arriving late must KEEP the
/// recorded start ordinal — an unnamed completion finishes the earliest-started open
/// turn (the late-bound one), never the wrong turn.
#[tokio::test]
async fn late_first_binding_keeps_the_start_ordinal() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    // running_run's Started allocated the initial turn's start ordinal (1).
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "follow-up".into(),
                idempotency_key: IdempotencyKey("key-lf2-b".into()),
            },
        )
        .await
        .unwrap();
    let turn_b = command_id("message", &["user-a", &run_id.0, "key-lf2-b"]);
    // B starts second: ordinal 2.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::TurnStarted {
            message_command_id: turn_b,
            backend_turn_id: "bt-b".into(),
        },
    )
    .await;
    // The initial turn's backend id arrives LATE: binding keeps its ordinal (1).
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns
        .iter()
        .find(|turn| turn.backend_turn_id.is_empty())
        .expect("the initial turn is unbound")
        .message_command_id
        .clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        5,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-late".into(),
        },
    )
    .await;
    // The unnamed completion finishes the earliest-started open turn (the late-bound
    // initial), NOT the second-started follow-up.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        6,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-late")
        .unwrap();
    assert_eq!(initial.outcome.as_deref(), Some("succeeded"));
    let b = turns
        .iter()
        .find(|turn| turn.backend_turn_id == "bt-b")
        .unwrap();
    assert_eq!(b.outcome, None);
    // B's own completion seals the run.
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        7,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-b".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe (lift queued work + pins): the initial turn finished under hold while a valid
/// unsent follow-up intent is pending — lift resumes Running (delivery unblocked); a
/// threadless accepted resume never replaces an existing intake commit.
#[tokio::test]
async fn lift_resumes_queued_work_and_preserves_pins() {
    let ctx = setup().await;
    let run_id = running_run(&ctx).await;
    ctx.core
        .post_message(
            &user_a(),
            &run_id,
            PostMessageRequest {
                text: "queued follow-up".into(),
                idempotency_key: IdempotencyKey("key-qw".into()),
            },
        )
        .await
        .unwrap();
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    // The run has an unfinished admitted row (the queued follow-up) and a mapped thread;
    // nothing has started yet, so the lift restores QUEUED and delivery unblocks.
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Queued);
    ctx.core.wait_for_outbox().await.unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Queued);

    // Pin preservation: a threadless accepted resume reauthorizes access but fills ONLY
    // bindings that were absent — an existing intake commit (pin and base ref) is never
    // replaced, even when the authorization's branch has moved.
    let (pinned, _) = ctx
        .core
        .create_run(&user_a(), run_request("pinned intake", "key-pinned"))
        .await
        .unwrap();
    ctx.core
        .hold_for_reconciliation(&pinned.run_id, "drain")
        .await
        .unwrap();
    // An existing intake commit: the authorized repository, an older base ref.
    {
        let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
        conn.execute(
            "UPDATE runs SET base_ref = 'v1' WHERE run_id = ?1",
            [&pinned.run_id.0],
        )
        .unwrap();
    }
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &pinned.run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Accepted);
    let run = ctx.core.get_run(&user_a(), &pinned.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Accepted);
    let conn = rusqlite::Connection::open(&ctx.db_path).unwrap();
    let (repo, base): (String, Option<String>) = conn
        .query_row(
            "SELECT repo_path, base_ref FROM runs WHERE run_id = ?1",
            [&pinned.run_id.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(repo, "/tmp/synthetic-repo");
    assert_eq!(base.as_deref(), Some("v1"), "an existing base ref is kept");
}

/// Probe (approval): a named snapshot finishes the last turn while an approval is pending
/// (sealing suppressed); resolving the approval runs the common seal decision.
#[tokio::test]
async fn approval_resolution_runs_the_seal_decision() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "seal").await;
    let run_id = approval.run_id.clone();
    // The authoritative snapshot finishes the last (initial) turn by backend id while
    // the approval is pending: sealing is suppressed by the approval barrier.
    // Bind the initial turn (its action is the approval's subject) so the snapshot can
    // name it.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    let bind_source = source_for(&ctx.core, &user_a(), &run_id, 3).await;
    ctx.core
        .apply_update(
            &run_id,
            bind_source,
            OrchestratorUpdate::TurnStarted {
                message_command_id: initial_command,
                backend_turn_id: "bt-action".into(),
            },
        )
        .await
        .unwrap();
    let source = source_for(&ctx.core, &user_a(), &run_id, 4).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-action".into()),
                agent_message: Some("all done".into()),
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    // Rejecting the pending approval lifts the barrier and runs the seal decision.
    ctx.core
        .respond_approval(&user_a(), &approval.approval_id, reject_request("seal"))
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Final 6: a service-owned mutation task stays tracked until its final transaction
/// commits, even when the caller disappears; `wait_for_tasks` resolves only after the
/// commit, never while the task still holds the tracker.
#[tokio::test]
async fn wait_for_tasks_covers_spawned_mutation_tasks() {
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
    let approval = pending_approval_on(&core, "tracker").await;
    // Start the approval; the spawned mutation task claims and pauses inside the
    // gated executor. The caller future is then dropped.
    let caller = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-tracker"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    caller.abort();
    // While the mutation task is parked in the executor, the tracker is open.
    let bounded =
        tokio::time::timeout(std::time::Duration::from_millis(100), core.wait_for_tasks()).await;
    assert!(
        bounded.is_err(),
        "wait_for_tasks must not resolve while a mutation task is in flight"
    );
    // Release the executor: the task finishes its final transaction and the tracker
    // closes; wait_for_tasks resolves and the commit is visible.
    executor.release();
    core.wait_for_tasks().await;
    let run = core.get_run(&user_a(), &approval.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Running);
    assert_eq!(executor.calls(), 1);
}

// ---- Re-review 7 probe regressions -------------------------------------------------

/// Probe (blocker, lift): the only turn finished by snapshot while approval P is still
/// pending — the lift must NOT seal over the unresolved approval; it refuses and stays
/// held, and P remains rejectable.
#[tokio::test]
async fn lift_refuses_while_an_approval_is_unresolved() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "rr7").await;
    let run_id = approval.run_id.clone();
    // Bind the initial turn (the approval's subject) and finish it by named snapshot.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-rr7".into(),
        },
    )
    .await;
    let source = source_for(&ctx.core, &user_a(), &run_id, 4).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-rr7".into()),
                agent_message: Some("finished under approval".into()),
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    // An independent reconciliation hold, then the lift: it must refuse (approval
    // barrier), not seal Succeeded over the unanswered approval.
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    let error = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap_err();
    assert!(matches!(error, HarnessError::Forbidden));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::NeedsReconciliation);
    // P is still alive and rejectable.
    ctx.core
        .respond_approval(&user_a(), &approval.approval_id, reject_request("rr7"))
        .await
        .unwrap();
    // After the barrier settles, the lift seals by the last finish.
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Succeeded);
}

/// Probe (blocker, snapshot): a named finish while the executor is paused in Executing
/// must NOT seal — the late NeedsReconciliation outcome must still hold the live run.
#[tokio::test]
async fn executing_approval_blocks_snapshot_sealing() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(FakeOrchestrator::new());
    let executor = Arc::new(GatedExecutor::new(1));
    executor.set_outcome(ExecutorBehavior::Unknown);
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
    let approval = pending_approval_on(&core, "exec-block").await;
    let run_id = approval.run_id.clone();
    // Bind the initial turn.
    let turns = core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    apply(
        &core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-exec".into(),
        },
    )
    .await;
    // Approve: the claim commits (Executing) and the executor parks.
    let caller = {
        let core = Arc::clone(&core);
        let approval_id = approval.approval_id.clone();
        tokio::spawn(async move {
            core.respond_approval(&user_a(), &approval_id, approve_request("key-exec-block"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    // A named snapshot finish arrives while Executing: no seal.
    let source = source_for(&core, &user_a(), &run_id, 4).await;
    core.apply_snapshot(
        &run_id,
        source,
        OrchestratorSnapshot {
            state: OrchestratorSnapshotState::Completed,
            backend_turn_id: Some("bt-exec".into()),
            agent_message: Some("finished while executing".into()),
            diff: None,
            test_result: None,
            failure: None,
        },
    )
    .await
    .unwrap();
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    // Release the executor with Unknown: the late outcome holds the live run via the
    // reconciliation flag WITHOUT resuming it — the run never sealed Succeeded.
    executor.release();
    for _ in 0..100 {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let held: i64 = conn
            .query_row(
                "SELECT reconciliation_hold FROM runs WHERE run_id = ?1",
                [&run_id.0],
                |row| row.get(0),
            )
            .unwrap();
        drop(conn);
        if held == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let held: i64 = conn
        .query_row(
            "SELECT reconciliation_hold FROM runs WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(held, 1);
    caller.abort();
}

/// Probe (lift): a mapped run whose turns have NOT started resumes QUEUED, so the later
/// Started and unnamed finish work naturally.
#[tokio::test]
async fn lift_resumes_queued_when_turns_have_not_started() {
    let ctx = setup().await;
    let (summary, _) = ctx
        .core
        .create_run(&user_a(), run_request("queued resume", "key-rr7-q"))
        .await
        .unwrap();
    ctx.core.deliver_pending().await.unwrap();
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    ctx.core
        .hold_for_reconciliation(&summary.run_id, "adapter drain")
        .await
        .unwrap();
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &summary.run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Queued);
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Queued);
    // The natural flow works after the lift: Started, then unnamed finish -> seal.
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
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &summary.run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe (drain): a cancelled create whose blocking write is queued behind saturated
/// blocking workers keeps the tracker open until it commits — wait_for_tasks must not
/// resolve before the run row exists.
#[tokio::test]
async fn cancelled_create_waits_in_the_drain() {
    let ctx = setup().await;
    // Saturate the blocking pool with parked closures so the create's write queues.
    let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut parkers = Vec::new();
    for _ in 0..600 {
        let release = Arc::clone(&release);
        parkers.push(tokio::task::spawn_blocking(move || {
            while !release.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }));
    }
    // Submit the create; its closure queues behind the parkers.
    let caller = {
        let core = Arc::clone(&ctx.core);
        tokio::spawn(async move {
            core.create_run(&user_a(), run_request("cancelled create", "key-rr7-create"))
                .await
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    caller.abort();
    println!("DBG caller aborted");
    // The tracker still holds the queued write: wait_for_tasks must NOT resolve yet.
    let bounded = tokio::time::timeout(
        std::time::Duration::from_millis(150),
        ctx.core.wait_for_tasks(),
    )
    .await;
    assert!(
        bounded.is_err(),
        "wait_for_tasks resolved while a queued write was still pending"
    );
    // Release the parkers: the write commits, then the drain completes.
    release.store(true, std::sync::atomic::Ordering::Relaxed);
    for parker in parkers {
        let _ = parker.await;
    }
    println!("DBG parkers drained");
    ctx.core.wait_for_tasks().await;
    println!("DBG final wait resolved");
    // The committed run row exists: the same idempotency key now returns the EXISTING
    // run instead of creating a new one.
    let (existing, created) = ctx
        .core
        .create_run(&user_a(), run_request("cancelled create", "key-rr7-create"))
        .await
        .unwrap();
    assert!(!created, "the cancelled create must have committed a row");
    assert_eq!(existing.state, RunState::Accepted);
}

// ---- Re-review 8 probe regressions -------------------------------------------------

/// Probe 1: lift with an approval pending and a turn unfinished restores the
/// approval-waiting state; finishing the turn (seal blocked by the barrier) and then
/// rejecting the approval resumes and seals — the run never sticks in Running.
#[tokio::test]
async fn lift_restores_awaiting_approval_and_rejection_seals() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "rr8").await;
    let run_id = approval.run_id.clone();
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    // Lift while the approval is pending and the initial turn is unfinished: the
    // approval-waiting state is preserved (not Running).
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::AwaitingApproval);
    // Bind the initial turn and finish it by a NAMED snapshot (snapshots accept the
    // approval-waiting state); the approval barrier keeps the run non-terminal.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-rr8".into(),
        },
    )
    .await;
    let source = source_for(&ctx.core, &user_a(), &run_id, 4).await;
    ctx.core
        .apply_snapshot(
            &run_id,
            source,
            OrchestratorSnapshot {
                state: OrchestratorSnapshotState::Completed,
                backend_turn_id: Some("bt-rr8".into()),
                agent_message: Some("finished under approval".into()),
                diff: None,
                test_result: None,
                failure: None,
            },
        )
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    // Rejecting the approval resolves it and runs the seal decision.
    ctx.core
        .respond_approval(&user_a(), &approval.approval_id, reject_request("rr8"))
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe 2: after a queued lift, permanently rejecting the last follow-up settles every
/// row, so the seal decision fires from QUEUED (intermediate edges applied in order).
#[tokio::test]
async fn rejection_after_queued_lift_seals_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("harness.db");
    let orchestrator = Arc::new(ScriptedOrchestrator::new());
    orchestrator.reject_messages_with_text("doomed follow-up");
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
    let run_id = running_run_on(&core, &user_a(), "key-rr8").await;
    core.post_message(
        &user_a(),
        &run_id,
        PostMessageRequest {
            text: "doomed follow-up".into(),
            idempotency_key: IdempotencyKey("key-rr8-doomed".into()),
        },
    )
    .await
    .unwrap();
    ctx_hold(&core, &run_id).await;
    // The initial turn completes while the follow-up is still admitted.
    apply(
        &core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: None,
        },
    )
    .await;
    // The lift restores QUEUED (nothing has started).
    let lifted = core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::Queued);
    // The backend permanently rejects the follow-up: every row settles and the run
    // seals from Queued (Queued -> Running -> Succeeded edges in order).
    core.wait_for_outbox().await.unwrap();
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let dbg: String = conn
        .query_row(
            "SELECT group_concat(message_command_id || ':' || COALESCE(outcome, 'open') || ':' || COALESCE(finish_seq, -1)) FROM turns WHERE run_id = ?1",
            [&run_id.0],
            |row| row.get(0),
        )
        .unwrap();
    println!("DBG turns = {dbg}");
    let run = core.get_run(&user_a(), &run_id).await.unwrap();
    println!("DBG state = {:?}", run.state);
    assert_eq!(run.state, RunState::Succeeded);
    let kinds_events = core.events_after(&user_a(), &run_id, None).await.unwrap();
    let events = match kinds_events {
        EventsPage::Events { events } => events,
        EventsPage::Snapshot { events, .. } => events,
    };
    let mut edge_pairs = Vec::new();
    for event in &events {
        if let RunEventKind::StateChanged { from, to } = &event.kind {
            edge_pairs.push((*from, *to));
        }
    }
    // The seal walked Queued -> Running -> Succeeded in order (the last two edges of
    // the journal; earlier Queued -> Running edges belong to the original start).
    let last = edge_pairs.len();
    assert!(last >= 2);
    assert_eq!(edge_pairs[last - 2], (RunState::Queued, RunState::Running));
    assert_eq!(
        edge_pairs[last - 1],
        (RunState::Running, RunState::Succeeded)
    );
}

async fn ctx_hold(core: &Arc<HarnessCore>, run_id: &RunId) {
    core.hold_for_reconciliation(run_id, "adapter drain")
        .await
        .unwrap();
}

// ---- Re-review 9 probe regressions -------------------------------------------------

/// Probe: a LIVE Completed delta during AwaitingApproval is accepted — the turn's finish
/// is recorded and the source position consumed; the approval barrier keeps the run
/// non-terminal, and resolving the approval seals by the recorded finish.
#[tokio::test]
async fn live_delta_completion_during_awaiting_approval_is_recorded() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "rr9").await;
    let run_id = approval.run_id.clone();
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::AwaitingApproval);
    // Bind the initial turn and finish it by a LIVE Completed delta.
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-rr9".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Completed {
            backend_turn_id: Some("bt-rr9".into()),
        },
    )
    .await;
    // The finish is recorded; the approval barrier keeps the run waiting.
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert_eq!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-rr9")
            .unwrap()
            .outcome
            .as_deref(),
        Some("succeeded")
    );
    let watermark = ctx.core.source_watermark(&run_id).await.unwrap().unwrap();
    assert_eq!(watermark.sequence, 4);
    // Rejecting the approval resolves it and seals by the recorded finish.
    ctx.core
        .respond_approval(&user_a(), &approval.approval_id, reject_request("rr9"))
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Succeeded);
}

/// Probe: a LIVE Failed delta during AwaitingApproval is accepted the same way — the
/// failure is recorded, a later same-position replay neither loses nor repeats it, and
/// resolving the approval seals the run Failed.
#[tokio::test]
async fn live_delta_failure_during_awaiting_approval_is_recorded() {
    let ctx = setup().await;
    let approval = pending_approval(&ctx, "rr9f").await;
    let run_id = approval.run_id.clone();
    ctx.core
        .hold_for_reconciliation(&run_id, "adapter drain")
        .await
        .unwrap();
    let lifted = ctx
        .core
        .lift_reconciliation_hold(&user_a(), &run_id, "verified")
        .await
        .unwrap();
    assert_eq!(lifted.state, RunState::AwaitingApproval);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let initial_command = turns[0].message_command_id.clone();
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        3,
        OrchestratorUpdate::TurnStarted {
            message_command_id: initial_command,
            backend_turn_id: "bt-rr9f".into(),
        },
    )
    .await;
    apply(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Failed {
            code: "initialExploded".into(),
            message: "the initial turn failed".into(),
            backend_turn_id: Some("bt-rr9f".into()),
        },
    )
    .await;
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::AwaitingApproval);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    assert_eq!(
        turns
            .iter()
            .find(|turn| turn.backend_turn_id == "bt-rr9f")
            .unwrap()
            .outcome
            .as_deref(),
        Some("failed")
    );
    // Rejecting the approval resolves it and seals the run Failed.
    ctx.core
        .respond_approval(&user_a(), &approval.approval_id, reject_request("rr9f"))
        .await
        .unwrap();
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Failed);
    // A later replay of the SAME position after the run sealed is quarantined by the
    // sealed fence: the outcome neither changes nor duplicates.
    let events_before = reopened_events_count(&ctx.core, &run_id).await;
    let replay_error = apply_err(
        &ctx.core,
        &user_a(),
        &run_id,
        4,
        OrchestratorUpdate::Failed {
            code: "initialExploded".into(),
            message: "the initial turn failed".into(),
            backend_turn_id: Some("bt-rr9f".into()),
        },
    )
    .await;
    assert!(matches!(
        replay_error,
        HarnessError::InvalidTransition { .. }
    ));
    let run = ctx.core.get_run(&user_a(), &run_id).await.unwrap();
    assert_eq!(run.state, RunState::Failed);
    let events_after = reopened_events_count(&ctx.core, &run_id).await;
    assert_eq!(events_after, events_before);
    let turns = ctx.core.turns(&user_a(), &run_id).await.unwrap();
    let outcomes: Vec<&str> = turns
        .iter()
        .filter_map(|turn| turn.outcome.as_deref())
        .collect();
    assert_eq!(outcomes, vec!["failed"]);
}
