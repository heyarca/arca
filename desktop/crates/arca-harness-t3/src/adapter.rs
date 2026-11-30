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
use arca_harness::orchestrator::OrchestratorSnapshot;
use arca_harness::orchestrator::OrchestratorSnapshotState;
use arca_harness::orchestrator::OrchestratorUpdate;
use arca_harness::orchestrator::SourcePosition;
use arca_harness::orchestrator::StopReceipt;
use arca_harness::policy::AuthorizedProject;
use arca_harness_api::ApprovalSummary;
use arca_harness_api::HarnessError;
use arca_harness_api::HarnessService;
use arca_harness_api::RunId as HarnessRunId;
use arca_harness_api::RunState;
use arca_harness_api::RunSummary;
use arca_harness_api::ThreadId as HarnessThreadId;
use arca_harness_api::UserId;
use arca_t3::Actor;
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
use crate::policy::DecisionWire;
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

/// What the stored watermark says about following this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watermark {
    Value(Option<u64>),
    Retry,
    Foreign,
    Gone,
}

/// What one apply attempt did with its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApplyOutcome {
    /// The position is durably recorded at or behind the core watermark.
    Consumed,
    /// The core refused the update and committed a reconciliation hold at
    /// it: the position is consumed and the obligation stays.
    Held,
    /// The update was legitimately skipped (benign transition, missing run);
    /// the position stays behind the watermark and replays.
    Skipped,
    /// A storage failure: stop consuming; the position replays.
    Reconcile,
}

/// The handle of an armed settlement park: `parked` resolves once the
/// response worker reached the gate (after its RPC acknowledgement, before
/// the durable write), `release` lets the write proceed.
pub struct SettlementGate {
    parked_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<()>>>,
    release_tx: tokio::sync::mpsc::Sender<()>,
}

impl SettlementGate {
    /// Resolves when the parked worker reached the gate. Bounded by the
    /// worker gate's own failsafe.
    pub async fn parked(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(35), async {
            self.parked_rx.lock().await.recv().await
        })
        .await;
    }

    /// Lets the parked settlement write. Dropping the handle releases it
    /// too.
    pub fn release(self) {
        let _ = self.release_tx.try_send(());
    }
}

