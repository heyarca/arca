//! The Harness core service: idempotent intake, the run and approval state machines, the
//! ordered event log with a broadcast feed, orchestrator dispatch, and crash recovery at
//! open. Blocking SQLite work runs on `spawn_blocking`; the state machine rules live in the
//! store transactions.

use std::path::Path;
use std::sync::Arc;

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
    ExecutionContext, OrchestratorError, OrchestratorPort, OrchestratorSnapshot,
    OrchestratorUpdate, SourcePosition, command_id,
};
use crate::policy::{AuthorizedProject, ProjectPolicy};
use crate::store::{
    ApprovalClaimOutcome, ApprovalClaimRequest, CreateRunOutcome, MessageOutcome, MessageRequest,
    NewRun, OutboxCompletion, OutboxIntent, RunOutcome, StopLookup, Store, StoreMutation,
    StoredApprovalResponse, TurnRecord,
};

/// How long a pending approval stays actionable.
pub const APPROVAL_TTL: time::Duration = time::Duration::seconds(600);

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

/// Tracks in-flight background mutation tasks (approval claim/execute/finish and any
/// other service-owned write). A task holds a guard from its spawn until its final
/// transaction commits, independent of the caller's lifetime, so a host can drain them
/// before handing the database to another owner.
#[derive(Default)]
struct MutationTracker {
    open: std::sync::atomic::AtomicUsize,
    done: tokio::sync::Notify,
}

impl MutationTracker {
    fn begin(self: &std::sync::Arc<Self>) -> MutationTaskGuard {
        self.open.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        MutationTaskGuard {
            tracker: std::sync::Arc::clone(self),
        }
    }

    fn finish(&self) {
        self.open.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        self.done.notify_waiters();
    }
}

/// Held by a spawned mutation task for its whole lifetime; dropping it releases the
/// tracker slot.
pub struct MutationTaskGuard {
    tracker: std::sync::Arc<MutationTracker>,
}

impl Drop for MutationTaskGuard {
    fn drop(&mut self) {
        self.tracker.finish();
    }
}

