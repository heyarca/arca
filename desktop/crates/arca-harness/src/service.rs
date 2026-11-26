//! The Harness core service: idempotent intake, the run and approval state machines, the
//! ordered event log with a broadcast feed, orchestrator dispatch, and crash recovery at
//! open. Blocking SQLite work runs on `spawn_blocking`; the state machine rules live in the
//! store transactions.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, broadcast};
use uuid::Uuid;

use arca_harness_api::{
    ApprovalDecision, ApprovalId, ApprovalRespondRequest, ApprovalState, ApprovalSummary,
    CreateRunRequest, EventCommitted, EventsPage, HarnessError, HarnessService, IdempotencyKey,
    PostMessageRequest, ProjectId, RunEventKind, RunId, RunList, RunState, RunSummary,
    StopRunRequest, UserId,
};

use crate::clock::{self, Clock};
use crate::executor::{ActionExecutor, ApprovedExecution, ExecuteError};
use crate::orchestrator::{
    ExecutionContext, OrchestratorError, OrchestratorPort, OrchestratorUpdate, SourcePosition,
    command_id,
};
use crate::policy::{AuthorizedProject, ProjectPolicy};
use crate::store::{
    ApprovalClaimOutcome, ApprovalClaimRequest, CreateRunOutcome, MessageOutcome, MessageRequest,
    NewRun, OutboxCompletion, OutboxIntent, RunOutcome, StopLookup, Store, StoreMutation,
    StoredApprovalResponse,
};

/// How long a pending approval stays actionable.
pub const APPROVAL_TTL: time::Duration = time::Duration::seconds(600);

const RESTARTED_ERROR_CODE: &str = "processRestarted";
const RESTARTED_ERROR_MESSAGE: &str = "the harness restarted while the run was in progress";

#[derive(Serialize)]
struct CreateRunBody<'a> {
    project_id: &'a ProjectId,
    text: &'a str,
}

#[derive(Serialize)]
struct PostMessageBody<'a> {
    text: &'a str,
}

#[derive(Serialize)]
struct StopRunBody {}

#[derive(Serialize)]
struct ApprovalRespondBody<'a> {
    decision: &'a ApprovalDecision,
}

fn body_hash<T: Serialize>(body: &T) -> Result<String, HarnessError> {
    let bytes = serde_json::to_vec(body).map_err(|error| {
        HarnessError::Internal(format!("canonical body encoding failed: {error}"))
    })?;
    Ok(hex_digest(&Sha256::digest(&bytes)))
}

fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub struct HarnessCore {
    store: Store,
    orchestrator: Arc<dyn OrchestratorPort>,
    executor: Arc<dyn ActionExecutor>,
    clock: Arc<dyn Clock>,
    policy: Arc<dyn ProjectPolicy>,
    events_tx: broadcast::Sender<EventCommitted>,
    delivery_notify: Notify,
    in_flight: Mutex<HashSet<(String, i64)>>,
}

impl HarnessCore {
    pub async fn open(
        path: &Path,
        orchestrator: Arc<dyn OrchestratorPort>,
        executor: Arc<dyn ActionExecutor>,
        clock: Arc<dyn Clock>,
        policy: Arc<dyn ProjectPolicy>,
    ) -> Result<Arc<Self>, HarnessError> {
        let db_path = path.to_path_buf();
        let store = spawn_store(move || Store::open(&db_path)).await?;
        let core = Arc::new(Self {
            store,
            orchestrator,
            executor,
            clock,
            policy,
            events_tx: broadcast::channel(1024).0,
            delivery_notify: Notify::new(),
            in_flight: Mutex::new(HashSet::new()),
        });
        core.recover().await?;
        Ok(core)
    }

