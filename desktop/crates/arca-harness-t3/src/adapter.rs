//! The T3 orchestrator adapter. `T3Orchestrator` launches one T3 thread per
//! harness run through `orchestration.launchThread` with a per-run worktree
//! and pinned approval-required mode, follows the thread with
//! `orchestration.subscribeThread` from the core's stored watermark, maps T3
//! domain events onto `OrchestratorUpdate`s (see the crate README for the
//! table), applies them with `HarnessCore::apply_update` at their
//! `SourcePosition`, and answers Codex runtime requests from the approval
//! policy in `crate::policy`. Ledger entries are bound to the backend
//! instance that launched them; a changed instance quarantines the mapping
//! instead of reusing it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::orchestrator::DispatchReceipt;
use arca_harness::orchestrator::ExecutionContext;
use arca_harness::orchestrator::OrchestratorError;
use arca_harness::orchestrator::OrchestratorPort;
use arca_harness::orchestrator::OrchestratorUpdate;
use arca_harness::orchestrator::SourcePosition;
use arca_harness::orchestrator::StopReceipt;
use arca_harness::policy::AuthorizedProject;
use arca_harness_api::ApprovalSummary;
use arca_harness_api::HarnessError;
use arca_harness_api::RunId as HarnessRunId;
use arca_harness_api::RunState;
use arca_harness_api::RunSummary;
use arca_harness_api::ThreadId as HarnessThreadId;
use arca_t3::Actor;
use arca_t3::ApprovalDecision as T3Decision;
use arca_t3::CommandId;
use arca_t3::CreationSource;
use arca_t3::DispatchCommand;
use arca_t3::DispatchMode;
use arca_t3::LaunchInitialMessage;
use arca_t3::LaunchThreadInput;
use arca_t3::MessageDispatch;
use arca_t3::MessageId;
use arca_t3::ProviderInteractionMode;
use arca_t3::QueuedRunCancel;
use arca_t3::RunId as T3RunId;
use arca_t3::RunInterrupt;
use arca_t3::RuntimeMode;
use arca_t3::RuntimeRequestId;
use arca_t3::RuntimeRequestRespond;
use arca_t3::T3Auth;
use arca_t3::T3Client;
use arca_t3::T3Error;
use arca_t3::ThreadId as T3ThreadId;
use arca_t3::ThreadItem;
use arca_t3::WorkspaceStrategy;
use async_trait::async_trait;
use serde_json::Value;
use url::Url;

use crate::error::T3AdapterError;
use crate::events;
use crate::ledger::FollowEntry;
use crate::ledger::Ledger;
use crate::policy;
use crate::projects::ProjectMap;
use crate::projects::run_title;

/// First reconnect delay; doubles up to [`MAX_RECONNECT_BACKOFF`].
const INITIAL_RECONNECT_BACKOFF: Duration = Duration::from_millis(500);
const MAX_RECONNECT_BACKOFF: Duration = Duration::from_secs(10);
/// An update racing the dispatch commit (`accepted` still, or the thread
/// mapping not yet committed) retries this many times before it is dropped;
/// a dropped update replays on reconnect because the watermark never
/// advanced.
const COMMIT_RACE_RETRIES: u32 = 50;
const COMMIT_RACE_DELAY: Duration = Duration::from_millis(20);
/// How often an idle stream re-checks that the core, the mapping and the
/// credential are still worth following.
const STREAM_LIVENESS_TICK: Duration = Duration::from_secs(1);
const TICKET_MESSAGE: &str =
    "the T3 websocket ticket expired or was refused; reauthenticate the adapter";

/// What one subscription item tells the follow loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// Keep consuming the stream.
    Continue,
    /// Break out of the stream and reconnect; positions were not consumed,
    /// so the replay re-derives from the stored watermark.
    Reconcile,
    /// Exit the follower for good (quarantine, dead core, dead credential).
    Stop,
}

/// What one apply attempt did with its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApplyOutcome {
    /// The position is durably recorded at or behind the core watermark.
    Consumed,
    /// The update was legitimately skipped (benign transition, missing run);
    /// the position stays behind the watermark and replays.
    Skipped,
    /// A storage failure: stop consuming; the position replays.
    Reconcile,
}

