//! The T3 orchestrator adapter. `T3Orchestrator` launches one T3 thread per
//! harness run through `orchestration.launchThread` with a per-run worktree,
//! follows the thread with `orchestration.subscribeThread` from the core's
//! stored watermark, maps T3 domain events onto `OrchestratorUpdate`s (see
//! the crate README for the table), applies them with
//! `HarnessCore::apply_update` at their `SourcePosition`, and answers Codex
//! runtime requests from the approval policy in `crate::policy`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Weak;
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
use arca_t3::RuntimeRequestId;
use arca_t3::RuntimeRequestRespond;
use arca_t3::T3Auth;
use arca_t3::T3Client;
use arca_t3::T3Error;
use arca_t3::ThreadId as T3ThreadId;
use arca_t3::ThreadItem;
use arca_t3::WorkspaceStrategy;
use async_trait::async_trait;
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
/// An update racing the dispatch commit (`accepted` still) retries this many
/// times before it is dropped; a dropped update replays on reconnect because
/// the watermark never advanced.
const COMMIT_RACE_RETRIES: u32 = 50;
const COMMIT_RACE_DELAY: Duration = Duration::from_millis(20);

/// What `process_item` tells the follow loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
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
}

impl std::fmt::Debug for T3Orchestrator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("T3Orchestrator")
            .field("base", &self.base.as_str())
            .field("backend_instance", &self.backend_instance)
            .finish_non_exhaustive()
    }
}