    /// Spawns the delivery worker: it drains the outbox in per-run order, retries pending
    /// intents until a receipt, and runs independently of any HTTP request lifetime. The
    /// service host calls this once at startup; tests drive `deliver_pending` directly.
    pub fn spawn_delivery_worker(self: &Arc<Self>) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let delivered = core.deliver_pending().await.unwrap_or(0);
                if delivered == 0 {
                    tokio::select! {
                        _ = core.delivery_notify.notified() => {}
                        _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                    }
                } else {
                    tokio::task::yield_now().await;
                }
            }
        });
    }

    /// One delivery pass over the outbox: per run only the oldest pending intent is
    /// eligible, intents are delivered one at a time, and failures keep them pending for
    /// the next pass.
    pub async fn deliver_pending(&self) -> Result<usize, HarnessError> {
        let mut delivered = 0;
        let mut failing = HashSet::new();
        loop {
            let candidates = self
                .store_call(|store| store.next_outbox_intents(16))
                .await?;
            let key_of = |intent: &OutboxIntent| (intent.run_id.0.clone(), intent.outbox_seq);
            let in_flight = self
                .in_flight
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            let intent = candidates.into_iter().find(|intent| {
                let key = key_of(intent);
                !in_flight.contains(&key) && !failing.contains(&key)
            });
            let Some(intent) = intent else {
                break;
            };
            let key = key_of(&intent);
            self.in_flight
                .lock()
                .map(|mut guard| guard.insert(key.clone()))
                .unwrap_or_default();
            let outcome = self.deliver_intent(&intent).await;
            self.in_flight
                .lock()
                .map(|mut guard| guard.remove(&key))
                .unwrap_or_default();
            match outcome {
                Ok(true) => delivered += 1,
                _ => {
                    failing.insert(key);
                }
            }
        }
        Ok(delivered)
    }

    /// Drives delivery passes until the outbox is fully delivered; used by tests and
    /// graceful shutdown.
    pub async fn wait_for_outbox(&self) -> Result<(), HarnessError> {
        for _ in 0..250 {
            self.deliver_pending().await?;
            if self.store_call(|store| store.outbox_pending()).await? == 0 {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        Err(HarnessError::Internal(
            "outbox delivery did not settle".into(),
        ))
    }

    async fn deliver_intent(&self, intent: &OutboxIntent) -> Result<bool, HarnessError> {
        match &intent.payload {
            crate::store::OutboxPayload::Dispatch { text } => {
                let Some(run_row) = self.run_row(&intent.run_id).await? else {
                    return Ok(true);
                };
                let execution = ExecutionContext {
                    user: run_row.user_id.clone(),
                    project: AuthorizedProject {
                        id: run_row.project_id.clone(),
                        repo_path: run_row.repo_path.clone().into(),
                        base_ref: run_row.base_ref.clone(),
                    },
                };
                let summary = run_row.summary();
                match self
                    .orchestrator
                    .dispatch(&intent.command_id, &execution, &summary, text)
                    .await
                {
                    Ok(receipt) => {
                        self.complete_outbox(
                            intent,
                            OutboxCompletion::DispatchReceipt {
                                thread_id: receipt.thread_id,
                            },
                        )
                        .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Rejected(message)) => {
                        self.complete_outbox(
                            intent,
                            OutboxCompletion::DispatchRejected { message },
                        )
                        .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Unavailable(_)) => Ok(false),
                }
            }
            crate::store::OutboxPayload::Message { thread_id, text } => {
                match self
                    .orchestrator
                    .post_message(&intent.command_id, thread_id, text)
                    .await
                {
                    Ok(()) => {
                        self.complete_outbox(intent, OutboxCompletion::Receipt)
                            .await?;
                        Ok(true)
                    }
                    Err(_) => Ok(false),
                }
            }
            crate::store::OutboxPayload::Stop { thread_id } => {
                match self.orchestrator.stop(&intent.command_id, thread_id).await {
                    Ok(_) => {
                        self.complete_outbox(intent, OutboxCompletion::Receipt)
                            .await?;
                        Ok(true)
                    }
                    Err(_) => Ok(false),
                }
            }
            crate::store::OutboxPayload::ResolveApproval { approval } => {
                match self.orchestrator.resolve_approval(approval).await {
                    Ok(()) => {
                        self.complete_outbox(intent, OutboxCompletion::Receipt)
                            .await?;
                        Ok(true)
                    }
                    Err(_) => Ok(false),
                }
            }
        }
    }

    async fn complete_outbox(
        &self,
        intent: &OutboxIntent,
        completion: OutboxCompletion,
    ) -> Result<(), HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_run_id = intent.run_id.clone();
        let seq = intent.outbox_seq;
        let mutation = self
            .store_call(move |store| store.complete_outbox(&store_run_id, seq, completion, &now))
            .await?;
        self.broadcast(&mutation);
        Ok(())
    }

    fn notify_delivery(&self) {
        self.delivery_notify.notify_one();
    }

    async fn run_row(&self, run_id: &RunId) -> Result<Option<crate::store::RunRow>, HarnessError> {
        let store_run_id = run_id.clone();
        self.store_call(move |store| store.run_state_of(&store_run_id))
            .await
    }

    /// The last applied orchestrator position for a run, if any. The adapter resumes its
    /// subscription from this watermark instead of keeping its own cursor files.
    pub async fn source_watermark(
        &self,
        run_id: &RunId,
    ) -> Result<Option<SourcePosition>, HarnessError> {
        let store_run_id = run_id.clone();
        self.store_call(move |store| store.source_watermark(&store_run_id))
            .await
    }

    /// Applies one orchestrator event to a run. The T3 adapter calls this from its
    /// subscription; invalid transitions change nothing.
    pub async fn apply_update(
        &self,
        run_id: &RunId,
        source: SourcePosition,
        update: OrchestratorUpdate,
    ) -> Result<(), HarnessError> {
        let (_, now) = self.now_parts().await?;
        match update {
            OrchestratorUpdate::Started => {
                self.transition(
                    run_id,
                    RunState::Queued,
                    RunState::Running,
                    None,
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::AgentMessage { text } => {
                self.append(
                    run_id,
                    RunEventKind::AgentMessage { text },
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::Step { step, status } => {
                self.append(
                    run_id,
                    RunEventKind::WorkflowStep { step, status },
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::Diff { files } => {
                self.append(
                    run_id,
                    RunEventKind::DiffAvailable { files },
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::Tests {
                passed,
                failed,
                summary,
            } => {
                self.append(
                    run_id,
                    RunEventKind::TestResult {
                        passed,
                        failed,
                        summary,
                    },
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::ApprovalNeeded { action } => {
                let approval_id = ApprovalId(Uuid::new_v4().to_string());
                let action_json = serde_json::to_string(&action).map_err(|error| {
                    HarnessError::Internal(format!("action encoding failed: {error}"))
                })?;
                let action_hash = hex_digest(&Sha256::digest(action_json.as_bytes()));
                let expires_at =
                    clock::format_timestamp(self.clock.now() + APPROVAL_TTL).map_err(|error| {
                        HarnessError::Internal(format!("timestamp formatting failed: {error}"))
                    })?;
                let summary = ApprovalSummary {
                    approval_id,
                    run_id: run_id.clone(),
                    state: ApprovalState::Pending,
                    action,
                    expires_at,
                };
                let store_run_id = run_id.clone();
                let position = Some(source.clone());
                match self
                    .store_call(move |store| {
                        store.request_approval(
                            &store_run_id,
                            &summary,
                            &action_json,
                            &action_hash,
                            position.as_ref(),
                            &now,
                        )
                    })
                    .await?
                {
                    RunOutcome::Applied(mutation) => self.broadcast(&mutation),
                    RunOutcome::Duplicate | RunOutcome::Missing => {}
                }
            }
            OrchestratorUpdate::Completed => {
                let stopping = self.stop_requested(run_id).await?;
                let target = if stopping {
                    RunState::Stopped
                } else {
                    RunState::Succeeded
                };
                self.transition(
                    run_id,
                    RunState::Running,
                    target,
                    None,
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::Failed { code, message } => {
                let stopping = self.stop_requested(run_id).await?;
                let target = if stopping {
                    RunState::Stopped
                } else {
                    RunState::Failed
                };
                let error = RunEventKind::Error { code, message };
                self.transition(
                    run_id,
                    RunState::Running,
                    target,
                    Some(error),
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
            OrchestratorUpdate::Stopped => {
                // Terminal evidence from the orchestrator; the current state decides the
                // legal source state for the stop.
                let state = self.run_state(run_id).await?;
                let expected = match state {
                    RunState::Queued | RunState::Running | RunState::AwaitingApproval => state,
                    other => {
                        return Err(HarnessError::InvalidTransition {
                            from: other,
                            to: RunState::Stopped,
                        });
                    }
                };
                self.transition(
                    run_id,
                    expected,
                    RunState::Stopped,
                    None,
                    Some(source.clone()),
                    now,
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn stop_requested(&self, run_id: &RunId) -> Result<bool, HarnessError> {
        let store_run_id = run_id.clone();
        self.store_call(move |store| {
            Ok(store
                .run_state_of(&store_run_id)?
                .is_some_and(|run| run.stop_requested))
        })
        .await
    }

    async fn run_state(&self, run_id: &RunId) -> Result<RunState, HarnessError> {
        let store_run_id = run_id.clone();
        self.store_call(move |store| {
            store
                .run_state_of(&store_run_id)?
                .map(|run| run.state)
                .ok_or(HarnessError::NotFound)
        })
        .await
    }

    async fn transition(
        &self,
        run_id: &RunId,
        expected: RunState,
        next: RunState,
        extra: Option<RunEventKind>,
        source: Option<SourcePosition>,
        now: String,
    ) -> Result<(), HarnessError> {
        let store_run_id = run_id.clone();
        let outcome = self
            .store_call(move |store| {
                store.run_transition(&store_run_id, expected, next, extra, source.as_ref(), &now)
            })
            .await?;
        match outcome {
            RunOutcome::Applied(mutation) => self.broadcast(&mutation),
            RunOutcome::Missing => return Err(HarnessError::NotFound),
            RunOutcome::Duplicate => {}
        }
        Ok(())
    }

    async fn append(
        &self,
        run_id: &RunId,
        kind: RunEventKind,
        source: Option<SourcePosition>,
        now: String,
    ) -> Result<(), HarnessError> {
        let store_run_id = run_id.clone();
        let outcome = self
            .store_call(move |store| {
                store.append_run_event(&store_run_id, kind, source.as_ref(), &now)
            })
            .await?;
        match outcome {
            RunOutcome::Applied(mutation) => self.broadcast(&mutation),
            RunOutcome::Missing => return Err(HarnessError::NotFound),
            RunOutcome::Duplicate => {}
        }
        Ok(())
    }

    async fn now_parts(&self) -> Result<(time::OffsetDateTime, String), HarnessError> {
        let now = self.clock.now();
        let formatted = clock::format_timestamp(now).map_err(|error| {
            HarnessError::Internal(format!("timestamp formatting failed: {error}"))
        })?;
        Ok((now, formatted))
    }

    /// Runs one blocking store operation; the store's `Result` is flattened.
    async fn store_call<T, F>(&self, operation: F) -> Result<T, HarnessError>
    where
        T: Send + 'static,
        F: FnOnce(&Store) -> Result<T, HarnessError> + Send + 'static,
    {
        let store = self.store.clone();
        match tokio::task::spawn_blocking(move || operation(&store)).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(error)) => Err(error),
            Err(error) => Err(HarnessError::Internal(format!(
                "storage worker failed: {error}"
            ))),
        }
    }

    fn broadcast(&self, mutation: &StoreMutation) {
        for event in &mutation.events {
            let _ = self.events_tx.send(EventCommitted {
                run_id: event.run_id.clone(),
                sequence: event.sequence,
            });
        }
    }
}

async fn spawn_store<T, F>(operation: F) -> Result<T, HarnessError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, HarnessError> + Send + 'static,
{
    match tokio::task::spawn_blocking(operation).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(HarnessError::Internal(format!(
            "storage worker failed: {error}"
        ))),
    }
}

impl HarnessCore {
    async fn recover(&self) -> Result<(), HarnessError> {
        let runs = self.store_call(|store| store.list_runs()).await?;
        for row in runs {
            if row.state.is_terminal() {
                continue;
            }
            let run_id = row.run_id.clone();
            match row.state {
                // Accepted runs keep their pending dispatch intent; the delivery worker
                // retries it with the same command id.
                RunState::Accepted => {}
                // A run that was queued or running at restart has unknown backend state;
                // stop automatic execution until it is reconciled.
                RunState::Queued | RunState::Running => {
                    let (_, now) = self.now_parts().await?;
                    let error = RunEventKind::Error {
                        code: RESTARTED_ERROR_CODE.into(),
                        message: RESTARTED_ERROR_MESSAGE.into(),
                    };
                    if let RunOutcome::Applied(mutation) = self
                        .store_call(move |store| {
                            store.run_transition(
                                &run_id,
                                row.state,
                                RunState::NeedsReconciliation,
                                Some(error),
                                None,
                                &now,
                            )
                        })
                        .await?
                    {
                        self.broadcast(&mutation);
                    }
                }
                _ => {}
            }
        }
        let approvals = self.store_call(|store| store.list_approvals()).await?;
        let now = self.clock.now();
        for approval in approvals {
            let target = match approval.state {
                ApprovalState::Executing => Some(ApprovalState::NeedsReconciliation),
                ApprovalState::Pending => {
                    let expires_at =
                        clock::parse_timestamp(&approval.expires_at).map_err(|error| {
                            HarnessError::Internal(format!(
                                "stored expiry does not decode: {error}"
                            ))
                        })?;
                    (expires_at <= now).then_some(ApprovalState::Expired)
                }
                _ => None,
            };
            let Some(next) = target else {
                continue;
            };
            let (_, recovery_now) = self.now_parts().await?;
            let approval_id = approval.approval_id.clone();
            let from = approval.state;
            if let Some(mutation) = self
                .store_call(move |store| {
                    store.recover_approval(&approval_id, from, next, &recovery_now)
                })
                .await?
            {
                self.broadcast(&mutation);
            }
        }
        Ok(())
    }
}

#[async_trait]
impl HarnessService for HarnessCore {
    async fn create_run(
        &self,
        user: &UserId,
        request: CreateRunRequest,
    ) -> Result<(RunSummary, bool), HarnessError> {
        // Authorization happens before any intake state exists; a refused project leaves
        // nothing behind.
        let project = self.policy.authorize(user, &request.project_id)?;
        let hash = body_hash(&CreateRunBody {
            project_id: &request.project_id,
            text: &request.text,
        })?;
        let run_id = RunId(Uuid::new_v4().to_string());
        let command_id = command_id(
            "dispatch",
            &[user.0.as_str(), request.idempotency_key.0.as_str()],
        );
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        let store_command_id = command_id.clone();
        let store_project = request.project_id.clone();
        let store_text = request.text.clone();
        let store_key = request.idempotency_key.clone();
        let store_repo_path = project.repo_path.to_string_lossy().into_owned();
        let store_base_ref = project.base_ref.clone();
        let outcome = self
            .store_call(move |store| {
                store.create_run(NewRun {
                    user: &store_user,
                    project_id: &store_project,
                    repo_path: &store_repo_path,
                    base_ref: store_base_ref.as_deref(),
                    text: &store_text,
                    key: &store_key,
                    body_hash: &hash,
                    run_id: &store_run_id,
                    t3_command_id: &store_command_id,
                    dispatch_command_id: &store_command_id,
                    now: &now,
                })
            })
            .await?;
        let (run, created) = match outcome {
            CreateRunOutcome::Existing(run) => (run, false),
            CreateRunOutcome::Conflict => return Err(HarnessError::IdempotencyConflict),
            CreateRunOutcome::Created(mutation) => {
                self.broadcast(&mutation);
                self.notify_delivery();
                (mutation.run, true)
            }
        };
        Ok((run, created))
    }

    async fn list_runs(&self, user: &UserId) -> Result<RunList, HarnessError> {
        let store_user = user.clone();
        let runs = self
            .store_call(move |store| store.list_runs_for_user(&store_user))
            .await?;
        Ok(RunList { runs })
    }

    async fn get_run(&self, user: &UserId, run_id: &RunId) -> Result<RunSummary, HarnessError> {
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        self.store_call(move |store| store.get_run(&store_user, &store_run_id))
            .await?
            .map(|run| run.summary())
            .ok_or(HarnessError::NotFound)
    }

    async fn events_after(
        &self,
        user: &UserId,
        run_id: &RunId,
        after: Option<u64>,
    ) -> Result<EventsPage, HarnessError> {
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        Ok(self
            .store_call(move |store| store.events_page(&store_user, &store_run_id, after))
            .await?)
    }

    async fn post_message(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessError> {
        let hash = body_hash(&PostMessageBody {
            text: &request.text,
        })?;
        let message_command_id = command_id(
            "message",
            &[
                user.0.as_str(),
                run_id.0.as_str(),
                request.idempotency_key.0.as_str(),
            ],
        );
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        let store_key = request.idempotency_key.clone();
        let store_text = request.text.clone();
        let outcome = self
            .store_call(move |store| {
                store.record_message(MessageRequest {
                    user: &store_user,
                    run_id: &store_run_id,
                    key: &store_key,
                    body_hash: &hash,
                    command_id: &message_command_id,
                    text: &store_text,
                    now: &now,
                })
            })
            .await?;
        match outcome {
            MessageOutcome::Stored(summary) => Ok(summary),
            MessageOutcome::Conflict => Err(HarnessError::IdempotencyConflict),
            MessageOutcome::Appended(mutation) => {
                self.broadcast(&mutation);
                self.notify_delivery();
                Ok(mutation.run)
            }
        }
    }

    async fn stop_run(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessError> {
        let hash = body_hash(&StopRunBody {})?;
        let stop_command_id = command_id(
            "stop",
            &[
                user.0.as_str(),
                run_id.0.as_str(),
                request.idempotency_key.0.as_str(),
            ],
        );
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        let store_key = request.idempotency_key.clone();
        let store_hash = hash.clone();
        let lookup = self
            .store_call(move |store| {
                store.stop_lookup(
                    &store_user,
                    &store_run_id,
                    &store_key,
                    &store_hash,
                    &stop_command_id,
                    &now,
                )
            })
            .await?;
        match lookup {
            StopLookup::Conflict => Err(HarnessError::IdempotencyConflict),
            StopLookup::Stored(summary) | StopLookup::Completed(summary) => Ok(summary),
            StopLookup::AlreadyStopping(summary) => Ok(summary),
            StopLookup::NeedsStop => {
                self.notify_delivery();
                let run = self.get_run(user, run_id).await?;
                Ok(run)
            }
        }
    }

    async fn respond_approval(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessError> {
        let hash = body_hash(&ApprovalRespondBody {
            decision: &request.decision,
        })?;
        let claim_now = self.clock.now();
        let (_, now_string) = self.now_parts().await?;
        let resolution_command_id = command_id(
            "approval-resolution",
            &[
                user.0.as_str(),
                approval_id.0.as_str(),
                request.idempotency_key.0.as_str(),
            ],
        );
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = request.idempotency_key.clone();
        let store_decision = request.decision;
        let claim = self
            .store_call(move |store| {
                store.claim_approval(ApprovalClaimRequest {
                    user: &store_user,
                    approval_id: &store_approval_id,
                    key: &store_key,
                    body_hash: &hash,
                    decision: store_decision,
                    resolution_command_id: &resolution_command_id,
                    now: claim_now,
                    now_str: &now_string,
                })
            })
            .await?;
        match claim {
            ApprovalClaimOutcome::Conflict => Err(HarnessError::IdempotencyConflict),
            ApprovalClaimOutcome::Consumed => Err(HarnessError::ApprovalConsumed),
            ApprovalClaimOutcome::Expired => Err(HarnessError::ApprovalExpired),
            ApprovalClaimOutcome::RunClosed(state) => Err(HarnessError::InvalidTransition {
                from: state,
                to: state,
            }),
            ApprovalClaimOutcome::Stored(response) => match response {
                StoredApprovalResponse::Summary(summary) => Ok(summary),
                StoredApprovalResponse::Reserved(summary) => Ok(summary),
                StoredApprovalResponse::Expired => Err(HarnessError::ApprovalExpired),
            },
            ApprovalClaimOutcome::ExpiredWithEvents(mutation) => {
                self.broadcast(&mutation);
                self.notify_delivery();
                Err(HarnessError::ApprovalExpired)
            }
            ApprovalClaimOutcome::Rejected { approval, mutation } => {
                self.broadcast(&mutation);
                self.notify_delivery();
                Ok(approval)
            }
            ApprovalClaimOutcome::Claimed(claimed) => {
                self.broadcast(&claimed.mutation);
                let key = request.idempotency_key.clone();
                self.approve(user, approval_id, &key, claimed).await
            }
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<EventCommitted> {
        self.events_tx.subscribe()
    }
}

impl HarnessCore {
    async fn approve(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        claimed: Box<crate::store::ClaimedApproval>,
    ) -> Result<ApprovalSummary, HarnessError> {
        let execution = ApprovedExecution {
            run_id: claimed.approval.run_id.clone(),
            project: claimed.project,
            action: claimed.approval.action.clone(),
            action_digest: claimed.action_digest,
            approver: user.clone(),
        };
        let outcome = match self.executor.execute(&execution).await {
            Ok(()) => ApprovalState::Succeeded,
            Err(ExecuteError::Failed(_)) => ApprovalState::Failed,
            Err(ExecuteError::Unknown(_)) => ApprovalState::NeedsReconciliation,
        };
        let resolution_command_id = command_id(
            "approval-resolution",
            &[user.0.as_str(), approval_id.0.as_str(), key.0.as_str()],
        );
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = key.clone();
        let resolution = self
            .store_call(move |store| {
                store.finish_approval_execution(
                    &store_user,
                    &store_approval_id,
                    outcome,
                    &store_key,
                    &resolution_command_id,
                    &now,
                )
            })
            .await?
            .ok_or(HarnessError::ApprovalConsumed)?;
        self.broadcast(&resolution.mutation);
        self.notify_delivery();
        Ok(resolution.approval)
    }
}