pub struct T3Orchestrator {
    base: Url,
    auth: T3Auth,
    backend_instance: String,
    client: tokio::sync::Mutex<T3Client>,
    projects: ProjectMap,
    ledger: Ledger,
    core: Mutex<Weak<HarnessCore>>,
    followers: Mutex<HashMap<HarnessRunId, ()>>,
    /// Set at the end of `connect`; lets `&self` methods spawn followers
    /// that own an `Arc` handle.
    self_ref: Mutex<Weak<T3Orchestrator>>,
    /// A non-renewable websocket credential died: stop retrying and surface
    /// reauthentication instead of looping forever.
    reauth_required: AtomicBool,
}

impl std::fmt::Debug for T3Orchestrator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("T3Orchestrator")
            .field("base", &sanitized_origin(&self.base))
            .field("backend_instance", &self.backend_instance)
            .finish_non_exhaustive()
    }
}

/// Scheme, host and port only: no path, credentials, query or fragment.
fn sanitized_origin(base: &Url) -> String {
    format!(
        "{}://{}:{}",
        base.scheme(),
        base.host_str().unwrap_or("?"),
        base.port_or_known_default()
            .map(|port| port.to_string())
            .unwrap_or_else(|| "?".to_owned())
    )
}

impl T3Orchestrator {
    /// Connects to T3 and opens the adapter ledger. The base must be a bare
    /// origin (no credentials, query or fragment) and `backend_instance`
    /// must stay stable across adapter restarts against one T3 state
    /// directory: the core deduplicates updates against the stored
    /// watermark per instance, and ledger entries are bound to it.
    pub async fn connect(
        base: Url,
        auth: T3Auth,
        backend_instance: String,
        projects: ProjectMap,
        state_dir: PathBuf,
    ) -> Result<Arc<Self>, T3AdapterError> {
        if backend_instance.trim().is_empty() {
            return Err(T3AdapterError::State(
                "the backend instance id is required".to_owned(),
            ));
        }
        if !base.username().is_empty() || base.password().is_some() {
            return Err(T3AdapterError::Connection(
                "the T3 origin must not embed credentials; pass them out of band".to_owned(),
            ));
        }
        if base.query().is_some() || base.fragment().is_some() {
            return Err(T3AdapterError::Connection(
                "the T3 origin must be bare: no query or fragment".to_owned(),
            ));
        }
        let client = T3Client::connect(base.clone(), auth.clone())
            .await
            .map_err(T3AdapterError::from_client)?;
        let ledger = Ledger::open(&state_dir)?;
        let adapter = Arc::new(Self {
            base,
            auth,
            backend_instance,
            client: tokio::sync::Mutex::new(client),
            projects,
            ledger,
            core: Mutex::new(Weak::new()),
            followers: Mutex::new(HashMap::new()),
            self_ref: Mutex::new(Weak::new()),
            reauth_required: AtomicBool::new(false),
        });
        *adapter
            .self_ref
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::downgrade(&adapter);
        Ok(adapter)
    }

    /// Stores the harness core (weakly, to avoid an ownership cycle) and
    /// resumes following every dispatched run that this backend instance
    /// owns and that is neither terminal nor quarantined. Entries launched
    /// by a different backend instance are quarantined for reconciliation.
    pub fn attach(self: &Arc<Self>, core: Arc<HarnessCore>) {
        *self
            .core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::downgrade(&core);
        let _ = self.ledger.quarantine_foreign(&self.backend_instance);
        self.spawn_followers();
    }

