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
/// How long a delivered stop waits for in-flight run statuses before its
/// post-send target re-read.
const STOP_SETTLE_WINDOW: Duration = Duration::from_millis(500);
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
        if !matches!(base.path(), "/" | "") {
            return Err(T3AdapterError::Connection(
                "the T3 origin must be bare: no URL path".to_owned(),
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

    /// Whether the websocket credential was refused by the server (an
    /// authenticated expiry): follower loops have stopped and port calls
    /// fail typed until the host reauthenticates.
    pub fn reauth_required(&self) -> bool {
        self.reauth_required.load(Ordering::Relaxed)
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
            runner.follow_run(run_id.clone(), allow_terminal).await;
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
                if self.credential_refused(&error) {
                    if !self.reauth_required.swap(true, Ordering::Relaxed) {
                        log::error!("{TICKET_MESSAGE} (reconnect refused: {error})");
                    }
                } else {
                    log::warn!("T3 reconnect failed: {error}");
                }
            }
        }
    }

    /// An HTTP refusal on the upgrade is the server rejecting the
    /// credential; connection-level failures stay transient.
    fn credential_refused(&self, error: &T3Error) -> bool {
        let rendered = error.to_string();
        let refused = ["401", "403", "unauthorized", "forbidden"]
            .iter()
            .any(|marker| rendered.to_ascii_lowercase().contains(marker));
        refused && matches!(self.auth, T3Auth::WsTicket(_))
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

    /// Follows one run's thread until the mapping is quarantined or
    /// terminal, the core dies, or the credential is refused. The loop holds
    /// only a `Weak` to the core across stream waits, so an owner dropping
    /// the core always ends the follower; each item upgrades briefly.
    async fn follow_run(self: Arc<Self>, run_id: HarnessRunId, allow_terminal: bool) {
        let mut backoff = INITIAL_RECONNECT_BACKOFF;
        loop {
            let core_weak = self
                .core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let Some(entry) = self.ledger.get(&run_id.0) else {
                return;
            };
            if entry.quarantined || (entry.terminal && !allow_terminal) {
                return;
            }
            let thread_id = T3ThreadId::new(entry.thread_id.clone());
            let Some(after) = self.watermark_of(&core_weak, &run_id).await else {
                return;
            };
            match self
                .current_client()
                .await
                .subscribe_thread(thread_id.clone(), after, true)
                .await
            {
                Ok(mut stream) => {
                    backoff = INITIAL_RECONNECT_BACKOFF;
                    // Responses replay only after the stream's authoritative
                    // state (snapshot or synchronized marker) was consumed.
                    let mut reconciled = false;
                    let mut live_requests: HashMap<String, Option<String>> = HashMap::new();
                    loop {
                        let next = tokio::select! {
                            item = stream.next() => item,
                            _ = tokio::time::sleep(STREAM_LIVENESS_TICK) => {
                                let core_alive = core_weak.upgrade().is_some();
                                let entry = self.ledger.get(&run_id.0);
                                let entry_live = entry.is_some_and(|entry| {
                                    !entry.quarantined && (!entry.terminal || allow_terminal)
                                });
                                if !core_alive || !entry_live {
                                    return;
                                }
                                if reconciled {
                                    let flow = self
                                        .flush_pending_responses(&run_id, &thread_id, &live_requests)
                                        .await;
                                    if flow == Flow::Stop {
                                        return;
                                    }
                                }
                                continue;
                            }
                        };
                        match next {
                            None | Some(Err(_)) => break,
                            Some(Ok(item)) => {
                                let Some(core) = core_weak.upgrade() else {
                                    return;
                                };
                                let flow = self
                                    .process_item(
                                        &core,
                                        &run_id,
                                        &thread_id,
                                        item,
                                        &mut reconciled,
                                        &mut live_requests,
                                    )
                                    .await;
                                drop(core);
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

    /// The exclusive resume cursor for the run, or `None` when the core is
    /// gone: the follower never falls back to an unpositioned subscription
    /// over a missing core.
    async fn watermark_of(
        &self,
        core: &Weak<HarnessCore>,
        run_id: &HarnessRunId,
    ) -> Option<Option<u64>> {
        let core = core.upgrade()?;
        let watermark = core
            .source_watermark(run_id)
            .await
            .ok()
            .flatten()
            .filter(|position| position.backend_instance == self.backend_instance)
            .map(|position| position.sequence);
        Some(watermark)
    }

    fn position(&self, thread_id: &T3ThreadId, sequence: u64) -> SourcePosition {
        SourcePosition {
            backend_instance: self.backend_instance.clone(),
            thread_id: HarnessThreadId(thread_id.0.clone()),
            sequence,
        }
    }

    /// Accepts a learned worktree path: the repository root itself is never
    /// a worktree, so an unpinned sandbox cannot be re-established through a
    /// later snapshot or thread event. Returns whether it persisted.
    async fn accept_worktree(&self, run_id: &str, worktree: PathBuf) -> Result<(), ()> {
        let repo_root = self.ledger.get(run_id).map(|entry| entry.repo_root);
        if repo_root.as_deref() == Some(worktree.as_path()) {
            log::warn!(
                "run {}: a thread event names the repository root as its worktree; the sandbox stays unpinned",
                run_id
            );
            return Ok(());
        }
        self.ledger.set_worktree(run_id, worktree).map_err(|error| {
            log::warn!(
                "the worktree for run {} could not be recorded durably: {error}",
                run_id
            );
        })
    }

    fn test_commands_for(&self, run_id: &HarnessRunId) -> Vec<String> {
        self.ledger
            .get(&run_id.0)
            .map(|entry| {
                let project = arca_harness_api::ProjectId(entry.project_id.clone());
                self.projects
                    .get(&project)
                    .map(|project| project.test_commands.clone())
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    }

    /// Processes one subscription item: identity checks, registry
    /// bookkeeping, runtime requests, event mapping and watermark-committed
    /// applies. Snapshot and synchronized items establish the authoritative
    /// live-request set that response replays are validated against.
    async fn process_item(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        item: ThreadItem,
        reconciled: &mut bool,
        live_requests: &mut HashMap<String, Option<String>>,
    ) -> Flow {
        match item {
            ThreadItem::Synchronized => {
                *reconciled = true;
                self.flush_pending_responses(run_id, thread_id, live_requests)
                    .await
            }
            ThreadItem::Snapshot {
                snapshot_sequence,
                projection,
                ..
            } => {
                let flow = self
                    .process_snapshot(
                        core,
                        run_id,
                        thread_id,
                        snapshot_sequence,
                        projection,
                        reconciled,
                        live_requests,
                    )
                    .await;
                if flow != Flow::Continue {
                    return flow;
                }
                // The snapshot replaced the authoritative state: replay
                // responses against it now.
                self.flush_pending_responses(run_id, thread_id, live_requests)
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
        if let Some(worktree) = events::worktree_from_value(&event.payload)
            && (self.accept_worktree(&run_id.0, worktree).await).is_err()
        {
            return Flow::Reconcile;
        }
        let t3_run_id = events::t3_run_id(&event);
        let t3_run_status = events::t3_run_status(&event);
        if self
            .ledger
            .record_run_event(&run_id.0, t3_run_id, t3_run_status)
            .is_err()
        {
            log::warn!(
                "the run status for run {} could not be recorded durably; the stream stops here",
                run_id.0
            );
            return Flow::Reconcile;
        }
        let position = self.position(thread_id, sequence);
        let test_commands = self.test_commands_for(run_id);
        let worktree = self.ledger.get(&run_id.0).and_then(|entry| entry.worktree);
        let updates = events::map_event(&event, &test_commands, worktree.as_deref());
        self.apply(core, run_id, position, updates).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn process_snapshot(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        snapshot_sequence: u64,
        projection: Value,
        reconciled: &mut bool,
        live_requests: &mut HashMap<String, Option<String>>,
    ) -> Flow {
        let reconciliation = events::reconcile_snapshot(&projection);
        // The snapshot must name the thread and project this mapping was
        // launched for, or its content is untrusted.
        if let Some(wire_thread) = &reconciliation.thread_id
            && wire_thread != &thread_id.0
        {
            log::error!(
                "a snapshot for thread {wire_thread} arrived on the stream of thread {}; quarantining run {}",
                wire_thread,
                run_id.0
            );
            let _ = self.ledger.quarantine(&run_id.0);
            return Flow::Stop;
        }
        let expected_project = self
            .ledger
            .get(&run_id.0)
            .map(|entry| {
                let project = arca_harness_api::ProjectId(entry.project_id.clone());
                self.projects
                    .get(&project)
                    .map(|project| project.t3_project_id.0.clone())
            })
            .unwrap_or_default();
        if let Some(wire_project) = &reconciliation.project_id
            && expected_project.as_deref() != Some(wire_project.as_str())
        {
            log::error!(
                "a snapshot for project {wire_project} arrived on run {} of project {:?}; quarantining",
                run_id.0,
                expected_project
            );
            let _ = self.ledger.quarantine(&run_id.0);
            return Flow::Stop;
        }
        if let Some(worktree) = events::worktree_from_value(&projection)
            && (self.accept_worktree(&run_id.0, worktree).await).is_err()
        {
            return Flow::Reconcile;
        }
        // The authoritative per-run status set, before anything applies.
        if self
            .ledger
            .record_run_statuses(&run_id.0, reconciliation.runs.clone())
            .is_err()
        {
            log::warn!(
                "the snapshot run set for run {} could not be recorded durably; the stream stops here",
                run_id.0
            );
            return Flow::Reconcile;
        }
        // Response intents for the snapshot's pending requests are recorded
        // BEFORE the snapshot position commits, so a crash between the two
        // replays the request instead of stranding an unanswered one.
        for request in &reconciliation.pending_requests {
            let flow = self.stage_request_intent(run_id, thread_id, request);
            if flow != Flow::Continue {
                return flow;
            }
        }
        *reconciled = true;
        for (request_id, session) in reconciliation
            .pending_requests
            .iter()
            .filter_map(|payload| {
                let id = payload.get("id").and_then(Value::as_str)?;
                let session = payload
                    .get("responseCapability")
                    .and_then(|capability| capability.get("providerSessionId"))
                    .and_then(Value::as_str);
                Some((id.to_owned(), session.map(str::to_owned)))
            })
        {
            live_requests.insert(request_id, session);
        }
        let position = self.position(thread_id, snapshot_sequence);
        self.apply(core, run_id, position, reconciliation.updates)
            .await
    }

    /// Applies mapped updates at one source position. A terminal update
    /// marks the mapping finished only when the core's watermark advanced
    /// over the position, which is the proof the terminal transition
    /// committed; a terminal update that did not advance flags the mapping
    /// for reconciliation. A storage failure stops the stream at the failing
    /// position so the replay re-derives instead of advancing past a loss.
    async fn apply(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: SourcePosition,
        updates: Vec<OrchestratorUpdate>,
    ) -> Flow {
        for update in updates {
            let terminal = matches!(
                update,
                OrchestratorUpdate::Completed
                    | OrchestratorUpdate::Failed { .. }
                    | OrchestratorUpdate::Stopped
            );
            let before = core.source_watermark(run_id).await.ok().flatten();
            let outcome = self.apply_one(core, run_id, &position, update).await;
            let after = core.source_watermark(run_id).await.ok().flatten();
            let advanced = match (before.as_ref(), after.as_ref()) {
                (Some(before), Some(after)) => after.sequence > before.sequence,
                (None, Some(_)) => true,
                _ => false,
            };
            match outcome {
                ApplyOutcome::Consumed if terminal && advanced => {
                    // The watermark moved over this position: the terminal
                    // transition committed durably.
                    let _ = self.ledger.mark_terminal(&run_id.0);
                }
                ApplyOutcome::Consumed if terminal => {
                    // The core returned Ok without consuming the position
                    // (a duplicate at the same sequence): no terminal proof.
                    let _ = self.ledger.mark_needs_reconciliation(&run_id.0);
                    log::warn!(
                        "terminal evidence for run {} at sequence {} did not advance the core; the mapping needs reconciliation",
                        run_id.0,
                        position.sequence
                    );
                }
                ApplyOutcome::Consumed => {}
                ApplyOutcome::Skipped => {
                    if terminal {
                        let _ = self.ledger.mark_needs_reconciliation(&run_id.0);
                        log::warn!(
                            "terminal evidence for run {} at sequence {} could not be applied to the core; the mapping needs reconciliation",
                            run_id.0,
                            position.sequence
                        );
                    }
                }
                ApplyOutcome::Reconcile => return Flow::Reconcile,
            }
        }
        Flow::Continue
    }

    /// Applies one update. A transition error from `accepted`, or a source
    /// thread the core does not know yet, is the race against the dispatch
    /// commit and retries briefly; once the retries run out the outcome is
    /// reconcile, never a silent skip past a lost update. Benign invalid
    /// transitions (duplicates, post-terminal events, unmapped runs) skip
    /// without advancing the watermark.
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
            "run {} stayed unmapped while an update raced the dispatch commit; the stream stops here and replays",
            run_id.0
        );
        ApplyOutcome::Reconcile
    }

    /// Answers one pending runtime request. The pinned payloads carry no
    /// verifiable grant details, so every decision declines; the response
    /// intent is recorded durably before the send and only a request that is
    /// still `pending` is answered. The send runs off-task so a full replay
    /// backlog cannot stall the stream; a receipt settles the intent.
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
        if request.status != "pending" {
            // The request settled on the source: retire any intent we still
            // hold instead of answering a resolved request again.
            let _ = self.ledger.settle_response(&run_id.0, &request.request_id);
            return Flow::Continue;
        }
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
            return Flow::Continue;
        }
        let decision =
            policy::ApprovalPolicy::new(entry.worktree.clone(), self.test_commands_for(run_id))
                .decide(&request);
        let decision_text = match decision {
            T3Decision::Accept => "accept",
            _ => "decline",
        };
        log::info!(
            "runtime request {} kind {:?} on run {}: {:?}",
            request.request_id,
            request.kind,
            run_id.0,
            decision
        );
        let intent = crate::ledger::PendingResponse {
            request_id: request.request_id.clone(),
            decision: decision_text.to_owned(),
            session: request.session.clone(),
            settled: false,
        };
        if self.ledger.record_response(&run_id.0, intent).is_err() {
            log::warn!(
                "the response intent for request {} could not be recorded durably; the stream stops here and replays",
                request.request_id
            );
            return Flow::Reconcile;
        }
        self.send_response(run_id, thread_id, &request.request_id, decision);
        Flow::Continue
    }

    /// Sends one recorded intent off-task and settles it on a receipt.
    fn send_response(
        &self,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        request_id: &str,
        decision: T3Decision,
    ) {
        let respond = RuntimeRequestRespond {
            command_id: CommandId::new(format!("runtime-{}/{}", thread_id.0, request_id)),
            thread_id: thread_id.clone(),
            request_id: RuntimeRequestId::new(request_id.to_owned()),
            decision: Some(decision),
            feedback: None,
            answers: None,
            attachments_by_question_id: None,
        };
        let adapter = match self
            .self_ref
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .upgrade()
        {
            Some(adapter) => adapter,
            None => return,
        };
        let run_id = run_id.clone();
        let request_id = request_id.to_owned();
        tokio::spawn(async move {
            match adapter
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
                    if adapter
                        .ledger
                        .settle_response(&run_id.0, &request_id)
                        .is_err()
                    {
                        log::warn!(
                            "the receipt for request {} could not be settled durably",
                            request_id
                        );
                    }
                }
                Err(error) => {
                    log::warn!(
                        "answering runtime request {} failed; the durable intent replays after reconciliation: {error}",
                        request_id
                    );
                }
            }
        });
    }

    /// Replays unsettled response intents once the authoritative state was
    /// consumed: only intents whose request is still live with the same
    /// session are re-sent; the rest settle without a send because the
    /// source already resolved them.
    async fn flush_pending_responses(
        &self,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        live_requests: &HashMap<String, Option<String>>,
    ) -> Flow {
        let pending = self.ledger.pending_responses(&run_id.0);
        for intent in pending {
            if intent.settled {
                continue;
            }
            let live_session = live_requests.get(&intent.request_id);
            match live_session {
                Some(session) if session == &intent.session => {}
                _ => {
                    log::info!(
                        "response intent for request {} settles without a send: the request is no longer live",
                        intent.request_id
                    );
                    let _ = self.ledger.settle_response(&run_id.0, &intent.request_id);
                    continue;
                }
            }
            let decision = match intent.decision.as_str() {
                "accept" => T3Decision::Accept,
                _ => T3Decision::Decline,
            };
            log::info!(
                "replaying the unconfirmed response for request {} on run {}",
                intent.request_id,
                run_id.0
            );
            self.send_response(run_id, thread_id, &intent.request_id, decision);
        }
        Flow::Continue
    }

    fn stage_request_intent(
        &self,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        request: &Value,
    ) -> Flow {
        let Some(info) = policy::extract_runtime_request(request) else {
            return Flow::Continue;
        };
        if info.capability != policy::Capability::Live || info.status != "pending" {
            return Flow::Continue;
        }
        let decision_text = "decline";
        let intent = crate::ledger::PendingResponse {
            request_id: info.request_id.clone(),
            decision: decision_text.to_owned(),
            session: info.session.clone(),
            settled: false,
        };
        if self.ledger.record_response(&run_id.0, intent).is_err() {
            log::warn!(
                "the response intent for snapshot request {} could not be recorded durably; the stream stops here and replays",
                info.request_id
            );
            return Flow::Reconcile;
        }
        // The actual send happens against the authoritative state after the
        // snapshot applied; stage_request_intent only makes it durable.
        let decision = T3Decision::Decline;
        self.send_response(run_id, thread_id, &info.request_id, decision);
        Flow::Continue
    }

    /// The T3 workspace strategy: a per-run worktree from a pinned commit
    /// SHA. There is no root fallback and no branch names: a base ref that
    /// is not a full lowercase hex SHA-1 or SHA-256 digest is refused, so a
    /// moving ref can never silently become the run's base.
    fn workspace_strategy(
        project: &AuthorizedProject,
    ) -> Result<WorkspaceStrategy, OrchestratorError> {
        let base_ref = project.base_ref.as_deref().unwrap_or_default();
        let hex = base_ref.len() == 40 || base_ref.len() == 64;
        let hex = hex
            && base_ref
                .chars()
                .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase());
        if !hex {
            return Err(OrchestratorError::Rejected(format!(
                "the authorized project pins base ref {:?}, which is not a full pinned commit SHA; refusing to launch",
                project.base_ref
            )));
        }
        Ok(WorkspaceStrategy::Worktree {
            base_ref: base_ref.to_owned(),
            branch: None,
            start_from_origin: None,
        })
    }

    /// The ledger entry of a run, for observability and tests.
    pub fn run_entry(&self, run_id: &str) -> Option<crate::ledger::FollowEntry> {
        self.ledger.get(run_id)
    }
}

#[async_trait]
impl OrchestratorPort for T3Orchestrator {
    /// Launches one T3 thread for the run with the run text as the first
    /// message, using `command_id` as T3's commandId. The backend binding is
    /// staged in the ledger BEFORE the RPC: a lost receipt leaves a staged
    /// entry that resumes the launch with the same command id instead of
    /// re-launching against a different backend, and the receipt is only
    /// returned after the launch result was durably published and its
    /// identity validated. The runtime mode is pinned to approval-required
    /// and the base ref must be a full pinned commit SHA.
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
            if !entry.launching {
                return Ok(DispatchReceipt {
                    thread_id: HarnessThreadId(entry.thread_id),
                });
            }
            // A staged launch whose result was lost: resume the same launch.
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
        if self.ledger.get(&run.run_id.0).is_none() {
            let staged = FollowEntry {
                thread_id: String::new(),
                project_id: project_id.0.clone(),
                backend_instance: self.backend_instance.clone(),
                repo_root: execution.project.repo_path.clone(),
                worktree: None,
                runs: Vec::new(),
                terminal: false,
                quarantined: false,
                launching: true,
                needs_reconciliation: false,
                pending_responses: Vec::new(),
            };
            self.ledger.stage_launch(&run.run_id.0, staged).map_err(|error| {
                OrchestratorError::Unavailable(format!(
                    "the launch is withheld because the backend binding did not persist: {error}"
                ))
            })?;
        }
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
        // The launch result must belong to the project this mapping is for.
        let launched_project = result
            .projection
            .get("thread")
            .and_then(|thread| thread.get("projectId"))
            .and_then(Value::as_str);
        if let Some(launched_project) = launched_project
            && launched_project != entry.t3_project_id.0.as_str()
        {
            let _ = self.ledger.quarantine(&run.run_id.0);
            return Err(OrchestratorError::Rejected(format!(
                "the launch of run {} returned project {launched_project} instead of {}; the mapping is quarantined",
                run.run_id.0, entry.t3_project_id.0
            )));
        }
        let mut worktree = events::worktree_from_value(&result.projection);
        if worktree.as_deref() == Some(execution.project.repo_path.as_path()) {
            log::warn!(
                "the launch of run {} names the repository root as its worktree; the sandbox stays unpinned until T3 names a distinct worktree",
                run.run_id.0
            );
            worktree = None;
        }
        if self
            .ledger
            .complete_launch(&run.run_id.0, &thread_id.0, worktree)
            .is_err()
        {
            return Err(OrchestratorError::Unavailable(
                "the dispatch receipt is withheld because the launch result did not persist"
                    .to_owned(),
            ));
        }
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
    /// queue held. The target is re-read immediately before the command, and
    /// after the command is accepted the target is re-read again: if the
    /// stoppable run changed while the command was in flight, the stop fails
    /// typed so the core's intent stays pending for a fresh stop instead of
    /// being consumed against a stale run.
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
            eprintln!("stop probe: no target; runs {:?}", entry.runs);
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
            .map(|_| StopReceipt)?;
        // Give the thread stream a short window to apply statuses that were
        // in flight while the stop was delivered, then re-read: a changed
        // target means the command may have hit a superseded run, and the
        // intent stays pending for a fresh stop instead of being consumed.
        tokio::time::sleep(STOP_SETTLE_WINDOW).await;
        let target_after = self
            .ledger
            .by_thread(&thread_id.0)
            .and_then(|(_, entry)| entry.stop_target());
        eprintln!("stop probe: sent {t3_run_id}; re-read {target_after:?}");
        match target_after {
            Some((current, _)) if current == t3_run_id => Ok(StopReceipt),
            _ => Err(OrchestratorError::Unavailable(format!(
                "the stoppable run on thread {} changed while the stop was in flight; the intent stays pending",
                thread_id.0
            ))),
        }
    }

    /// Arca-level push and pull request approvals are executed by the
    /// harness executor, not by T3; nothing to forward. The command id is
    /// the stable operation id for deduplicating the notification.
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