pub struct HarnessCore {
    store: Store,
    orchestrator: Arc<dyn OrchestratorPort>,
    executor: Arc<dyn ActionExecutor>,
    clock: Arc<dyn Clock>,
    policy: Arc<dyn ProjectPolicy>,
    events_tx: broadcast::Sender<EventCommitted>,
    delivery_notify: Notify,
    /// Set once by `open`; lets service-owned tasks (approval execution) hold the core.
    self_arc: std::sync::Mutex<std::sync::Weak<HarnessCore>>,
    /// Tracks service-owned mutation tasks that outlive the HTTP caller.
    mutation_tasks: std::sync::Arc<MutationTracker>,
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
            self_arc: std::sync::Mutex::new(std::sync::Weak::new()),
            mutation_tasks: std::sync::Arc::new(MutationTracker::default()),
        });
        if let Ok(mut guard) = core.self_arc.lock() {
            *guard = Arc::downgrade(&core);
        }
        core.recover().await?;
        Ok(core)
    }

    /// Marks the start of a service-owned mutation task. The returned guard tracks the
    /// task until it is dropped — the task must hold it across its final transaction,
    /// even when the HTTP caller is gone.
    pub fn begin_mutation_task(self: &Arc<Self>) -> MutationTaskGuard {
        self.mutation_tasks.begin()
    }

    /// Resolves once no tracked mutation task remains: every spawned write has committed
    /// its final transaction, so the database can safely change owners.
    pub async fn wait_for_tasks(&self) {
        loop {
            let notified = self.mutation_tasks.done.notified();
            if self
                .mutation_tasks
                .open
                .load(std::sync::atomic::Ordering::SeqCst)
                == 0
            {
                return;
            }
            notified.await;
        }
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

    /// One delivery pass over the outbox. The authoritative eligibility predicate decides
    /// per intent: turns (messages, dispatches) park behind holds, stops and approval
    /// resolutions always deliver, and per-run order is kept among deliverable turns.
    /// Intents are claimed atomically with a fencing token so concurrent drainers never
    /// overlap and a stale holder's outcome is discarded.
    pub async fn deliver_pending(&self) -> Result<usize, HarnessError> {
        let (_, now) = self.now_parts().await?;
        let lease_cutoff = clock::format_timestamp(self.clock.now() - time::Duration::minutes(1))
            .map_err(|error| {
            HarnessError::Internal(format!("timestamp formatting failed: {error}"))
        })?;
        let candidates = self
            .store_call({
                let candidates_now = now.clone();
                move |store| store.next_outbox_intents(&candidates_now)
            })
            .await?;
        // Authoritative eligibility per intent, evaluated with the run's current state.
        let mut eligible: Vec<OutboxIntent> = Vec::new();
        let mut run_states: std::collections::HashMap<String, Option<crate::store::RunRow>> =
            std::collections::HashMap::new();
        for intent in &candidates {
            let row = match run_states.entry(intent.run_id.0.clone()) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let row = self.run_row(&intent.run_id).await?;
                    entry.insert(row.clone());
                    row
                }
            };
            let admits = match &intent.payload {
                crate::store::OutboxPayload::Message { .. } => row.as_ref().is_some_and(|run| {
                    !run.reconciliation_hold
                        && !run.stop_requested
                        && run.state != RunState::NeedsReconciliation
                        && !run.state.is_terminal()
                }),
                crate::store::OutboxPayload::Dispatch { .. } => row
                    .as_ref()
                    .is_some_and(|run| !run.reconciliation_hold && run.state == RunState::Accepted),
                crate::store::OutboxPayload::Stop { .. } => row.as_ref().is_some(),
                crate::store::OutboxPayload::ResolveApproval { .. } => true,
            };
            if admits {
                eligible.push(intent.clone());
            }
        }
        let mut delivered = 0;
        for intent in eligible {
            let claim_now = now.clone();
            let cutoff = lease_cutoff.clone();
            let store_intent = intent.clone();
            let claimed = self
                .store_call(move |store| {
                    store.claim_outbox_intent(&store_intent.intent_id, &claim_now, &cutoff)
                })
                .await?;
            let Some(token) = claimed else {
                continue;
            };
            match self.deliver_intent(&intent, &token).await {
                Ok(true) => delivered += 1,
                Ok(false) => {
                    // Transient: retry immediately for the first attempts, then defer.
                    let (later_dt, _) = self.now_parts().await?;
                    let deferred = clock::format_timestamp(later_dt + time::Duration::minutes(1))
                        .map_err(|error| {
                        HarnessError::Internal(format!("timestamp formatting failed: {error}"))
                    })?;
                    let store_intent = intent.clone();
                    self.store_call(move |store| {
                        store.release_outbox_intent(&store_intent.intent_id, &token, &deferred)
                    })
                    .await?;
                }
                Err(_) => {
                    // Storage errors release the claim without backoff; the next pass
                    // retries immediately.
                    let store_intent = intent.clone();
                    self.store_call(move |store| {
                        store.release_outbox_intent(&store_intent.intent_id, &token, "")
                    })
                    .await?;
                }
            }
        }
        Ok(delivered)
    }

    async fn deliver_intent(
        &self,
        intent: &OutboxIntent,
        token: &str,
    ) -> Result<bool, HarnessError> {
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
                            token,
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
                            token,
                            OutboxCompletion::DispatchRejected { message },
                        )
                        .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Unavailable(_)) => Ok(false),
                }
            }
            crate::store::OutboxPayload::Message { thread_id, text } => {
                // The eligibility predicate is re-checked at delivery time: a run that
                // entered a hold, reconciliation or stop after admission keeps the message
                // parked.
                let Some(run_row) = self.run_row(&intent.run_id).await? else {
                    return Ok(true);
                };
                if run_row.reconciliation_hold
                    || run_row.stop_requested
                    || run_row.state == RunState::NeedsReconciliation
                    || run_row.state.is_terminal()
                {
                    return Ok(false);
                }
                match self
                    .orchestrator
                    .post_message(&intent.command_id, thread_id, text)
                    .await
                {
                    Ok(()) => {
                        self.complete_outbox(intent, token, OutboxCompletion::Receipt)
                            .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Rejected(message)) => {
                        self.complete_outbox(intent, token, OutboxCompletion::Rejected { message })
                            .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Unavailable(_)) => Ok(false),
                }
            }
            crate::store::OutboxPayload::Stop { thread_id } => {
                match self.orchestrator.stop(&intent.command_id, thread_id).await {
                    Ok(_) => {
                        self.complete_outbox(intent, token, OutboxCompletion::Receipt)
                            .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Rejected(message)) => {
                        self.complete_outbox(intent, token, OutboxCompletion::Rejected { message })
                            .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Unavailable(_)) => Ok(false),
                }
            }
            crate::store::OutboxPayload::ResolveApproval { approval } => {
                match self
                    .orchestrator
                    .resolve_approval(&intent.command_id, approval)
                    .await
                {
                    Ok(()) => {
                        self.complete_outbox(intent, token, OutboxCompletion::Receipt)
                            .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Rejected(message)) => {
                        self.complete_outbox(intent, token, OutboxCompletion::Rejected { message })
                            .await?;
                        Ok(true)
                    }
                    Err(OrchestratorError::Unavailable(_)) => Ok(false),
                }
            }
        }
    }

    async fn complete_outbox(
        &self,
        intent: &OutboxIntent,
        token: &str,
        completion: OutboxCompletion,
    ) -> Result<(), HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_intent = intent.clone();
        let store_token = token.to_owned();
        let mutation = self
            .store_call(move |store| {
                store.complete_outbox(&store_intent, &store_token, completion, &now)
            })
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

    /// Drives delivery passes until one pass makes no progress: the outbox is empty, or
    /// everything left is parked (held runs) or in backoff. Used by tests and graceful
    /// shutdown.
    pub async fn wait_for_outbox(&self) -> Result<(), HarnessError> {
        for _ in 0..250 {
            if self.deliver_pending().await? == 0 {
                return Ok(());
            }
        }
        Err(HarnessError::Internal(
            "outbox delivery did not settle".into(),
        ))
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

    /// Authenticated, audited, evidence-based lift of a reconciliation hold. Only the run
    /// owner can lift it; the evidence is recorded as an audit event.
    pub async fn lift_reconciliation_hold(
        &self,
        user: &UserId,
        run_id: &RunId,
        evidence: &str,
    ) -> Result<RunSummary, HarnessError> {
        if evidence.trim().is_empty() {
            return Err(HarnessError::Internal(
                "lifting a reconciliation hold requires an evidence note".into(),
            ));
        }
        // The lift re-authorizes the target through the policy; an unresolvable target is
        // never released with an empty repository binding.
        let owned = self
            .store_call({
                let user = user.clone();
                let run_id = run_id.clone();
                move |store| store.get_run(&user, &run_id)
            })
            .await?;
        let run = owned.ok_or(HarnessError::NotFound)?;
        let authorized = self.policy.authorize(user, &run.project_id)?;
        let (_, now) = self.now_parts().await?;
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        let store_evidence = evidence.to_owned();
        let outcome = self
            .store_call(move |store| {
                store.lift_hold(
                    &store_user,
                    &store_run_id,
                    &authorized,
                    &store_evidence,
                    &now,
                )
            })
            .await?;
        match outcome {
            RunOutcome::Applied(mutation) => {
                self.broadcast(&mutation);
                self.notify_delivery();
                Ok(mutation.run)
            }
            RunOutcome::Missing => Err(HarnessError::NotFound),
            RunOutcome::Duplicate => Err(HarnessError::Internal(
                "unexpected duplicate outcome while lifting a hold".into(),
            )),
            RunOutcome::Refused(_) => Err(HarnessError::Internal(
                "unexpected refused outcome while lifting a hold".into(),
            )),
        }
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
                let store_run_id = run_id.clone();
                let outcome = self
                    .store_call(move |store| {
                        store.initial_turn_started(&store_run_id, Some(&source), &now)
                    })
                    .await?;
                match outcome {
                    RunOutcome::Applied(mutation) => self.broadcast(&mutation),
                    RunOutcome::Refused(mutation) => {
                        self.broadcast(&mutation);
                        return Err(HarnessError::Internal(
                            "update refused; the run is held".into(),
                        ));
                    }
                    RunOutcome::Missing => return Err(HarnessError::NotFound),
                    RunOutcome::Duplicate => {}
                }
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
                    RunOutcome::Refused(mutation) => {
                        self.broadcast(&mutation);
                        return Err(HarnessError::Internal(format!(
                            "update refused; the run is held ({:?})",
                            mutation.run.state
                        )));
                    }
                    RunOutcome::Duplicate | RunOutcome::Missing => {}
                }
            }
            // Outcomes are mapped as observed; only cancellation or interruption evidence
            // proves a stop.
            OrchestratorUpdate::Completed { backend_turn_id } => {
                let store_run_id = run_id.clone();
                let store_source = source.clone();
                match self
                    .store_call(move |store| {
                        store.turn_finished(
                            &store_run_id,
                            &store_source,
                            backend_turn_id,
                            "succeeded",
                            &now,
                        )
                    })
                    .await?
                {
                    RunOutcome::Applied(mutation) => self.broadcast(&mutation),
                    RunOutcome::Refused(mutation) => {
                        self.broadcast(&mutation);
                        return Err(HarnessError::Internal(format!(
                            "update refused; the run is held ({:?})",
                            mutation.run.state
                        )));
                    }
                    RunOutcome::Missing => return Err(HarnessError::NotFound),
                    RunOutcome::Duplicate => {}
                }
            }
            OrchestratorUpdate::Failed {
                code,
                message,
                backend_turn_id,
            } => {
                let store_run_id = run_id.clone();
                let store_source = source.clone();
                let error = RunEventKind::Error { code, message };
                match self
                    .store_call(move |store| {
                        store.turn_finished_with_error(
                            &store_run_id,
                            &store_source,
                            backend_turn_id,
                            error,
                            "failed",
                            &now,
                        )
                    })
                    .await?
                {
                    RunOutcome::Applied(mutation) => self.broadcast(&mutation),
                    RunOutcome::Refused(mutation) => {
                        self.broadcast(&mutation);
                        return Err(HarnessError::Internal(format!(
                            "update refused; the run is held ({:?})",
                            mutation.run.state
                        )));
                    }
                    RunOutcome::Missing => return Err(HarnessError::NotFound),
                    RunOutcome::Duplicate => {}
                }
            }
            OrchestratorUpdate::TurnStarted {
                message_command_id,
                backend_turn_id,
            } => {
                let store_run_id = run_id.clone();
                match self
                    .store_call(move |store| {
                        store.turn_started(
                            &store_run_id,
                            &source,
                            &message_command_id,
                            &backend_turn_id,
                            &now,
                        )
                    })
                    .await?
                {
                    RunOutcome::Applied(mutation) => self.broadcast(&mutation),
                    RunOutcome::Refused(mutation) => {
                        // The refusal committed (hold + audit + watermark): publish it once,
                        // then surface the refusal to the caller.
                        self.broadcast(&mutation);
                        return Err(HarnessError::Internal(format!(
                            "update refused; the run is held ({:?})",
                            mutation.run.state
                        )));
                    }
                    RunOutcome::Missing => return Err(HarnessError::NotFound),
                    RunOutcome::Duplicate => {}
                }
            }
            OrchestratorUpdate::Stopped => {
                let store_run_id = run_id.clone();
                match self
                    .store_call(move |store| {
                        store.stop_transition(&store_run_id, Some(&source), &now)
                    })
                    .await?
                {
                    RunOutcome::Applied(mutation) => self.broadcast(&mutation),
                    RunOutcome::Refused(mutation) => {
                        self.broadcast(&mutation);
                        return Err(HarnessError::Internal(format!(
                            "update refused; the run is held ({:?})",
                            mutation.run.state
                        )));
                    }
                    RunOutcome::Missing => return Err(HarnessError::NotFound),
                    RunOutcome::Duplicate => {}
                }
            }
        }
        Ok(())
    }

    /// Applies a thread snapshot atomically, deduplicated by watermark like
    /// `apply_update`. Queued -> running -> terminal edges are applied in order with their
    /// events; a rolled-back snapshot lands on a held reconciliation state, never a false
    /// terminal.
    pub async fn apply_snapshot(
        &self,
        run_id: &RunId,
        source: SourcePosition,
        snapshot: OrchestratorSnapshot,
    ) -> Result<(), HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_run_id = run_id.clone();
        match self
            .store_call(move |store| store.apply_snapshot(&store_run_id, &source, &snapshot, &now))
            .await?
        {
            RunOutcome::Applied(mutation) => self.broadcast(&mutation),
            RunOutcome::Refused(mutation) => {
                self.broadcast(&mutation);
                return Err(HarnessError::Internal(format!(
                    "update refused; the run is held ({:?})",
                    mutation.run.state
                )));
            }
            RunOutcome::Missing => return Err(HarnessError::NotFound),
            RunOutcome::Duplicate => {}
        }
        Ok(())
    }

    /// Adapter-requested reconciliation hold: blocks new effects (messages, approvals,
    /// dispatch delivery) while reads continue. Audited with the given reason.
    pub async fn hold_for_reconciliation(
        &self,
        run_id: &RunId,
        reason: &str,
    ) -> Result<RunSummary, HarnessError> {
        let (_, now) = self.now_parts().await?;
        let store_run_id = run_id.clone();
        let store_reason = reason.to_owned();
        let mutation = self
            .store_call(move |store| {
                store.hold_for_reconciliation(&store_run_id, &store_reason, &now)
            })
            .await?
            .ok_or(HarnessError::NotFound)?;
        self.broadcast(&mutation);
        Ok(mutation.run)
    }

    /// Owner-scoped turn lineage for a run, oldest first.
    pub async fn turns(
        &self,
        user: &UserId,
        run_id: &RunId,
    ) -> Result<Vec<TurnRecord>, HarnessError> {
        let store_user = user.clone();
        let store_run_id = run_id.clone();
        self.store_call(move |store| store.turns_for_user(&store_user, &store_run_id))
            .await?
            .ok_or(HarnessError::NotFound)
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
            RunOutcome::Refused(mutation) => {
                self.broadcast(&mutation);
                return Err(HarnessError::Internal(format!(
                    "update refused; the run is held ({:?})",
                    mutation.run.state
                )));
            }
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
        // Every database write registered here is tracked until its closure (and its
        // commits) finish — a cancelled caller never fakes a clean drain.
        let tracker = std::sync::Arc::clone(&self.mutation_tasks);
        let guard = tracker.begin();
        let store = self.store.clone();
        match tokio::task::spawn_blocking(move || {
            let outcome = operation(&store);
            drop(guard);
            outcome
        })
        .await
        {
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
                    if let RunOutcome::Applied(mutation) = self
                        .store_call(move |store| store.reconcile_run(&run_id, &now))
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
        let resolution_command_id = command_id(
            "approval-resolution",
            &[
                user.0.as_str(),
                approval_id.0.as_str(),
                request.idempotency_key.0.as_str(),
            ],
        );
        // The whole flow — claim, executor outcome, finish — is owned by the service, not
        // by the caller's future: cancelling the HTTP request can never strand an executing
        // approval between the claim and the spawn.
        let core = self
            .self_arc
            .lock()
            .ok()
            .and_then(|guard| guard.upgrade())
            .ok_or_else(|| HarnessError::Internal("the core is not fully started".into()))?;
        let task_user = user.clone();
        let task_approval_id = approval_id.clone();
        let task_key = request.idempotency_key.clone();
        let task_decision = request.decision;
        let task_hash = hash.clone();
        let task_resolution = resolution_command_id.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        // The task owns its tracker guard: the mutation stays admitted until its final
        // transaction commits, even if this caller (or the HTTP request) disappears.
        let task_guard = core.begin_mutation_task();
        tokio::spawn(async move {
            let _guard = task_guard;
            let outcome = core
                .claim_and_apply(
                    task_user,
                    task_approval_id,
                    task_key,
                    task_hash,
                    task_decision,
                    task_resolution,
                )
                .await;
            let _ = sender.send(outcome);
        });
        receiver
            .await
            .map_err(|error| HarnessError::Internal(format!("approval task lost: {error}")))?
    }

    fn subscribe(&self) -> broadcast::Receiver<EventCommitted> {
        self.events_tx.subscribe()
    }
}

impl HarnessCore {
    async fn claim_and_apply(
        self: Arc<Self>,
        user: UserId,
        approval_id: ApprovalId,
        key: IdempotencyKey,
        hash: String,
        decision: ApprovalDecision,
        resolution_command_id: String,
    ) -> Result<ApprovalSummary, HarnessError> {
        let store_user = user.clone();
        let store_approval_id = approval_id.clone();
        let store_key = key.clone();
        let clock = Arc::clone(&self.clock);
        let claim = self
            .store_call(move |store| {
                store.claim_approval(ApprovalClaimRequest {
                    user: &store_user,
                    approval_id: &store_approval_id,
                    key: &store_key,
                    body_hash: &hash,
                    decision,
                    resolution_command_id: &resolution_command_id,
                    now_fn: Box::new(move || clock.now()),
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
                self.approve(&user, &approval_id, &key, claimed).await
            }
        }
    }
}

impl HarnessCore {
    async fn approve(
        self: Arc<Self>,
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