    /// Waits until no follower task is running. Used at host shutdown and by
    /// tests that hand a state directory to a fresh adapter. Returns false
    /// when followers were still running after five seconds.
    pub async fn wait_idle(&self) -> bool {
        for _ in 0..100 {
            if self
                .followers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty()
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    fn spawn_followers(self: &Arc<Self>) {
        let followable = self.ledger.followable(&self.backend_instance);
        for (run_id, _entry) in followable {
            self.spawn_follower(HarnessRunId(run_id), false);
        }
    }

    /// Reserves and starts one follower. The reservation is inserted before
    /// the task spawns, so attach and dispatch races start exactly one
    /// stream per run.
    fn spawn_follower(&self, run_id: HarnessRunId, allow_terminal: bool) {
        let Some(adapter) = self
            .self_ref
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .upgrade()
        else {
            log::warn!("cannot follow run {}: the adapter handle is gone", run_id.0);
            return;
        };
        let entry = adapter.ledger.get(&run_id.0);
        let Some(entry) = entry else {
            return;
        };
        if entry.quarantined || (entry.terminal && !allow_terminal) {
            return;
        }
        let mut followers = adapter
            .followers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if followers.contains_key(&run_id) {
            return;
        }
        followers.insert(run_id.clone(), ());
        drop(followers);
        tokio::spawn(async move {
            let runner = Arc::clone(&adapter);
            runner.follow_run(run_id.clone()).await;
            adapter
                .followers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&run_id);
        });
    }

    async fn current_client(&self) -> T3Client {
        self.client.lock().await.clone()
    }

    /// Reconnects after a transport failure and installs the fresh client.
    /// With a non-renewable websocket credential, a refused reconnect sets
    /// the reauthentication flag instead of leaving the adapter to retry
    /// forever.
    async fn refresh_client(&self) {
        match T3Client::connect(self.base.clone(), self.auth.clone()).await {
            Ok(client) => *self.client.lock().await = client,
            Err(error) => {
                if matches!(self.auth, T3Auth::WsTicket(_)) {
                    if !self.reauth_required.swap(true, Ordering::Relaxed) {
                        log::error!("{TICKET_MESSAGE} (reconnect failed: {error})");
                    }
                } else {
                    log::warn!("T3 reconnect failed: {error}");
                }
            }
        }
    }

    /// Runs one client operation, reconnecting once on a transport failure.
    /// Re-sent commands are safe: their command ids deduplicate on T3.
    async fn run_rpc<T>(
        &self,
        step: impl for<'a> Fn(
            &'a T3Client,
        ) -> Pin<
            Box<dyn std::future::Future<Output = Result<T, T3Error>> + Send + 'a>,
        >,
    ) -> Result<T, OrchestratorError> {
        if self.reauth_required.load(Ordering::Relaxed) {
            return Err(OrchestratorError::Unavailable(TICKET_MESSAGE.to_owned()));
        }
        let client = self.current_client().await;
        match step(&client).await {
            Ok(value) => Ok(value),
            Err(T3Error::Closed(_) | T3Error::Connection(_)) => {
                self.refresh_client().await;
                if self.reauth_required.load(Ordering::Relaxed) {
                    return Err(OrchestratorError::Unavailable(TICKET_MESSAGE.to_owned()));
                }
                let fresh = self.current_client().await;
                step(&fresh).await.map_err(orchestrator_error)
            }
            Err(error) => Err(orchestrator_error(error)),
        }
    }