struct SettlementGateState {
    parked_tx: tokio::sync::mpsc::Sender<()>,
    release_rx: tokio::sync::mpsc::Receiver<()>,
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
    /// Request ids with an outstanding spawned send; one worker per intent.
    in_flight_responses: Mutex<std::collections::HashSet<String>>,
    /// Spawned response workers still running, including their final ledger
    /// write: a clean shutdown waits for them, so no writer survives the
    /// wait against the registry.
    response_tasks: Mutex<u64>,
    /// Set at the end of `connect`; lets `&self` methods spawn followers
    /// that own an `Arc` handle.
    self_ref: Mutex<Weak<T3Orchestrator>>,
    /// Test hook slot: the armed settlement park, if any.
    settlement_gate: Mutex<Option<SettlementGateState>>,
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
            in_flight_responses: Mutex::new(std::collections::HashSet::new()),
            response_tasks: Mutex::new(0),
            self_ref: Mutex::new(Weak::new()),
            settlement_gate: Mutex::new(None),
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
        // Runs with outstanding follow-ups keep their observer even though
        // they are terminal. The scan is instance-scoped: a foreign mapping
        // is never a resume target.
        for run_id in self
            .ledger
            .with_outstanding_followups(&self.backend_instance)
        {
            self.spawn_follower(HarnessRunId(run_id), true);
        }
    }

    /// Waits until no follower task is running. Used at host shutdown and by
    /// tests that hand a state directory to a fresh adapter. Returns false
    /// when followers were still running after five seconds.
    /// A bounded three-second variant for tests and quick shutdown checks.
    pub async fn wait_idle_fast(&self) -> bool {
        for _ in 0..60 {
            if self
                .followers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty()
                && self.response_tasks_running() == 0
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    pub async fn wait_idle(&self) -> bool {
        for _ in 0..100 {
            if self
                .followers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty()
                && self.response_tasks_running() == 0
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    /// Response workers still running, counted from spawn until their last
    /// ledger write finished.
    fn response_tasks_running(&self) -> u64 {
        *self
            .response_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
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
        // Every resume path re-checks the launching instance: a mapping
        // another instance owns is quarantined, never followed.
        if entry.backend_instance != adapter.backend_instance {
            log::error!(
                "run {} was launched by backend instance {} while {} is pinned; refusing to follow",
                run_id.0,
                entry.backend_instance,
                adapter.backend_instance
            );
            let _ = adapter.ledger.quarantine(&run_id.0);
            return;
        }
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

    /// Only a dead or failed connection is a transport failure. Decode,
    /// protocol and server rejections arrive ON a healthy connection and
    /// must never replace the shared client.
    fn transport_failure(error: &T3Error) -> bool {
        matches!(error, T3Error::Closed(_) | T3Error::Connection(_))
    }

    /// An HTTP 401 or 403 on the upgrade is the server rejecting the
    /// credential; every other refusal (a version mismatch renders as 426,
    /// for example) and every connection-level failure stays transient.
    /// The status is the typed handshake status exposed by arca-t3, never
    /// error text.
    fn credential_refused(&self, error: &T3Error) -> bool {
        Self::auth_refusal(&self.auth, error)
    }

    /// The classifier behind `credential_refused`: only a non-renewable
    /// websocket ticket treats an upgrade refusal as fatal, and only a
    /// typed 401 or 403 status classifies as one.
    fn auth_refusal(auth: &T3Auth, error: &T3Error) -> bool {
        if !matches!(auth, T3Auth::WsTicket(_)) {
            return false;
        }
        matches!(error, T3Error::UpgradeRefused { status: 401 | 403 })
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
        let outcome = step(&client).await;
        match outcome {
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
    async fn follow_run(self: Arc<Self>, run_id: HarnessRunId) {
        let mut backoff = INITIAL_RECONNECT_BACKOFF;
        loop {
            let core_weak = self
                .core
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            let entry = self.ledger.get(&run_id.0);
            let Some(entry) = entry else {
                return;
            };
            if entry.quarantined || (entry.terminal && entry.outstanding_followups.is_empty()) {
                return;
            }
            let thread_id = T3ThreadId::new(entry.thread_id.clone());
            let after = match self.watermark_of(&core_weak, &run_id).await {
                Watermark::Value(sequence) => sequence,
                Watermark::Retry => {
                    // No subscribe without a position, and the connection
                    // stays: a watermark read error is a storage problem,
                    // never a transport failure, so the client is kept.
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(MAX_RECONNECT_BACKOFF);
                    continue;
                }
                Watermark::Foreign | Watermark::Gone => return,
            };
            // Reconcile the ledger against the committed core result before
            // subscribing: bindings and retirements the core already
            // resolved are mirrored from its turn records, even when the
            // original event never replays.
            if let Some(core) = core_weak.upgrade() {
                self.derive_committed(&core, &run_id, None).await;
            }
            let mut transport_failed = false;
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
                    // Only a full snapshot makes the live set authoritative:
                    // a delta replay mentioning B says nothing about A.
                    let mut live_authoritative = false;
                    loop {
                        let next = tokio::select! {
                            item = stream.next() => item,
                            _ = tokio::time::sleep(STREAM_LIVENESS_TICK) => {
                                let core_alive = core_weak.upgrade().is_some();
                                let entry = self.ledger.get(&run_id.0);
                                let entry_live = entry.is_some_and(|entry| {
                                    !entry.quarantined
                                        && (!entry.terminal || !entry.outstanding_followups.is_empty())
                                });
                                if !core_alive || !entry_live {
                                    return;
                                }
                                if reconciled {
                                    let flow = self
                                        .flush_pending_responses(
                                            &run_id,
                                            &thread_id,
                                            &live_requests,
                                            live_authoritative,
                                        )
                                        .await;
                                    if flow == Flow::Stop {
                                        return;
                                    }
                                }
                                continue;
                            }
                        };
                        match next {
                            None => {
                                break;
                            }
                            Some(Err(error)) => {
                                transport_failed = Self::transport_failure(&error);
                                break;
                            }
                            Some(Ok(item)) => {
                                let Some(core) = core_weak.upgrade() else {
                                    return;
                                };
                                let entry_now = self.ledger.get(&run_id.0);
                                let flow = self
                                    .process_item(
                                        &core,
                                        &run_id,
                                        &thread_id,
                                        item,
                                        &mut reconciled,
                                        &mut live_requests,
                                        &mut live_authoritative,
                                        entry_now,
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
                Err(error) => {
                    transport_failed = matches!(error, T3Error::Closed(_) | T3Error::Connection(_));
                    log::warn!("subscribing {thread_id} failed: {error}");
                }
            }
            if self.reauth_required.load(Ordering::Relaxed) {
                return;
            }
            if transport_failed {
                self.refresh_client().await;
            }
            if self.reauth_required.load(Ordering::Relaxed) {
                return;
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_RECONNECT_BACKOFF);
        }
    }

    /// The resume cursor state for the run: `Gone` when the core is dead,
    /// `Foreign` when the stored watermark belongs to another backend
    /// instance (quarantine), `Retry` when the watermark read failed (never
    /// subscribe without a position over a read failure), `Value` with the
    /// exclusive cursor otherwise.
    async fn watermark_of(&self, core: &Weak<HarnessCore>, run_id: &HarnessRunId) -> Watermark {
        let Some(core) = core.upgrade() else {
            return Watermark::Gone;
        };
        match core.source_watermark(run_id).await {
            Err(error) => {
                log::warn!(
                    "the watermark for run {} could not be read; retrying without a subscription: {error}",
                    run_id.0
                );
                Watermark::Retry
            }
            Ok(Some(position)) if position.backend_instance != self.backend_instance => {
                log::error!(
                    "run {} carries a watermark from backend instance {} while {} is pinned; quarantining",
                    run_id.0,
                    position.backend_instance,
                    self.backend_instance
                );
                let _ = self.ledger.quarantine(&run_id.0);
                Watermark::Foreign
            }
            Ok(watermark) => Watermark::Value(watermark.map(|position| position.sequence)),
        }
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

    /// Processes one subscription item: identity checks, registry
    /// bookkeeping, runtime requests, event mapping and watermark-committed
    /// applies. Snapshot and synchronized items establish the authoritative
    /// live-request set that response replays are validated against.
    #[allow(clippy::too_many_arguments)]
    async fn process_item(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        item: ThreadItem,
        reconciled: &mut bool,
        live_requests: &mut HashMap<String, Option<String>>,
        live_authoritative: &mut bool,
        entry: Option<crate::ledger::FollowEntry>,
    ) -> Flow {
        match item {
            ThreadItem::Synchronized => {
                *reconciled = true;
                self.flush_pending_responses(run_id, thread_id, live_requests, *live_authoritative)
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
                        live_authoritative,
                    )
                    .await;
                if flow != Flow::Continue {
                    return flow;
                }
                // The snapshot replaced the authoritative state: replay
                // responses against it now.
                self.flush_pending_responses(run_id, thread_id, live_requests, *live_authoritative)
                    .await
            }
            ThreadItem::Event { sequence, event } => {
                self.process_event(
                    core,
                    run_id,
                    thread_id,
                    sequence,
                    event,
                    live_requests,
                    live_authoritative,
                    entry,
                )
                .await
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn process_event(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        sequence: u64,
        event: arca_t3::DomainEvent,
        live_requests: &mut HashMap<String, Option<String>>,
        live_authoritative: &mut bool,
        entry: Option<crate::ledger::FollowEntry>,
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
            *live_authoritative = false;
            let flow = self
                .handle_runtime_request(run_id, thread_id, &event.payload, live_requests)
                .await;
            return flow;
        }
        // A run event whose header and payload disagree names two runs at
        // one position: the backend identity cannot be trusted further.
        if !events::run_ids_consistent(&event) {
            log::error!(
                "run event {} on thread {} names header run {:?} and payload run {:?}; quarantining run {}",
                event.id.0,
                thread_id.0,
                event.run_id,
                event.payload.get("id").and_then(Value::as_str),
                run_id.0
            );
            if let Err(error) = self.ledger.quarantine(&run_id.0) {
                log::error!(
                    "the quarantine for run {} could not be persisted: {error}",
                    run_id.0
                );
            }
            return Flow::Stop;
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
            .record_run_event(&run_id.0, t3_run_id.clone(), t3_run_status.clone())
            .is_err()
        {
            log::warn!(
                "the run status for run {} could not be recorded durably; the stream stops here",
                run_id.0
            );
            return Flow::Reconcile;
        }
        // A live run.updated with status rolled_back lands the same durable
        // reconciliation hold as a rolled-back snapshot, at its own source
        // position: the core walks to NeedsReconciliation and consumes the
        // position, so later positions are never applied past an unowned
        // rollback.
        if t3_run_status.as_deref() == Some("rolled_back") {
            let position = self.position(thread_id, sequence);
            let rollback = OrchestratorSnapshot {
                state: OrchestratorSnapshotState::RolledBack,
                backend_turn_id: None,
                agent_message: None,
                diff: None,
                test_result: None,
                failure: None,
            };
            return match core.apply_snapshot(run_id, position, rollback).await {
                Ok(()) => {
                    self.derive_committed(core, run_id, None).await;
                    Flow::Continue
                }
                Err(HarnessError::InvalidTransition { .. } | HarnessError::NotFound) => {
                    Flow::Continue
                }
                Err(error) => {
                    log::warn!(
                        "the rollback hold for run {} failed at its position: {error}",
                        run_id.0
                    );
                    Flow::Reconcile
                }
            };
        }
        let position = self.position(thread_id, sequence);
        let (test_commands, worktree, lineage) = entry
            .as_ref()
            .map(|entry| {
                let project = arca_harness_api::ProjectId(entry.project_id.clone());
                let lineage = events::TurnLineage {
                    intake_message_id: entry.intake_message_id.clone(),
                    intake_command_id: entry.intake_command_id.clone(),
                    followup_message_ids: entry
                        .outstanding_followups
                        .iter()
                        .map(|f| events::turn_message_id(&f.message_command_id))
                        .collect(),
                };
                let lineage = Some(lineage);
                (
                    self.projects
                        .get(&project)
                        .map(|project| project.test_commands.clone())
                        .unwrap_or_default(),
                    entry.worktree.clone(),
                    lineage,
                )
            })
            .unwrap_or_else(|| (Vec::new(), None, Some(events::TurnLineage::default())));
        // Turn lineage comes from T3's userMessageId, which the pinned run
        // contract mandates: the run names the message that started it, and
        // TurnStarted names THAT message's command. A start without a
        // resolvable lineage binds nothing and maps to no update, so the
        // position is never consumed past an unbound turn start; the cursor
        // replays it once the lineage exists. Queued or repeated events
        // bind nothing.
        let user_message_id = events::run_user_message_id(&event);
        let turn_command: Option<String> = if t3_run_status.as_deref() == Some("running") {
            match user_message_id.as_deref() {
                Some(user_message_id) => lineage
                    .as_ref()
                    .and_then(|lineage| lineage.turn_command_for(user_message_id)),
                None => {
                    log::warn!(
                        "run event {} on thread {} carries no userMessageId; the pin mandates it and the start binds nothing",
                        event.id.0,
                        thread_id.0
                    );
                    None
                }
            }
        } else {
            None
        };
        let turn = turn_command.zip(t3_run_id.clone());
        let updates = events::map_event(&event, &test_commands, worktree.as_deref(), turn);
        // The verified lineage of a finishing run: completed and failed
        // events name the admitted command through the run's
        // userMessageId, and on a sealed run that name is what retires the
        // follow-up. Bindings and retirements are otherwise derived from
        // the committed core result inside apply, never from arrival
        // order: a finish the core did not commit retires nothing while
        // the run is live and held.
        let finish_lineage =
            if matches!(t3_run_status.as_deref(), Some("completed") | Some("failed")) {
                user_message_id
                    .as_deref()
                    .and_then(|id| lineage.as_ref().and_then(|l| l.turn_command_for(id)))
            } else {
                None
            };
        self.apply(core, run_id, position, updates, finish_lineage)
            .await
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
        live_authoritative: &mut bool,
    ) -> Flow {
        let test_commands = self
            .ledger
            .get(&run_id.0)
            .map(|entry| {
                let project = arca_harness_api::ProjectId(entry.project_id.clone());
                self.projects
                    .get(&project)
                    .map(|project| project.test_commands.clone())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        // Identity FIRST: untrusted snapshots are quarantined before any
        // content is derived from them.
        let (wire_thread, wire_project, wire_worktree) = events::snapshot_identity(&projection);
        let Some(wire_thread) = wire_thread else {
            log::error!(
                "a snapshot without a thread id arrived on run {}; quarantining",
                run_id.0
            );
            let _ = self.ledger.quarantine(&run_id.0);
            return Flow::Stop;
        };
        if wire_thread != thread_id.0 {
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
            .map(|entry| entry.t3_project_id.clone())
            .unwrap_or_default();
        let Some(wire_project) = wire_project else {
            log::error!(
                "a snapshot without a project id arrived on run {}; quarantining",
                run_id.0
            );
            let _ = self.ledger.quarantine(&run_id.0);
            return Flow::Stop;
        };
        if wire_project != expected_project {
            log::error!(
                "a snapshot for project {wire_project} arrived on run {} of project {expected_project}; quarantining",
                run_id.0
            );
            let _ = self.ledger.quarantine(&run_id.0);
            return Flow::Stop;
        }
        // Accept the snapshot's OWN worktree (identity validated above) so
        // content extraction verifies against the CURRENT checkout, not an
        // older ledger one.
        if let Some(worktree) = wire_worktree
            && self.accept_worktree(&run_id.0, worktree).await.is_err()
        {
            return Flow::Reconcile;
        }
        // Mirror the committed core result first: bindings and retirements
        // the core already resolved are fresh before the snapshot names a
        // finish target.
        self.derive_committed(core, run_id, None).await;
        let worktree = self
            .ledger
            .get(&run_id.0)
            .map(|entry| entry.worktree)
            .unwrap_or_default();
        // The snapshot's reported run id names the backend turn ONLY when
        // TurnStarted bound it; an unbound backend id would be an unknown
        // turn and the core would refuse it.
        let bound_backend = self
            .ledger
            .get(&run_id.0)
            .map(|ledger_entry| {
                // The reported turn is the HIGHEST-ORDINAL run, not
                // whichever entry the wire listed last.
                let reported_run = projection
                    .get("runs")
                    .and_then(Value::as_array)
                    .and_then(|runs| {
                        runs.iter()
                            .filter_map(|run| {
                                let ordinal = run.get("ordinal").and_then(Value::as_u64)?;
                                Some((ordinal, run))
                            })
                            .max_by_key(|(ordinal, _)| *ordinal)
                    })
                    .and_then(|(_, run)| run.get("id").and_then(Value::as_str));
                reported_run.and_then(|top| {
                    ledger_entry
                        .bound_turn_backends
                        .iter()
                        .find(|bound| bound.as_str() == top)
                        .cloned()
                })
            })
            .unwrap_or_default();
        let reconciliation = events::reconcile_snapshot(
            &projection,
            &test_commands,
            worktree.as_deref(),
            bound_backend.as_deref(),
        );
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
            let flow = self.stage_request_intent(run_id, request);
            if flow != Flow::Continue {
                return flow;
            }
        }
        *reconciled = true;
        // A snapshot REPLACES the live set: stale entries from earlier
        // deltas must not answer settlement questions.
        live_requests.clear();
        live_requests.extend(
            reconciliation
                .pending_requests
                .iter()
                .filter(|p| p["kind"] != "user_input")
                .filter_map(|payload| {
                    let id = payload.get("id").and_then(Value::as_str)?;
                    let session = payload
                        .get("responseCapability")
                        .and_then(|capability| capability.get("providerSessionId"))
                        .and_then(Value::as_str);
                    Some((id.to_owned(), session.map(str::to_owned)))
                }),
        );
        *live_authoritative = true;
        let position = self.position(thread_id, snapshot_sequence);
        let Some(snapshot) = reconciliation.snapshot else {
            // No target state in the projection: only the position matters.
            return self.apply(core, run_id, position, Vec::new(), None).await;
        };
        // The snapshot is applied atomically: deduplicated by the watermark,
        // replacement content recorded before any terminal edge, and a
        // rolled-back or stale state landing on needs-reconciliation by the
        // core itself. What the adapter records afterwards is derived from
        // the COMMITTED core result, never from cursor movement: finished
        // turn rows retire exactly, a held run keeps its obligations, and
        // only the core's own terminal state finishes the mapping.
        let outcome = core.apply_snapshot(run_id, position.clone(), snapshot);
        match outcome.await {
            Ok(()) => {
                self.derive_committed(core, run_id, None).await;
                Flow::Continue
            }
            Err(HarnessError::InvalidTransition { .. } | HarnessError::NotFound) => {
                log::debug!(
                    "snapshot for run {} at sequence {} did not apply and is skipped",
                    run_id.0,
                    snapshot_sequence
                );
                Flow::Continue
            }
            Err(error) => {
                log::warn!(
                    "applying the snapshot for run {} failed, the stream stops at this position: {error}",
                    run_id.0
                );
                Flow::Reconcile
            }
        }
    }

    /// Applies mapped updates at one source position, then derives the
    /// mapping's finished rows and whole-run state from the committed core
    /// result. Terminal evidence the core could not apply holds the run
    /// here; a refused update already committed its core hold, so the
    /// obligation stays and only the ledger flag is mirrored. A storage
    /// failure stops the stream at the failing position so the replay
    /// re-derives instead of advancing past a loss.
    async fn apply(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: SourcePosition,
        updates: Vec<OrchestratorUpdate>,
        finish_lineage: Option<String>,
    ) -> Flow {
        let mut refused = false;
        let mut skipped_terminal = false;
        for update in updates {
            let terminal = matches!(
                update,
                OrchestratorUpdate::Completed { .. }
                    | OrchestratorUpdate::Failed { .. }
                    | OrchestratorUpdate::Stopped
            );
            match self.apply_one(core, run_id, &position, update).await {
                ApplyOutcome::Consumed => {}
                ApplyOutcome::Held => refused = true,
                ApplyOutcome::Skipped => {
                    if terminal {
                        skipped_terminal = true;
                    }
                }
                ApplyOutcome::Reconcile => return Flow::Reconcile,
            }
        }
        let state = self
            .derive_committed(core, run_id, finish_lineage.as_deref())
            .await;
        let Some(state) = state else {
            // The committed result is unreadable; handle the refusal and
            // the skipped terminal evidence conservatively.
            if skipped_terminal {
                self.hold_unrefused_terminal(core, run_id, &position).await;
            }
            if refused {
                let _ = self.ledger.mark_needs_reconciliation(&run_id.0);
            }
            return Flow::Continue;
        };
        if skipped_terminal && !state.is_terminal() {
            // The core refused the terminal evidence while the run was
            // still live: the position was not consumed, and the outcome
            // must not be silently dropped.
            self.hold_unrefused_terminal(core, run_id, &position).await;
        }
        if refused {
            // The hold is committed by the core; mirror the flag. The
            // derivation above already kept every obligation.
            let _ = self.ledger.mark_needs_reconciliation(&run_id.0);
        }
        Flow::Continue
    }

    /// Holds a run whose terminal evidence the core refused while it was
    /// still live: the position was not consumed, and the outcome must not
    /// be silently dropped.
    async fn hold_unrefused_terminal(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: &SourcePosition,
    ) {
        let _ = self.ledger.mark_needs_reconciliation(&run_id.0);
        if let Err(error) = core
            .hold_for_reconciliation(
                run_id,
                &format!(
                    "terminal evidence at sequence {} could not be applied",
                    position.sequence
                ),
            )
            .await
        {
            log::warn!(
                "the reconciliation hold for run {} could not be recorded: {error}",
                run_id.0
            );
        }
        log::warn!(
            "terminal evidence for run {} at sequence {} could not be applied to the core; the mapping needs reconciliation",
            run_id.0,
            position.sequence
        );
    }

    /// Mirrors the committed core result into the ledger. Every turn the
    /// core resolved retires exactly its own follow-up, every backend id
    /// the core bound is recorded (also repairing a binding whose write
    /// failed after the core committed), and the mapping is finished only
    /// from the core's own terminal state. Never derives anything from
    /// cursor movement. A confirmed whole-run stop releases every
    /// obligation; a seal releases only resolved rows, so an admitted
    /// follow-up that never started keeps its observer until its own run
    /// settles or a verified finish names it on a sealed run. Returns the
    /// committed run state, when it could be read.
    async fn derive_committed(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        finish_lineage: Option<&str>,
    ) -> Option<RunState> {
        let entry = self.ledger.get(&run_id.0)?;
        let user = UserId(entry.user_id.as_deref()?.to_owned());
        let Ok(turns) = core.turns(&user, run_id).await else {
            return None;
        };
        for turn in &turns {
            if turn.backend_turn_id.is_empty() {
                continue;
            }
            let bound = entry
                .bound_turn_backends
                .iter()
                .any(|id| id == &turn.backend_turn_id)
                && match &entry.intake_command_id {
                    Some(command) if command == &turn.message_command_id => {
                        entry.intake_turn_id.as_deref() == Some(turn.backend_turn_id.as_str())
                    }
                    _ => entry.outstanding_followups.iter().any(|followup| {
                        followup.message_command_id == turn.message_command_id
                            && followup.backend_turn_id.as_deref()
                                == Some(turn.backend_turn_id.as_str())
                    }),
                };
            if !bound
                && let Err(error) = self.ledger.bind_turn(
                    &run_id.0,
                    &turn.backend_turn_id,
                    Some(&turn.message_command_id),
                )
            {
                log::warn!(
                    "the turn binding for run {} could not be recorded durably: {error}",
                    run_id.0
                );
            }
        }
        let outstanding = self.ledger.outstanding_followups(&run_id.0);
        for followup in &outstanding {
            let finished = turns.iter().any(|turn| {
                turn.message_command_id == followup.message_command_id && turn.outcome.is_some()
            });
            if finished
                && let Err(error) = self
                    .ledger
                    .retire_followup_by_command(&run_id.0, &followup.message_command_id)
            {
                log::warn!(
                    "the retirement for run {} did not persist: {error}",
                    run_id.0
                );
            }
        }
        let Ok(summary) = core.get_run(&user, run_id).await else {
            return None;
        };
        match summary.state {
            RunState::Stopped => {
                // A confirmed whole-run stop: every admitted follow-up is
                // relinquished with it.
                let _ = self.ledger.mark_terminal(&run_id.0);
                let _ = self.ledger.retire_all_followups(&run_id.0);
            }
            state if state.is_terminal() => {
                let _ = self.ledger.mark_terminal(&run_id.0);
                // On a sealed run a follow-up can never start anymore; a
                // finish that names it with verified lineage retires it.
                if let Some(message_command_id) = finish_lineage
                    && let Err(error) = self
                        .ledger
                        .retire_followup_by_command(&run_id.0, message_command_id)
                {
                    log::warn!(
                        "the retirement for run {} did not persist: {error}",
                        run_id.0
                    );
                }
            }
            RunState::NeedsReconciliation => {
                let _ = self.ledger.mark_needs_reconciliation(&run_id.0);
            }
            _ => {}
        }
        Some(summary.state)
    }

    /// Applies one update. A transition error from `accepted`, or a source
    /// thread the core does not know yet, is the race against the dispatch
    /// commit and retries briefly; once the retries run out the outcome is
    /// reconcile, never a silent skip past a lost update. Benign invalid
    /// transitions (duplicates, post-terminal events, unmapped runs) skip
    /// without advancing the watermark. A refusal the core already committed
    /// a hold for is its own outcome, never a transport failure.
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
                Err(HarnessError::Internal(message))
                    if message.starts_with("update refused; the run is held") =>
                {
                    log::warn!(
                        "update for run {} at sequence {} was refused by the core; the run is held",
                        run_id.0,
                        position.sequence
                    );
                    return ApplyOutcome::Held;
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

    /// Answers one pending runtime request. The decision is re-derived from
    /// the current policy at send time (on this pin: decline); the intent is
    /// recorded durably before the send and one bounded worker exists per
    /// request, so a replay backlog or an idle tick can never spawn a second
    /// send or settle an in-flight one. The request joins the authoritative
    /// live set so a later flush can retry it after failures.
    async fn handle_runtime_request(
        &self,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        payload: &Value,
        live_requests: &mut HashMap<String, Option<String>>,
    ) -> Flow {
        let Some(request) = policy::extract_runtime_request(payload) else {
            log::warn!(
                "runtime request payload on thread {} has no readable id or kind; it is not answered",
                thread_id.0
            );
            return Flow::Continue;
        };
        if request.status != "pending" || request.kind == policy::RequestKind::UserInput {
            // The request settled on the source: retire any intent we still
            // hold instead of answering a resolved request again, and drop
            // it from the live set.
            live_requests.remove(&request.request_id);
            if let Err(error) = self.ledger.settle_response(&run_id.0, &request.request_id) {
                log::warn!(
                    "the settlement for request {} on run {} did not persist: {error}",
                    request.request_id,
                    run_id.0
                );
                return Flow::Reconcile;
            }
            return Flow::Continue;
        }
        if request.capability != policy::Capability::Live {
            // A pending update that switched to a non-live capability
            // invalidates the live session: the request is no longer
            // answerable, the live set drops the entry, and the durable
            // intent settles without a send.
            log::info!(
                "runtime request {} has no live response capability; it is not answered",
                request.request_id
            );
            live_requests.remove(&request.request_id);
            if let Err(error) = self.ledger.settle_response(&run_id.0, &request.request_id) {
                log::warn!(
                    "the settlement for request {} on run {} did not persist: {error}",
                    request.request_id,
                    run_id.0
                );
                return Flow::Reconcile;
            }
            return Flow::Continue;
        }
        // A pending live update refreshes the live entry (session moves are
        // real); a request the source reports without a session loses the
        // stale one.
        live_requests.insert(request.request_id.clone(), request.session.clone());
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
        let decision = policy::ApprovalPolicy::current_decision();
        log::info!(
            "runtime request {} kind {:?} on run {}: {}",
            request.request_id,
            request.kind,
            run_id.0,
            decision.to_wire()
        );
        let intent = crate::ledger::PendingResponse {
            request_id: request.request_id.clone(),
            decision: decision.to_wire().to_owned(),
            session: request.session.clone(),
            settled: false,
        };
        match self.ledger.record_response(&run_id.0, intent) {
            Err(error) => {
                log::warn!(
                    "the response intent for request {} could not be recorded durably; the stream stops here and replays: {error}",
                    request.request_id
                );
                return Flow::Reconcile;
            }
            // The request was already answered and settled: never send a
            // settled response again.
            Ok(false) => {
                log::info!(
                    "response for request {} on run {} is already settled; it is never sent again",
                    request.request_id,
                    run_id.0
                );
                live_requests.remove(&request.request_id);
                return Flow::Continue;
            }
            Ok(true) => {}
        }
        live_requests.insert(request.request_id.clone(), request.session.clone());
        self.send_response(run_id, thread_id, &request.request_id);
        Flow::Continue
    }

    /// Sends one response off-task. The decision is always re-derived from
    /// the current policy; a stored verdict is never trusted. One bounded
    /// worker exists per request id: while a send is in flight, retries and
    /// flushes skip it instead of spawning a second one.
    fn send_response(&self, run_id: &HarnessRunId, thread_id: &T3ThreadId, request_id: &str) {
        {
            let mut in_flight = self
                .in_flight_responses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !in_flight.insert(request_id.to_owned()) {
                return;
            }
        }
        let Some(adapter) = self
            .self_ref
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .upgrade()
        else {
            self.in_flight_responses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(request_id);
            return;
        };
        let (worktree, test_commands) = adapter
            .ledger
            .get(&run_id.0)
            .map(|entry| {
                let project = arca_harness_api::ProjectId(entry.project_id.clone());
                (
                    entry.worktree,
                    adapter
                        .projects
                        .get(&project)
                        .map(|project| project.test_commands.clone())
                        .unwrap_or_default(),
                )
            })
            .unwrap_or((None, Vec::new()));
        // Re-derived at send time; on this pin the policy declines every
        // grant, so the wire verdict is always decline.
        let decision = policy::ApprovalPolicy::new(worktree, test_commands).decide(
            &policy::RuntimeRequestInfo {
                request_id: request_id.to_owned(),
                kind: policy::RequestKind::Other,
                status: "pending".to_owned(),
                capability: policy::Capability::Live,
                session: None,
                command: None,
                paths: None,
            },
        );
        let respond = RuntimeRequestRespond {
            command_id: CommandId::new(format!("runtime-{}/{}", thread_id.0, request_id)),
            thread_id: thread_id.clone(),
            request_id: RuntimeRequestId::new(request_id.to_owned()),
            decision: Some(decision),
            feedback: None,
            answers: None,
            attachments_by_question_id: None,
        };
        let run_id = run_id.clone();
        let request_id = request_id.to_owned();
        *adapter
            .response_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) += 1;
        tokio::spawn(async move {
            let outcome = adapter
                .run_rpc(|client| {
                    Box::pin(
                        client.dispatch_command(DispatchCommand::RuntimeRequestRespond(
                            respond.clone(),
                        )),
                    )
                })
                .await;
            // The in-flight slot outlives the RPC AND the receipt write: a
            // clean shutdown waits for the task, so its last ledger write
            // never races a new ledger owner.
            match outcome {
                Ok(_) => {
                    // Test hook: the acknowledgement arrived; park here,
                    // keeping the slot, until the gate releases. Never
                    // armed outside tests.
                    let gate = adapter
                        .settlement_gate
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .take();
                    if let Some(mut state) = gate {
                        let _ = state.parked_tx.try_send(());
                        let _ =
                            tokio::time::timeout(Duration::from_secs(30), state.release_rx.recv())
                                .await;
                    }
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
            adapter
                .in_flight_responses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&request_id);
            *adapter
                .response_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) -= 1;
        });
    }

    /// Replays unsettled response intents. Only an authoritative full
    /// snapshot settles intents by absence; a synchronized marker after a
    /// delta replay is not full state, so unsettled intents keep their
    /// retry obligation there. Sends go through the bounded per-request
    /// worker; in-flight intents are never double-spawned.
    async fn flush_pending_responses(
        &self,
        run_id: &HarnessRunId,
        thread_id: &T3ThreadId,
        live_requests: &HashMap<String, Option<String>>,
        live_authoritative: bool,
    ) -> Flow {
        let pending = self.ledger.pending_responses(&run_id.0);
        for intent in pending {
            if intent.settled {
                continue;
            }
            let in_flight = self
                .in_flight_responses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .contains(&intent.request_id);
            if in_flight {
                continue;
            }
            let settlement = if let Some(session) = live_requests.get(&intent.request_id) {
                (session != &intent.session).then(|| {
                    log::info!(
                        "response intent for request {} settles without a send: the live session changed",
                        intent.request_id
                    );
                    self.ledger.settle_response(&run_id.0, &intent.request_id)
                })
            } else if live_authoritative {
                // An authoritative live set that no longer carries this
                // request means the request resolved elsewhere.
                Some(self.ledger.settle_response(&run_id.0, &intent.request_id))
            } else {
                None
            };
            if let Some(settlement) = settlement {
                // A settlement write failure stops the stream at this
                // position: the replay re-derives instead of advancing past
                // a lost settlement.
                match settlement {
                    Ok(_) => continue,
                    Err(error) => {
                        log::warn!(
                            "the settlement for request {} on run {} did not persist: {error}",
                            intent.request_id,
                            run_id.0
                        );
                        return Flow::Reconcile;
                    }
                }
            }
            // With no authoritative live set (delta replay) the request is
            // simply unknown: the intent keeps its retry obligation and is
            // re-sent by this pass.
            log::info!(
                "replaying the unconfirmed response for request {} on run {}",
                intent.request_id,
                run_id.0
            );
            self.send_response(run_id, thread_id, &intent.request_id);
        }
        Flow::Continue
    }

    fn stage_request_intent(&self, run_id: &HarnessRunId, request: &Value) -> Flow {
        let Some(info) = policy::extract_runtime_request(request) else {
            return Flow::Continue;
        };
        if info.kind == policy::RequestKind::UserInput
            || info.capability != policy::Capability::Live
            || info.status != "pending"
        {
            return Flow::Continue;
        }
        // Stage only: the decision is re-derived and sent by the flush once
        // the snapshot position committed and its state is authoritative.
        let intent = crate::ledger::PendingResponse {
            request_id: info.request_id.clone(),
            decision: policy::ApprovalPolicy::current_decision()
                .to_wire()
                .to_owned(),
            session: info.session.clone(),
            settled: false,
        };
        match self.ledger.record_response(&run_id.0, intent) {
            Err(error) => {
                log::warn!(
                    "the response intent for snapshot request {} could not be recorded durably; the stream stops here and replays",
                    info.request_id
                );
                let _ = error;
                return Flow::Reconcile;
            }
            // Already recorded AND settled: never staged for sending again.
            Ok(false) => return Flow::Continue,
            Ok(true) => {}
        }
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

    /// Test/observability hook: stages a launch binding exactly as
    /// dispatch would, without sending any RPC.
    pub fn stage_launch_for_test(
        &self,
        run_id: &str,
        t3_project_id: &str,
    ) -> Result<(), T3AdapterError> {
        let entry = FollowEntry {
            thread_id: String::new(),
            project_id: String::new(),
            t3_project_id: t3_project_id.to_owned(),
            backend_instance: self.backend_instance.clone(),
            intake_command_id: None,
            intake_message_id: None,
            intake_turn_id: None,
            user_id: None,
            repo_root: PathBuf::new(),
            worktree: None,
            runs: Vec::new(),
            terminal: false,
            quarantined: false,
            launching: true,
            needs_reconciliation: false,
            outstanding_followups: Vec::new(),
            retired_followups: Vec::new(),
            bound_turn_backends: Vec::new(),
            pending_responses: Vec::new(),
        };
        self.ledger.stage_launch(run_id, entry)
    }

    /// The ledger entry of a run, for observability and tests.
    pub fn run_entry(&self, run_id: &str) -> Option<crate::ledger::FollowEntry> {
        self.ledger.get(run_id)
    }

    /// Test hook: parks the next runtime-response settlement after its RPC
    /// acknowledgement and before its ledger write, while the response
    /// worker keeps its slot (so `wait_idle` stays pending). The gate is
    /// fully asynchronous: awaiting it yields the scheduler. Production
    /// never arms it.
    pub fn park_next_settlement_for_test(&self) -> SettlementGate {
        let (parked_tx, parked_rx) = tokio::sync::mpsc::channel(1);
        let (release_tx, release_rx) = tokio::sync::mpsc::channel(1);
        *self
            .settlement_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(SettlementGateState {
            parked_tx,
            release_rx,
        });
        SettlementGate {
            parked_rx: Arc::new(tokio::sync::Mutex::new(parked_rx)),
            release_tx,
        }
    }

    /// Test hook: forgets every backend binding of a run, the state a crash
    /// between the core commit and the ledger write leaves behind. Recovery
    /// must come from the committed core result, never from a replay.
    pub fn unbind_turns_for_test(&self, run_id: &str) {
        self.ledger.unbind_turns_for_test(run_id);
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
            // A staged-but-unsent launch is checked against the PERSISTED
            // staging project id BEFORE any RPC: a remapped project on the
            // same backend must quarantine, never execute in the new
            // project.
            if entry.launching {
                let current = self.projects.get(&execution.project.id);
                match current {
                    Some(configured) if configured.t3_project_id.0 == entry.t3_project_id => {}
                    _ => {
                        let _ = self.ledger.quarantine(&run.run_id.0);
                        return Err(OrchestratorError::Rejected(format!(
                            "run {} is staged for T3 project {} but the project mapping now resolves to {:?}; quarantined before any launch",
                            run.run_id.0,
                            entry.t3_project_id,
                            current.map(|c| c.t3_project_id.0.clone())
                        )));
                    }
                }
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
                t3_project_id: entry.t3_project_id.0.clone(),
                backend_instance: self.backend_instance.clone(),
                intake_command_id: Some(command_id.to_owned()),
                intake_message_id: Some(format!("{command_id}-message")),
                intake_turn_id: None,
                user_id: Some(execution.user.0.clone()),
                repo_root: execution.project.repo_path.clone(),
                worktree: None,
                runs: Vec::new(),
                terminal: false,
                quarantined: false,
                launching: true,
                needs_reconciliation: false,
                outstanding_followups: Vec::new(),
                retired_followups: Vec::new(),
                bound_turn_backends: Vec::new(),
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
                // A deterministic message id pins the intake run's
                // userMessageId lineage: the intake turn binds to the intake
                // dispatch without FIFO guessing.
                message_id: Some(MessageId::new(format!("{command_id}-message"))),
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
        // The launch result must name the same thread it returned and the
        // project this mapping was staged for; both ids are mandatory.
        let projection_thread = result
            .projection
            .get("thread")
            .and_then(|thread| thread.get("id"))
            .and_then(Value::as_str);
        if projection_thread != Some(thread_id.0.as_str()) {
            let _ = self.ledger.quarantine(&run.run_id.0);
            return Err(OrchestratorError::Rejected(format!(
                "the launch of run {} returned thread {thread_id:?} with projection thread {projection_thread:?}; the mapping is quarantined",
                run.run_id.0
            )));
        }
        let launched_project = result
            .projection
            .get("thread")
            .and_then(|thread| thread.get("projectId"))
            .and_then(Value::as_str);
        let Some(launched_project) = launched_project else {
            let _ = self.ledger.quarantine(&run.run_id.0);
            return Err(OrchestratorError::Rejected(format!(
                "the launch of run {} returned no project identity; the mapping is quarantined",
                run.run_id.0
            )));
        };
        if launched_project != entry.t3_project_id.0.as_str() {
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
        // The admitted command's lineage persists BEFORE the send: B's
        // running event can arrive ahead of this reply, and it binds only
        // through the durable lineage, never through arrival order. A retry
        // records the same ids idempotently; a command whose turn already
        // finished stays retired, so a duplicate delivery cannot resurrect
        // the turn or its observer.
        let tracked = self
            .ledger
            .record_outstanding_followup(&run_id, command_id)
            .map_err(|error| {
                OrchestratorError::Unavailable(format!(
                    "the follow-up lineage for thread {} did not persist: {error}",
                    thread_id.0
                ))
            })?;
        if !tracked {
            log::info!(
                "message {command_id} on thread {} already finished; the delivery is a duplicate and is not sent again",
                thread_id.0
            );
            return Ok(());
        }
        let sent = self
            .run_rpc(|client| {
                Box::pin(
                    client.dispatch_command(DispatchCommand::MessageDispatch(dispatch.clone())),
                )
            })
            .await;
        if let Err(OrchestratorError::Rejected(_)) = &sent {
            // A rejected dispatch can never start a run: the observer
            // obligation is withdrawn again.
            if let Err(error) = self.ledger.retire_followup_by_command(&run_id, command_id) {
                log::warn!(
                    "the withdrawn follow-up for thread {} did not persist: {error}",
                    thread_id.0
                );
            }
        }
        // A delivered follow-up keeps its observer until its own run turns
        // terminal, across restarts: the record already persists, and the
        // caller fails the delivery when it cannot.
        sent.map(|_| ())?;
        self.spawn_follower(HarnessRunId(run_id), true);
        Ok(())
    }

    /// Cancels exactly a queued T3 run or interrupts the active run with
    /// the queue held. The command id is derived from the intent id AND the
    /// targeted T3 run, so a retargeted retry performs a real second
    /// command instead of replaying the first receipt. After delivery the
    /// target is re-read: the same target acknowledges delivery, a changed
    /// target fails typed (the intent stays pending and the retry carries a
    /// fresh id), and no remaining target means the run reached its outcome
    /// and nothing is left to stop. A T3 rejection of a possibly stale
    /// command fails as retryable rather than acknowledged.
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
        // The command id is scoped by INTENT, command KIND and target run:
        // a queued target that starts before its cancel arrives makes T3
        // persist a rejected receipt under the cancel id; an interrupt
        // reusing that id would replay the rejection forever. A distinct
        // interrupt id performs a real second command.
        let command_kind = if status == "queued" {
            "cancel"
        } else {
            "interrupt"
        };
        let stop_command_id = CommandId::new(format!("{command_id}/{command_kind}/{t3_run_id}"));
        let command = if status == "queued" {
            DispatchCommand::QueuedRunCancel(QueuedRunCancel {
                command_id: stop_command_id,
                thread_id: T3ThreadId::new(&thread_id.0),
                run_id: T3RunId::new(&t3_run_id),
            })
        } else {
            DispatchCommand::RunInterrupt(RunInterrupt {
                command_id: stop_command_id,
                thread_id: T3ThreadId::new(&thread_id.0),
                run_id: T3RunId::new(&t3_run_id),
                reason: None,
                hold_queue: Some(true),
            })
        };
        // A T3 rejection of a possibly stale command is retryable: the next
        // pass re-reads the fresh target and derives a new command id.
        self.run_rpc(|client| Box::pin(client.dispatch_command(command.clone())))
            .await
            .map_err(|error| match error {
                OrchestratorError::Rejected(summary) => OrchestratorError::Unavailable(format!(
                    "the stop command for run {t3_run_id} was rejected, possibly stale; retrying with a fresh target: {summary}"
                )),
                other => other,
            })?;
        let target_after = self
            .ledger
            .by_thread(&thread_id.0)
            .and_then(|(_, entry)| entry.stop_target());
        match target_after {
            // Delivered against the still-current target AND kind: a queued
            // run that started while the cancel was in flight is a different
            // command (the ids are kind-scoped), so the intent retries as an
            // interrupt.
            Some((current, current_status)) if current == t3_run_id && current_status == status => {
                Ok(StopReceipt)
            }
            // The target run finished while the stop was in flight: nothing
            // is left to stop, and terminal evidence arrives as an event.
            None => {
                log::info!(
                    "the stoppable run on thread {} finished during delivery; no stop remains",
                    thread_id.0
                );
                Ok(StopReceipt)
            }
            // A different run is now stoppable: the intent stays pending and
            // the retry carries a fresh command id.
            Some((current, _)) => Err(OrchestratorError::Unavailable(format!(
                "the stoppable run on thread {} changed from {t3_run_id} to {current} while the stop was in flight; the intent stays pending",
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Auth refusals are classified by the typed handshake status exposed
    /// by arca-t3, 401 and 403 only, for the ticketed auth that cannot
    /// renew. Error text never classifies (fails before: free-form
    /// connection text containing "unauthorized", "forbidden" or a
    /// digit-delimited "401" was treated as a credential refusal).
    #[test]
    fn credential_refusal_is_typed_and_status_scoped() {
        let ticket = T3Auth::WsTicket("synthetic-ticket".into());
        let bearer = T3Auth::Bearer("synthetic-token".into());
        assert!(T3Orchestrator::auth_refusal(
            &ticket,
            &T3Error::UpgradeRefused { status: 401 }
        ));
        assert!(T3Orchestrator::auth_refusal(
            &ticket,
            &T3Error::UpgradeRefused { status: 403 }
        ));
        for status in [400, 426, 500, 503] {
            assert!(
                !T3Orchestrator::auth_refusal(&ticket, &T3Error::UpgradeRefused { status }),
                "status {status} is a transient refusal"
            );
        }
        let textual = [
            T3Error::Connection("the ticket is unauthorized to upgrade".into()),
            T3Error::Connection("the endpoint answered forbidden".into()),
            T3Error::Connection("cannot reach port 14019".into()),
            T3Error::protocol("dispatch", "the ticket is unauthorized for this scope"),
        ];
        for error in &textual {
            assert!(
                !T3Orchestrator::auth_refusal(&ticket, error),
                "error text never classifies: {error}"
            );
        }
        assert!(
            !T3Orchestrator::auth_refusal(&bearer, &T3Error::UpgradeRefused { status: 401 }),
            "bearer credentials retry instead of surfacing reauthentication"
        );
    }

    /// Only a dead or failed connection replaces the shared client; decode,
    /// protocol and server errors arrive on a healthy connection.
    #[test]
    fn transport_failure_is_transport_only() {
        assert!(T3Orchestrator::transport_failure(&T3Error::Closed(
            "dropped".into()
        )));
        assert!(T3Orchestrator::transport_failure(&T3Error::Connection(
            "refused".into()
        )));
        let decode = T3Error::protocol("subscribe", "undecodable stream item: bad shape");
        assert!(
            !T3Orchestrator::transport_failure(&decode),
            "a decode error arrives on a healthy connection"
        );
        let rejected = T3Error::rejected(arca_t3::frame::RpcExitFailure::default());
        assert!(
            !T3Orchestrator::transport_failure(&rejected),
            "a server rejection is not a transport failure"
        );
    }
}
