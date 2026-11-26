//! The Harness core service: idempotent intake, the run and approval state machines, the
//! ordered event log with a broadcast feed, orchestrator dispatch, and crash recovery at
//! open. Blocking SQLite work runs on `spawn_blocking`; the state machine rules live in the
//! store transactions.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;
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
};
use crate::policy::{AuthorizedProject, ProjectPolicy};
use crate::store::{
    ApprovalLookup, ApprovalResolution, CreateRunOutcome, MessageOutcome, NewRun, RunOutcome,
    StopLookup, Store, StoreMutation, StoredApprovalResponse,
};

/// How long a pending approval stays actionable.
pub const APPROVAL_TTL: time::Duration = time::Duration::seconds(600);

/// Fixed UUID namespace for every T3 command id this service derives.
const COMMAND_NAMESPACE: Uuid = Uuid::from_bytes([
    0x7a, 0x72, 0xc6, 0x4a, 0x53, 0xd4, 0x4c, 0x2e, 0x8b, 0x1f, 0x3a, 0x9d, 0xe0, 0x6c, 0x5b, 0x17,
]);

const RESTARTED_ERROR_CODE: &str = "processRestarted";
const RESTARTED_ERROR_MESSAGE: &str = "the harness restarted while the run was in progress";
const REJECTED_ERROR_CODE: &str = "orchestratorRejected";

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

fn intake_command_id(user: &UserId, key: &IdempotencyKey) -> String {
    Uuid::new_v5(
        &COMMAND_NAMESPACE,
        format!("{}\n{}", user.0, key.0).as_bytes(),
    )
    .to_string()
}

fn operation_command_id(user: &UserId, scope: &str, key: &IdempotencyKey) -> String {
    Uuid::new_v5(
        &COMMAND_NAMESPACE,
        format!("{}\n{}\n{}", user.0, scope, key.0).as_bytes(),
    )
    .to_string()
}

fn orchestrator_unavailable(error: OrchestratorError) -> HarnessError {
    match error {
        OrchestratorError::Rejected(message) | OrchestratorError::Unavailable(message) => {
            HarnessError::Unavailable(message)
        }
    }
}