    /// Follows one run's thread until the mapping is quarantined, the core
    /// or the credential dies. A terminal run keeps its follower: queued
    /// follow-ups on the same thread must stay observed, and their events
    /// are no-ops against the finished harness run.
    async fn follow_run(self: Arc<Self>, run_id: HarnessRunId) {
        let mut backoff = INITIAL_RECONNECT_BACKOFF;
        loop {
            let Some(core) = self
                .core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .upgrade()
            else {
                return;
            };
            let Some(entry) = self.ledger.get(&run_id.0) else {
                return;
            };
            if entry.quarantined {
                return;
            }
            let thread_id = T3ThreadId::new(entry.thread_id.clone());
            let after = core
                .source_watermark(&run_id)
                .await
                .ok()
                .flatten()
                .filter(|position| position.backend_instance == self.backend_instance)
                .map(|position| position.sequence);
            match self
                .current_client()
                .await
                .subscribe_thread(thread_id.clone(), after, true)
                .await
            {
                Ok(mut stream) => {
                    backoff = INITIAL_RECONNECT_BACKOFF;
                    if let Flow::Stop = self
                        .flush_pending_responses(&core, &run_id, &thread_id)
                        .await
                    {
                        return;
                    }
                    loop {
                        let next = tokio::select! {
                            item = stream.next() => item,
                            _ = tokio::time::sleep(STREAM_LIVENESS_TICK) => {
                                let core_alive = self
                                    .core
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                                    .upgrade()
                                    .is_some();
                                let entry_live = self
                                    .ledger
                                    .get(&run_id.0)
                                    .is_some_and(|entry| !entry.quarantined);
                                if !core_alive || !entry_live {
                                    return;
                                }
                                continue;
                            }
                        };
                        match next {
                            None | Some(Err(_)) => break,
                            Some(Ok(item)) => {
                                let flow =
                                    self.process_item(&core, &run_id, &thread_id, item).await;
                                match flow {
                                    Flow::Continue => {}
                                    Flow::Reconcile => break,
                                    Flow::Stop => return,
                                }
                            }
                        }
                    }
                }
                Err(error) => log::warn!("subscribing {thread_id} failed: {error}"),
            }
            if self.reauth_required.load(Ordering::Relaxed) {
                return;
            }
            self.refresh_client().await;
            if self.reauth_required.load(Ordering::Relaxed) {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_RECONNECT_BACKOFF);
        }
    }

    fn position(&self, thread_id: &T3ThreadId, sequence: u64) -> SourcePosition {
        SourcePosition {
            backend_instance: self.backend_instance.clone(),
            thread_id: HarnessThreadId(thread_id.0.clone()),
            sequence,
        }
    }

    /// Processes one subscription item: identity checks, registry
    /// bookkeeping, runtime requests, event mapping and watermark-committed
    /// applies.
    async fn process_item(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        item: ThreadItem,
    ) -> Flow {
        match item {
            ThreadItem::Synchronized => Flow::Continue,
            ThreadItem::Snapshot {
                snapshot_sequence,
                projection,
                ..
            } => {
                self.process_snapshot(core, run_id, thread_id, snapshot_sequence, projection)
                    .await
            }
            ThreadItem::Event { sequence, event } => {
                self.process_event(core, run_id, thread_id, sequence, event)
                    .await
            }
        }
    }

    async fn process_event(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        sequence: u64,
        event: arca_t3::DomainEvent,
    ) -> Flow {
        // The stream is bound to one thread; an event naming another thread
        // means the backend identity cannot be trusted for this mapping.
        if event.thread_id.0 != thread_id.0 {
            log::error!(
                "event for thread {} arrived on the stream of thread {}; quarantining run {}",
                event.thread_id.0,
                thread_id.0,
                run_id.0
            );
            let _ = self.ledger.quarantine(&run_id.0);
            return Flow::Stop;
        }
        if event.event_type == "runtime-request.updated" {
            return self
                .handle_runtime_request(run_id, thread_id, &event.payload)
                .await;
        }
        if let Some(worktree) = events::worktree_from_value(&event.payload) {
            let _ = self.ledger.set_worktree(&run_id.0, worktree);
        }
        let _ = self.ledger.record_run_event(
            &run_id.0,
            events::t3_run_id(&event),
            events::t3_run_status(&event),
        );
        let position = self.position(thread_id, sequence);
        let (test_commands, project_root) = self
            .ledger
            .get(&run_id.0)
            .map(|entry| {
                let project = arca_harness_api::ProjectId(entry.project_id.clone());
                (
                    self.projects
                        .get(&project)
                        .map(|project| project.test_commands.clone())
                        .unwrap_or_default(),
                    entry.repo_root,
                )
            })
            .unwrap_or_default();
        let updates = events::map_event(&event, &test_commands, Some(&project_root));
        self.apply(core, run_id, position, updates).await
    }