impl T3Orchestrator {
    /// Connects to T3 and opens the adapter ledger. `backend_instance` must
    /// stay stable across adapter restarts against one T3 state directory:
    /// the core deduplicates updates against the stored watermark per
    /// instance.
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
        });
        *adapter
            .self_ref
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::downgrade(&adapter);
        Ok(adapter)
    }

    /// Stores the harness core (weakly, to avoid an ownership cycle) and
    /// resumes following every dispatched run that is not terminal.
    pub fn attach(self: &Arc<Self>, core: Arc<HarnessCore>) {
        *self
            .core
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::downgrade(&core);
        self.spawn_followers();
    }

    fn spawn_followers(self: &Arc<Self>) {
        let followable = self.ledger.followable();
        for (run_id, _entry) in followable {
            self.spawn_follower(HarnessRunId(run_id));
        }
    }

    fn spawn_follower(&self, run_id: HarnessRunId) {
        let Some(adapter) = self
            .self_ref
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .upgrade()
        else {
            log::warn!("cannot follow run {}: the adapter handle is gone", run_id.0);
            return;
        };
        let followers = adapter
            .followers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if followers.contains_key(&run_id) {
            return;
        }
        if adapter
            .ledger
            .get(&run_id.0)
            .is_none_or(|entry| entry.terminal)
        {
            return;
        }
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
    async fn refresh_client(&self) {
        match T3Client::connect(self.base.clone(), self.auth.clone()).await {
            Ok(client) => *self.client.lock().await = client,
            Err(error) => log::warn!("T3 reconnect failed: {error}"),
        }
    }

    /// Runs one client operation, reconnecting once on a transport failure.
    /// Re-sent commands are safe: their command ids deduplicate on T3. The
    /// step future may borrow the client it is handed and nothing else.
    async fn run_rpc<T>(
        &self,
        step: impl for<'a> Fn(
            &'a T3Client,
        ) -> Pin<
            Box<dyn std::future::Future<Output = Result<T, T3Error>> + Send + 'a>,
        >,
    ) -> Result<T, OrchestratorError> {
        let client = self.current_client().await;
        match step(&client).await {
            Ok(value) => Ok(value),
            Err(T3Error::Closed(_) | T3Error::Connection(_)) => {
                self.refresh_client().await;
                let fresh = self.current_client().await;
                step(&fresh).await.map_err(orchestrator_error)
            }
            Err(error) => Err(orchestrator_error(error)),
        }
    }

    /// Follows one run's thread until the run turns terminal or the core or
    /// ledger entry goes away.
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
            if entry.terminal {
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
                    loop {
                        match stream.next().await {
                            None | Some(Err(_)) => break,
                            Some(Ok(item)) => {
                                let flow =
                                    self.process_item(&core, &run_id, &thread_id, item).await;
                                if flow == Flow::Stop {
                                    return;
                                }
                            }
                        }
                    }
                }
                Err(error) => log::warn!("subscribing {thread_id} failed: {error}"),
            }
            self.refresh_client().await;
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_RECONNECT_BACKOFF);
        }
    }

    /// Processes one subscription item: registry bookkeeping, runtime
    /// requests, event mapping and watermark-committed applies.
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
                if let Some(worktree) = events::worktree_from_value(&projection) {
                    let _ = self.ledger.set_worktree(&run_id.0, worktree);
                }
                let position = self.position(thread_id, snapshot_sequence);
                let updates = events::map_snapshot_projection(&projection);
                self.apply(core, run_id, position, updates).await
            }
            ThreadItem::Event { sequence, event } => {
                self.record_event(run_id, &event);
                if event.event_type == "runtime-request.updated" {
                    self.handle_runtime_request(thread_id, &event.payload).await;
                }
                let position = self.position(thread_id, sequence);
                let test_commands = self
                    .ledger
                    .get(&run_id.0)
                    .and_then(|entry| {
                        let project = arca_harness_api::ProjectId(entry.project_id.clone());
                        self.projects
                            .get(&project)
                            .map(|entry| entry.test_commands.clone())
                    })
                    .unwrap_or_default();
                let updates = events::map_event(&event, &test_commands);
                self.apply(core, run_id, position, updates).await
            }
        }
    }

    fn position(&self, thread_id: &T3ThreadId, sequence: u64) -> SourcePosition {
        SourcePosition {
            backend_instance: self.backend_instance.clone(),
            thread_id: HarnessThreadId(thread_id.0.clone()),
            sequence,
        }
    }

    /// Registry bookkeeping for one event: the worktree path of thread
    /// payloads and the T3 run id and status of run events.
    fn record_event(&self, run_id: &HarnessRunId, event: &arca_t3::DomainEvent) {
        if let Some(worktree) = events::worktree_from_value(&event.payload) {
            let _ = self.ledger.set_worktree(&run_id.0, worktree);
        }
        let status = if event.event_type.starts_with("run") {
            event
                .payload
                .get("status")
                .and_then(serde_json::Value::as_str)
        } else {
            None
        };
        let _ = self.ledger.record_run(
            &run_id.0,
            events::t3_run_id(event),
            status.map(str::to_owned),
        );
    }

    /// Applies mapped updates at one source position and reports whether the
    /// run turned terminal. Duplicate positions are dropped by the core.
    async fn apply(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: SourcePosition,
        updates: Vec<OrchestratorUpdate>,
    ) -> Flow {
        let mut terminal = false;
        for update in updates {
            terminal |= matches!(
                update,
                OrchestratorUpdate::Completed
                    | OrchestratorUpdate::Failed { .. }
                    | OrchestratorUpdate::Stopped
            );
            self.apply_one(core, run_id, &position, update).await;
        }
        if terminal {
            let _ = self.ledger.mark_terminal(&run_id.0);
            Flow::Stop
        } else {
            Flow::Continue
        }
    }

    /// Applies one update. A transition error from `accepted` is the race
    /// against the dispatch commit and retries briefly; other invalid
    /// transitions are duplicates or post-terminal events and are dropped,
    /// which is safe because the watermark did not advance.
    async fn apply_one(
        &self,
        core: &Arc<HarnessCore>,
        run_id: &HarnessRunId,
        position: &SourcePosition,
        update: OrchestratorUpdate,
    ) {
        for _ in 0..COMMIT_RACE_RETRIES {
            match core
                .apply_update(run_id, position.clone(), update.clone())
                .await
            {
                Ok(()) => return,
                Err(HarnessError::InvalidTransition {
                    from: RunState::Accepted,
                    to: RunState::Running,
                }) => tokio::time::sleep(COMMIT_RACE_DELAY).await,
                Err(HarnessError::InvalidTransition { .. } | HarnessError::NotFound) => {
                    log::debug!(
                        "update for run {} at sequence {} did not apply and is dropped",
                        run_id.0,
                        position.sequence
                    );
                    return;
                }
                Err(error) => {
                    log::warn!(
                        "applying update for run {} failed, it replays on reconnect: {error}",
                        run_id.0
                    );
                    return;
                }
            }
        }
        log::warn!(
            "run {} stayed accepted while an update raced the dispatch commit; it replays",
            run_id.0
        );
    }

    /// Answers one pending runtime request from the approval policy. Allowed
    /// and denied requests both log; neither produces a harness event. The
    /// respond command id derives from the request id, so a replayed event
    /// answers with the same command and T3 deduplicates it.
    async fn handle_runtime_request(&self, thread_id: &T3ThreadId, payload: &serde_json::Value) {
        let Some(request) = policy::extract_runtime_request(payload) else {
            return;
        };
        if request.status != "pending" || !request.response_is_live {
            return;
        }
        let Some((run_id, entry)) = self.ledger.by_thread(&thread_id.0) else {
            log::warn!(
                "runtime request {} on an unfollowed thread",
                request.request_id
            );
            return;
        };
        let worktree = entry.worktree.clone().unwrap_or(entry.repo_root.clone());
        let test_commands = self
            .projects
            .get(&arca_harness_api::ProjectId(entry.project_id.clone()))
            .map(|project| project.test_commands.clone())
            .unwrap_or_default();
        let decision = policy::ApprovalPolicy::new(worktree, test_commands).decide(&request);
        log::info!(
            "runtime request {} kind {:?} on run {}: {:?}",
            request.request_id,
            request.kind,
            run_id,
            decision
        );
        let respond = RuntimeRequestRespond {
            command_id: CommandId::new(format!("runtime-{}/{}", thread_id.0, request.request_id)),
            thread_id: thread_id.clone(),
            request_id: RuntimeRequestId::new(request.request_id.clone()),
            decision: Some(decision),
            feedback: None,
            answers: None,
            attachments_by_question_id: None,
        };
        let outcome = self
            .run_rpc(|client| {
                Box::pin(
                    client
                        .dispatch_command(DispatchCommand::RuntimeRequestRespond(respond.clone())),
                )
            })
            .await;
        if let Err(error) = outcome {
            log::warn!(
                "answering runtime request {} failed: {error}",
                request.request_id
            );
        }
    }

    /// The T3 workspace strategy for one authorized project: a per-run
    /// worktree from the pinned base ref, or the repository root when the
    /// policy pinned no base ref.
    fn workspace_strategy(project: &AuthorizedProject) -> WorkspaceStrategy {
        match &project.base_ref {
            Some(base_ref) => WorkspaceStrategy::Worktree {
                base_ref: base_ref.clone(),
                branch: None,
                start_from_origin: None,
            },
            None => WorkspaceStrategy::Root { branch: None },
        }
    }
}