pub struct HarnessCore {
    store: Store,
    orchestrator: Arc<dyn OrchestratorPort>,
    executor: Arc<dyn ActionExecutor>,
    clock: Arc<dyn Clock>,
    policy: Arc<dyn ProjectPolicy>,
    events_tx: broadcast::Sender<EventCommitted>,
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
        });
        core.recover().await?;
        Ok(core)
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
                RunState::Accepted => {
                    let info_run_id = run_id.clone();
                    let info = self
                        .store_call(move |store| store.dispatch_info(&info_run_id))
                        .await?
                        .ok_or_else(|| {
                            HarnessError::Internal(format!(
                                "accepted run {} has no intake row",
                                run_id.0
                            ))
                        })?;
                    let summary = row.summary();
                    let execution = ExecutionContext {
                        user: row.user_id.clone(),
                        project: AuthorizedProject {
                            id: row.project_id.clone(),
                            repo_path: row.repo_path.clone().into(),
                            base_ref: row.base_ref.clone(),
                        },
                    };
                    self.dispatch_intake(
                        &run_id,
                        &summary,
                        &info.t3_command_id,
                        &execution,
                        &info.text,
                    )
                    .await?;
                }
                RunState::Running => {
                    let (_, now) = self.now_parts().await?;
                    let error = RunEventKind::Error {
                        code: RESTARTED_ERROR_CODE.into(),
                        message: RESTARTED_ERROR_MESSAGE.into(),
                    };
                    if let RunOutcome::Applied(mutation) = self
                        .store_call(move |store| {
                            store.run_transition(
                                &run_id,
                                RunState::Running,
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

    /// Dispatches an intake to the orchestrator and commits the outcome. An unavailable
    /// orchestrator leaves the run in `accepted`; recovery re-dispatches with the same
    /// command id.
    async fn dispatch_intake(
        &self,
        run_id: &RunId,
        run: &RunSummary,
        command_id: &str,
        execution: &ExecutionContext,
        text: &str,
    ) -> Result<RunSummary, HarnessError> {
        match self
            .orchestrator
            .dispatch(command_id, execution, run, text)
            .await
        {
            Ok(receipt) => {
                let (_, now) = self.now_parts().await?;
                let store_run_id = run_id.clone();
                let thread_id = receipt.thread_id.clone();
                let mutation = self
                    .store_call(move |store| store.accept_dispatch(&store_run_id, &thread_id, &now))
                    .await?;
                self.broadcast(&mutation);
                Ok(mutation.run)
            }
            Err(OrchestratorError::Rejected(message)) => {
                let (_, now) = self.now_parts().await?;
                let error = RunEventKind::Error {
                    code: REJECTED_ERROR_CODE.into(),
                    message,
                };
                let store_run_id = run_id.clone();
                let outcome = self
                    .store_call(move |store| {
                        store.run_transition(
                            &store_run_id,
                            RunState::Accepted,
                            RunState::Failed,
                            Some(error),
                            None,
                            &now,
                        )
                    })
                    .await?;
                let mutation = match outcome {
                    RunOutcome::Applied(mutation) => mutation,
                    RunOutcome::Missing => return Err(HarnessError::NotFound),
                    RunOutcome::Duplicate => return Ok(run.clone()),
                };
                self.broadcast(&mutation);
                Ok(mutation.run)
            }
            Err(OrchestratorError::Unavailable(_)) => Ok(run.clone()),
        }
    }

    /// Notifies the orchestrator that a decision was applied. The decision is already
    /// committed, so a failed notification surfaces as `Unavailable` while the stored
    /// response stays authoritative for same-key retries.
    async fn notify_resolution(&self, approval: &ApprovalSummary) -> Result<(), HarnessError> {
        self.orchestrator
            .resolve_approval(approval)
            .await
            .map_err(orchestrator_unavailable)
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
        let command_id = intake_command_id(user, &request.idempotency_key);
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
                    now: &now,
                })
            })
            .await?;
        let (mut run, created) = match outcome {
            CreateRunOutcome::Existing(run) => (run, false),
            CreateRunOutcome::Conflict => return Err(HarnessError::IdempotencyConflict),
            CreateRunOutcome::Created(mutation) => {
                self.broadcast(&mutation);
                (mutation.run, true)
            }
        };
        if created {
            let execution = ExecutionContext {
                user: user.clone(),
                project,
            };
            run = self
                .dispatch_intake(&run.run_id, &run, &command_id, &execution, &request.text)
                .await?;
        }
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
        let scope = format!("message:{}", run_id.0);
        let command_id = operation_command_id(user, &scope, &request.idempotency_key);
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        let store_key = request.idempotency_key.clone();
        let store_text = request.text.clone();
        let outcome = self
            .store_call(move |store| {
                store.record_message(
                    &store_user,
                    &store_run_id,
                    &store_key,
                    &hash,
                    &store_text,
                    &now,
                )
            })
            .await?;
        match outcome {
            MessageOutcome::Stored(summary) => Ok(summary),
            MessageOutcome::Conflict => Err(HarnessError::IdempotencyConflict),
            MessageOutcome::Appended {
                mutation,
                thread_id,
            } => {
                self.broadcast(&mutation);
                self.orchestrator
                    .post_message(&command_id, &thread_id, &request.text)
                    .await
                    .map_err(orchestrator_unavailable)?;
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
        let scope = format!("stop:{}", run_id.0);
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        let store_key = request.idempotency_key.clone();
        let store_hash = hash.clone();
        let lookup = self
            .store_call(move |store| {
                store.stop_lookup(&store_user, &store_run_id, &store_key, &store_hash, &now)
            })
            .await?;
        match lookup {
            StopLookup::Conflict => Err(HarnessError::IdempotencyConflict),
            StopLookup::Stored(summary) | StopLookup::Completed(summary) => Ok(summary),
            StopLookup::AlreadyStopping(summary) => Ok(summary),
            StopLookup::NeedsStop { state, thread_id } => {
                let command_id = operation_command_id(user, &scope, &request.idempotency_key);
                self.orchestrator
                    .stop(&command_id, &thread_id)
                    .await
                    .map_err(orchestrator_unavailable)?;
                let _ = state;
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
        let lookup_now = self.clock.now();
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = request.idempotency_key.clone();
        let store_hash = hash.clone();
        let lookup = self
            .store_call(move |store| {
                store.approval_lookup(
                    &store_user,
                    &store_approval_id,
                    &store_key,
                    &store_hash,
                    lookup_now,
                )
            })
            .await?;
        match lookup {
            ApprovalLookup::Conflict => Err(HarnessError::IdempotencyConflict),
            ApprovalLookup::Consumed => Err(HarnessError::ApprovalConsumed),
            ApprovalLookup::Stored(response) => match response {
                StoredApprovalResponse::Summary(summary) => Ok(summary),
                StoredApprovalResponse::Expired => Err(HarnessError::ApprovalExpired),
            },
            ApprovalLookup::Expired => {
                let resolution = self
                    .expire(user, approval_id, &request.idempotency_key, &hash)
                    .await?;
                self.broadcast(&resolution.mutation);
                self.notify_resolution(&resolution.approval).await?;
                Err(HarnessError::ApprovalExpired)
            }
            ApprovalLookup::Fresh => match request.decision {
                ApprovalDecision::Reject => {
                    let resolution = self
                        .reject(user, approval_id, &request.idempotency_key, &hash)
                        .await?;
                    self.broadcast(&resolution.mutation);
                    self.notify_resolution(&resolution.approval).await?;
                    Ok(resolution.approval)
                }
                ApprovalDecision::Approve => {
                    self.approve(user, approval_id, &request.idempotency_key, &hash)
                        .await
                }
            },
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<EventCommitted> {
        self.events_tx.subscribe()
    }
}

impl HarnessCore {
    async fn expire(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        hash: &str,
    ) -> Result<ApprovalResolution, HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = key.clone();
        let store_hash = hash.to_owned();
        self.store_call(move |store| {
            store.expire_approval(
                &store_user,
                &store_approval_id,
                &store_key,
                &store_hash,
                &now,
            )
        })
        .await?
        .ok_or(HarnessError::ApprovalConsumed)
    }

    async fn reject(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        hash: &str,
    ) -> Result<ApprovalResolution, HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = key.clone();
        let store_hash = hash.to_owned();
        self.store_call(move |store| {
            store.reject_approval(
                &store_user,
                &store_approval_id,
                &store_key,
                &store_hash,
                &now,
            )
        })
        .await?
        .ok_or(HarnessError::ApprovalConsumed)
    }

    async fn approve(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        key: &IdempotencyKey,
        hash: &str,
    ) -> Result<ApprovalSummary, HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let began = self
            .store_call(move |store| {
                store.begin_approval_execution(&store_user, &store_approval_id, &now)
            })
            .await?;
        let Some(began) = began else {
            return Err(HarnessError::ApprovalConsumed);
        };
        self.broadcast(&began.mutation);
        let execution = ApprovedExecution {
            run_id: began.approval.run_id.clone(),
            project: began.project,
            action: began.approval.action.clone(),
            action_digest: began.action_digest,
            approver: user.clone(),
        };
        let outcome = match self.executor.execute(&execution).await {
            Ok(()) => ApprovalState::Succeeded,
            Err(ExecuteError::Failed(_)) => ApprovalState::Failed,
            Err(ExecuteError::Unknown(_)) => ApprovalState::NeedsReconciliation,
        };
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = key.clone();
        let store_hash = hash.to_owned();
        let resolution = self
            .store_call(move |store| {
                store.finish_approval_execution(
                    &store_user,
                    &store_approval_id,
                    outcome,
                    &store_key,
                    &store_hash,
                    &now,
                )
            })
            .await?
            .ok_or(HarnessError::ApprovalConsumed)?;
        self.broadcast(&resolution.mutation);
        self.notify_resolution(&resolution.approval).await?;
        Ok(resolution.approval)
    }
}