    async fn process_snapshot(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        snapshot_sequence: u64,
        projection: Value,
    ) -> Flow {
        if let Some(worktree) = events::worktree_from_value(&projection) {
            let _ = self.ledger.set_worktree(&run_id.0, worktree);
        }
        let reconciliation = events::reconcile_snapshot(&projection);
        let _ = self.ledger.record_run_event(
            &run_id.0,
            reconciliation.run_id.clone(),
            reconciliation.run_status.clone(),
        );
        let position = self.position(thread_id, snapshot_sequence);
        let flow = self
            .apply(core, run_id, position, reconciliation.updates)
            .await;
        if flow != Flow::Continue {
            return flow;
        }
        for request in &reconciliation.pending_requests {
            let flow = self
                .handle_runtime_request(run_id, thread_id, request)
                .await;
            if flow != Flow::Continue {
                return flow;
            }
        }
        Flow::Continue
    }

    /// Applies mapped updates at one source position. A terminal update
    /// marks the ledger entry terminal only when its position was durably
    /// consumed; a storage failure stops the whole stream at the failing
    /// position so the replay re-derives instead of advancing past a loss.
    async fn apply(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: SourcePosition,
        updates: Vec<OrchestratorUpdate>,
    ) -> Flow {
        let mut terminal_consumed = false;
        for update in updates {
            let terminal = matches!(
                update,
                OrchestratorUpdate::Completed
                    | OrchestratorUpdate::Failed { .. }
                    | OrchestratorUpdate::Stopped
            );
            match self.apply_one(core, run_id, &position, update).await {
                ApplyOutcome::Consumed => {
                    if terminal {
                        terminal_consumed = true;
                    }
                }
                ApplyOutcome::Skipped => {}
                ApplyOutcome::Reconcile => return Flow::Reconcile,
            }
        }
        if terminal_consumed {
            let _ = self.ledger.mark_terminal(&run_id.0);
        }
        Flow::Continue
    }

    /// Applies one update. A transition error from `accepted`, or a source
    /// thread the core does not know yet, is the race against the dispatch
    /// commit and retries briefly; other invalid transitions are duplicates
    /// or post-terminal events and are skipped, which is safe because the
    /// watermark did not advance.
    async fn apply_one(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: &SourcePosition,
        update: OrchestratorUpdate,
    ) -> ApplyOutcome {
        for _ in 0..COMMIT_RACE_RETRIES {
            match core
                .apply_update(run_id, position.clone(), update.clone())
                .await
            {
                Ok(()) => return ApplyOutcome::Consumed,
                Err(HarnessError::InvalidTransition {
                    from: RunState::Accepted,
                    to: RunState::Running,
                }) => {
                    tokio::time::sleep(COMMIT_RACE_DELAY).await;
                }
                Err(HarnessError::Internal(message))
                    if message.contains("source thread does not match") =>
                {
                    tokio::time::sleep(COMMIT_RACE_DELAY).await;
                }
                Err(HarnessError::InvalidTransition { .. } | HarnessError::NotFound) => {
                    log::debug!(
                        "update for run {} at sequence {} did not apply and is skipped",
                        run_id.0,
                        position.sequence
                    );
                    return ApplyOutcome::Skipped;
                }
                Err(error) => {
                    log::warn!(
                        "applying update for run {} failed, the stream stops at this position: {error}",
                        run_id.0
                    );
                    return ApplyOutcome::Reconcile;
                }
            }
        }
        log::warn!(
            "run {} stayed unmapped while an update raced the dispatch commit; it replays",
            run_id.0
        );
        ApplyOutcome::Skipped
    }