#[async_trait]
impl OrchestratorPort for T3Orchestrator {
    /// Launches one T3 thread for the run with the run text as the first
    /// message, using `command_id` as T3's commandId: a retried dispatch is
    /// idempotent because a known ledger entry returns the stored thread
    /// without a second launch.
    async fn dispatch(
        &self,
        command_id: &str,
        execution: &ExecutionContext,
        run: &RunSummary,
        text: &str,
    ) -> Result<DispatchReceipt, OrchestratorError> {
        let project_id = &execution.project.id;
        let Some(entry) = self.projects.get(project_id) else {
            return Err(OrchestratorError::Rejected(format!(
                "project {} is not configured for the T3 adapter",
                project_id.0
            )));
        };
        if let Some(thread_id) = self.ledger.thread_for(&run.run_id.0) {
            return Ok(DispatchReceipt {
                thread_id: HarnessThreadId(thread_id),
            });
        }
        let launch = LaunchThreadInput {
            command_id: CommandId::new(command_id),
            project_id: entry.t3_project_id.clone(),
            title: run_title(text),
            model_selection: entry.model_selection.clone(),
            runtime_mode: entry.runtime_mode,
            interaction_mode: ProviderInteractionMode::Default,
            workspace_strategy: Self::workspace_strategy(&execution.project),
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
        let worktree = events::worktree_from_value(&result.projection);
        self.ledger
            .insert(
                &run.run_id.0,
                FollowEntry {
                    thread_id: thread_id.0.clone(),
                    project_id: project_id.0.clone(),
                    repo_root: execution.project.repo_path.clone(),
                    worktree,
                    t3_run_id: None,
                    t3_run_status: None,
                    terminal: false,
                },
            )
            .map_err(|error| OrchestratorError::Unavailable(error.to_string()))?;
        self.spawn_follower(run.run_id.clone());
        Ok(DispatchReceipt {
            thread_id: HarnessThreadId(thread_id.0),
        })
    }

    /// Dispatches a message queued after the active turn. The message id
    /// derives from the command id, so a retry carries the same id.
    async fn post_message(
        &self,
        command_id: &str,
        thread_id: &HarnessThreadId,
        text: &str,
    ) -> Result<(), OrchestratorError> {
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
        .map(|_| ())
    }

    /// Cancels queued work or interrupts the active turn. With no known T3
    /// run there is nothing to cancel and the receipt is still delivered;
    /// terminal proof arrives as a `Stopped` update either way.
    async fn stop(
        &self,
        command_id: &str,
        thread_id: &HarnessThreadId,
    ) -> Result<StopReceipt, OrchestratorError> {
        let Some((_, entry)) = self.ledger.by_thread(&thread_id.0) else {
            log::info!(
                "stop for unmapped thread {}: nothing to cancel",
                thread_id.0
            );
            return Ok(StopReceipt);
        };
        let Some(t3_run_id) = entry.t3_run_id.clone() else {
            log::info!(
                "stop for thread {} without a T3 run: nothing to cancel",
                thread_id.0
            );
            return Ok(StopReceipt);
        };
        let command = match entry.t3_run_status.as_deref() {
            Some("queued" | "preparing" | "starting") => {
                DispatchCommand::QueuedRunCancel(QueuedRunCancel {
                    command_id: CommandId::new(command_id),
                    thread_id: T3ThreadId::new(&thread_id.0),
                    run_id: T3RunId::new(&t3_run_id),
                })
            }
            _ => DispatchCommand::RunInterrupt(RunInterrupt {
                command_id: CommandId::new(command_id),
                thread_id: T3ThreadId::new(&thread_id.0),
                run_id: T3RunId::new(&t3_run_id),
                reason: None,
                hold_queue: None,
            }),
        };
        self.run_rpc(|client| Box::pin(client.dispatch_command(command.clone())))
            .await
            .map(|_| StopReceipt)
    }

    /// Arca-level push and pull request approvals are executed by the
    /// harness executor, not by T3; nothing to forward.
    async fn resolve_approval(&self, approval: &ApprovalSummary) -> Result<(), OrchestratorError> {
        log::info!(
            "approval {} resolved at the harness; no T3 action",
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