    /// Answers one pending runtime request from the approval policy. The
    /// response intent is recorded durably before the send and confirmed
    /// after a receipt, so an unconfirmed answer replays on reconnect and
    /// T3 deduplicates it by command id. Requests without a live response
    /// capability are never answered; quarantined mappings are never
    /// answered; a ledger failure stops the stream at this position so the
    /// side effect is never passed over unrecorded.
    async fn handle_runtime_request(
        &self,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        payload: &Value,
    ) -> Flow {
        let Some(request) = policy::extract_runtime_request(payload) else {
            log::warn!(
                "runtime request payload on thread {} has no readable id or kind; it is not answered",
                thread_id.0
            );
            return Flow::Continue;
        };
        if request.capability != policy::Capability::Live {
            log::info!(
                "runtime request {} has no live response capability; it is not answered",
                request.request_id
            );
            return Flow::Continue;
        }
        let Some(entry) = self.ledger.get(&run_id.0) else {
            return Flow::Continue;
        };
        if entry.quarantined {
            log::warn!(
                "runtime request {} on quarantined run {} is not answered",
                request.request_id,
                run_id.0
            );
            return Flow::Continue;
        }
        if entry.response_recorded(&request.request_id) {
            // Confirmed answers are deduplicated; unconfirmed ones replay
            // with the flush after every reconnect.
            return Flow::Continue;
        }
        let test_commands = self
            .projects
            .get(&arca_harness_api::ProjectId(entry.project_id.clone()))
            .map(|project| project.test_commands.clone())
            .unwrap_or_default();
        let decision =
            policy::ApprovalPolicy::new(entry.worktree.clone(), test_commands).decide(&request);
        log::info!(
            "runtime request {} kind {:?} on run {}: {:?}",
            request.request_id,
            request.kind,
            run_id.0,
            decision
        );
        let decision_text = match decision {
            T3Decision::Accept => "accept",
            _ => "decline",
        };
        if self
            .ledger
            .record_response(&run_id.0, &request.request_id, decision_text)
            .is_err()
        {
            log::warn!(
                "the response intent for request {} could not be recorded durably; the stream stops here and replays",
                request.request_id
            );
            return Flow::Reconcile;
        }
        let respond = RuntimeRequestRespond {
            command_id: CommandId::new(format!("runtime-{}/{}", thread_id.0, request.request_id)),
            thread_id: thread_id.clone(),
            request_id: RuntimeRequestId::new(request.request_id.clone()),
            decision: Some(decision),
            feedback: None,
            answers: None,
            attachments_by_question_id: None,
        };
        match self
            .run_rpc(|client| {
                Box::pin(
                    client
                        .dispatch_command(DispatchCommand::RuntimeRequestRespond(respond.clone())),
                )
            })
            .await
        {
            Ok(_) => {
                if self
                    .ledger
                    .confirm_response(&run_id.0, &request.request_id)
                    .is_err()
                {
                    log::warn!(
                        "the receipt for request {} could not be confirmed durably; a replay may resend the same answer",
                        request.request_id
                    );
                }
                Flow::Continue
            }
            Err(error) => {
                log::warn!(
                    "answering runtime request {} failed; the durable intent replays on reconnect: {error}",
                    request.request_id
                );
                Flow::Continue
            }
        }
    }

    /// Resends unconfirmed response intents right after a (re)connection is
    /// established, before any new stream item is consumed.
    async fn flush_pending_responses(
        &self,
        _core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
    ) -> Flow {
        let pending = self.ledger.pending_responses(&run_id.0);
        for intent in pending {
            let decision = match intent.decision.as_str() {
                "accept" => T3Decision::Accept,
                _ => T3Decision::Decline,
            };
            log::info!(
                "replaying the unconfirmed response for request {} on run {}",
                intent.request_id,
                run_id.0
            );
            let respond = RuntimeRequestRespond {
                command_id: CommandId::new(format!(
                    "runtime-{}/{}",
                    thread_id.0, intent.request_id
                )),
                thread_id: thread_id.clone(),
                request_id: RuntimeRequestId::new(intent.request_id.clone()),
                decision: Some(decision),
                feedback: None,
                answers: None,
                attachments_by_question_id: None,
            };
            match self
                .run_rpc(|client| {
                    Box::pin(
                        client.dispatch_command(DispatchCommand::RuntimeRequestRespond(
                            respond.clone(),
                        )),
                    )
                })
                .await
            {
                Ok(_) => {
                    let _ = self.ledger.confirm_response(&run_id.0, &intent.request_id);
                }
                Err(error) => {
                    log::warn!(
                        "replaying the response for request {} failed; it stays pending: {error}",
                        intent.request_id
                    );
                    if self.reauth_required.load(Ordering::Relaxed) {
                        return Flow::Stop;
                    }
                }
            }
        }
        Flow::Continue
    }

    /// The T3 workspace strategy for one authorized project: a per-run
    /// worktree from the pinned base ref. There is no root fallback.
    fn workspace_strategy(
        project: &AuthorizedProject,
    ) -> Result<WorkspaceStrategy, OrchestratorError> {
        match project.base_ref.as_deref().filter(|base| !base.trim().is_empty()) {
            Some(base_ref) => Ok(WorkspaceStrategy::Worktree {
                base_ref: base_ref.to_owned(),
                branch: None,
                start_from_origin: None,
            }),
            None => Err(OrchestratorError::Rejected(
                "the authorized project pins no base ref; refusing to launch without a per-run worktree base"
                    .to_owned(),
            )),
        }
    }
}

#[async_trait]
impl OrchestratorPort for T3Orchestrator {
    /// Launches one T3 thread for the run with the run text as the first
    /// message, using `command_id` as T3's commandId: a retried dispatch is
    /// idempotent because a ledger entry for this backend returns the stored
    /// thread without a second launch. The runtime mode is pinned to
    /// approval-required; a run whose project pins no base ref is rejected
    /// before any T3 traffic; the receipt is only returned after the ledger
    /// durably recorded the mapping.
    async fn dispatch(
        &self,
        command_id: &str,
        execution: &ExecutionContext,
        run: &RunSummary,
        text: &str,
    ) -> Result<DispatchReceipt, OrchestratorError> {
        if let Some(entry) = self.ledger.get(&run.run_id.0) {
            if entry.quarantined || entry.backend_instance != self.backend_instance {
                return Err(OrchestratorError::Rejected(format!(
                    "run {} is quarantined: its thread mapping belongs to backend instance '{}', not '{}'",
                    run.run_id.0, entry.backend_instance, self.backend_instance
                )));
            }
            return Ok(DispatchReceipt {
                thread_id: HarnessThreadId(entry.thread_id),
            });
        }
        let project_id = &execution.project.id;
        let Some(entry) = self.projects.get(project_id) else {
            return Err(OrchestratorError::Rejected(format!(
                "project {} is not configured for the T3 adapter",
                project_id.0
            )));
        };
        if entry.runtime_mode != RuntimeMode::ApprovalRequired {
            return Err(OrchestratorError::Rejected(format!(
                "runtime mode {:?} is not supported; the adapter launches approval-required runs only",
                entry.runtime_mode
            )));
        }
        let strategy = Self::workspace_strategy(&execution.project)?;
        let launch = LaunchThreadInput {
            command_id: CommandId::new(command_id),
            project_id: entry.t3_project_id.clone(),
            title: run_title(text),
            model_selection: entry.model_selection.clone(),
            runtime_mode: RuntimeMode::ApprovalRequired,
            interaction_mode: ProviderInteractionMode::Default,
            workspace_strategy: strategy,
            initial_message: Some(LaunchInitialMessage {
                message_id: None,
                text: text.to_owned(),
                attachments: Vec::new(),
            }),
            thread_id: None,
            creation_source: Some(CreationSource::Server),
        };
        let result = self
            .run_rpc(|client| Box::pin(client.launch_thread(launch.clone())))
            .await?;
        let thread_id = result.thread_id;
        let mut worktree = events::worktree_from_value(&result.projection);
        if worktree.as_deref() == Some(execution.project.repo_path.as_path()) {
            log::warn!(
                "the launch of run {} names the repository root as its worktree; the approval policy stays unpinned until T3 names a distinct worktree",
                run.run_id.0
            );
            worktree = None;
        }
        self.ledger
            .insert(
                &run.run_id.0,
                FollowEntry {
                    thread_id: thread_id.0.clone(),
                    project_id: project_id.0.clone(),
                    backend_instance: self.backend_instance.clone(),
                    repo_root: execution.project.repo_path.clone(),
                    worktree,
                    runs: HashMap::new(),
                    terminal: false,
                    quarantined: false,
                    pending_responses: Vec::new(),
                },
            )
            .map_err(|error| {
                OrchestratorError::Unavailable(format!(
                    "the dispatch receipt is withheld because the ledger write failed: {error}"
                ))
            })?;
        self.spawn_follower(run.run_id.clone(), false);
        Ok(DispatchReceipt {
            thread_id: HarnessThreadId(thread_id.0),
        })
    }

    /// Dispatches a message queued after the active turn. The message id
    /// derives from the command id, so a retry carries the same id. The
    /// delivered follow-up always leaves a follower on its thread.
    async fn post_message(
        &self,
        command_id: &str,
        thread_id: &HarnessThreadId,
        text: &str,
    ) -> Result<(), OrchestratorError> {
        let Some((run_id, entry)) = self.ledger.by_thread(&thread_id.0) else {
            return Err(OrchestratorError::Rejected(format!(
                "thread {} is not mapped by this adapter",
                thread_id.0
            )));
        };
        if entry.quarantined || entry.backend_instance != self.backend_instance {
            return Err(OrchestratorError::Rejected(format!(
                "thread {} is quarantined; its messages must be reconciled by hand",
                thread_id.0
            )));
        }
        let dispatch = MessageDispatch {
            command_id: CommandId::new(command_id),
            thread_id: T3ThreadId::new(&thread_id.0),
            message_id: MessageId::new(format!("{command_id}-message")),
            text: text.to_owned(),
            attachments: Vec::new(),
            dispatch_mode: DispatchMode::QueueAfterActive,
            created_by: Actor::User,
            creation_source: CreationSource::Server,
        };
        self.run_rpc(|client| {
            Box::pin(client.dispatch_command(DispatchCommand::MessageDispatch(dispatch.clone())))
        })
        .await
        .map(|_| ())?;
        self.spawn_follower(HarnessRunId(run_id), true);
        Ok(())
    }

    /// Cancels exactly a queued T3 run or interrupts the active run with the
    /// queue held. Without a known stoppable run, or against a quarantined
    /// or unmapped thread, the stop fails typed so the core's stop intent
    /// stays pending instead of being consumed silently.
    async fn stop(
        &self,
        command_id: &str,
        thread_id: &HarnessThreadId,
    ) -> Result<StopReceipt, OrchestratorError> {
        let Some((_, entry)) = self.ledger.by_thread(&thread_id.0) else {
            return Err(OrchestratorError::Unavailable(format!(
                "thread {} is not mapped by this adapter; nothing is known to stop",
                thread_id.0
            )));
        };
        if entry.quarantined || entry.backend_instance != self.backend_instance {
            return Err(OrchestratorError::Rejected(format!(
                "thread {} is quarantined; its stop must be reconciled by hand",
                thread_id.0
            )));
        }
        let Some((t3_run_id, status)) = entry.stop_target() else {
            return Err(OrchestratorError::Unavailable(format!(
                "no stoppable T3 run is known on thread {}",
                thread_id.0
            )));
        };
        let command = if status == "queued" {
            DispatchCommand::QueuedRunCancel(QueuedRunCancel {
                command_id: CommandId::new(command_id),
                thread_id: T3ThreadId::new(&thread_id.0),
                run_id: T3RunId::new(&t3_run_id),
            })
        } else {
            DispatchCommand::RunInterrupt(RunInterrupt {
                command_id: CommandId::new(command_id),
                thread_id: T3ThreadId::new(&thread_id.0),
                run_id: T3RunId::new(&t3_run_id),
                reason: None,
                hold_queue: Some(true),
            })
        };
        self.run_rpc(|client| Box::pin(client.dispatch_command(command.clone())))
            .await
            .map(|_| StopReceipt)
    }

    /// Arca-level push and pull request approvals are executed by the
    /// harness executor, not by T3; nothing to forward. The command id is
    /// the stable operation id: re-delivered notifications log once here and
    /// deduplicate on the core side.
    async fn resolve_approval(
        &self,
        command_id: &str,
        approval: &ApprovalSummary,
    ) -> Result<(), OrchestratorError> {
        log::info!(
            "approval {} resolved at the harness (operation {command_id}); no T3 action",
            approval.approval_id.0
        );
        Ok(())
    }
}

fn orchestrator_error(error: T3Error) -> OrchestratorError {
    match error {
        T3Error::Rejected { summary, .. } => OrchestratorError::Rejected(summary),
        other => OrchestratorError::Unavailable(other.to_string()),
    }
}
