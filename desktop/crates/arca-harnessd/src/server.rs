//! Serving: bind the validated loopback address, open the core with the system clock and
//! the T3 adapter, and serve until SIGTERM or SIGINT. axum's graceful shutdown lets
//! in-flight requests finish before the process exits.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::executor::ActionExecutor;
use arca_harness::policy::ProjectPolicy;
use std::future::Future;
use std::pin::Pin;

use arca_harness_api::{
    ApprovalId, ApprovalRespondRequest, ApprovalSummary, CreateRunRequest, EventCommitted,
    EventsPage, HarnessError, HarnessService, PostMessageRequest, ProjectId, RunId, RunList,
    RunSummary, ServiceIdentity, StopRunRequest, UserId,
};
use arca_harness_http::{local_router, serve_unix};
use arca_harness_t3::{ProjectEntry, ProjectMap, T3Orchestrator};
use arca_t3::{ModelSelection, ProviderInstanceId, T3Auth};
use tokio::net::UnixListener;

use crate::Error;
use crate::config::{DaemonConfig, ModelConfig};
use crate::lock::DatabaseLock;
use crate::policy::ConfigProjectPolicy;
use crate::socket::prepare_socket_path;

/// Resolves when the daemon must stop accepting and shut down. Production wires
/// [`shutdown_signal`]; tests inject a oneshot.
pub type ShutdownSignal = Pin<Box<dyn Future<Output = ()> + Send>>;

/// How long the shutdown waits for an in-flight delivery RPC and its receipt to finish.
/// Past the deadline the claim is left for lease recovery and the same stable command id
/// re-dispatches idempotently on the next start.
pub const WORKER_DEADLINE: Duration = Duration::from_secs(10);

/// SIGTERM or SIGINT.
pub fn shutdown_signal() -> impl Future<Output = ()> {
    #[cfg(unix)]
    fn terminate() -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async {
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(mut stream) => {
                    stream.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        })
    }

    #[cfg(not(unix))]
    fn terminate() -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::pending())
    }

    let terminate = terminate();
    async move {
        let interrupt = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        tokio::select! {
            _ = terminate => {},
            _ = interrupt => {},
        }
    }
}

/// The full daemon path against a real T3: connect the adapter, open the core with it,
/// attach the adapter to the core, prepare the per-user Unix socket location, and serve
/// until shutdown.
pub async fn serve_t3_with(
    config: DaemonConfig,
    auth: T3Auth,
    executor: Arc<dyn ActionExecutor>,
    shutdown: ShutdownSignal,
    deadline: Duration,
) -> Result<(), Error> {
    // A duplicate start must refuse before it opens and recovers the database, so the
    // socket location check runs first: a live harness on the same path stops us here.
    prepare_socket_path(&config.socket_path)?;
    // The single-writer lock is the authoritative guard: even if the socket check races,
    // a second process cannot open the database for writing.
    let database_lock = DatabaseLock::acquire(&config.database_path)?;
    let t3 = config.t3.as_ref().ok_or(Error::T3NotConfigured)?;
    let base: url::Url = t3
        .url
        .parse()
        .map_err(|error| Error::Config(format!("t3.url is not a valid URL: {error}")))?;
    let projects = build_project_map(&config)?;
    let orchestrator = T3Orchestrator::connect(
        base,
        auth,
        t3.backend_instance.clone(),
        projects,
        t3.state_dir.clone(),
    )
    .await?;
    let policy: Arc<dyn ProjectPolicy> = Arc::new(ConfigProjectPolicy::new(
        UserId(config.user_id.clone()),
        config.projects.clone(),
    ));
    let core = HarnessCore::open(
        &config.database_path,
        orchestrator.clone(),
        executor,
        Arc::new(SystemClock),
        policy,
    )
    .await?;
    orchestrator.attach(core.clone());
    serve_core_on_socket(
        config,
        core,
        Some(orchestrator),
        database_lock,
        shutdown,
        deadline,
    )
    .await
}

/// The daemon's own delivery worker, so shutdown can stop and join it cooperatively: the
/// stop flag is checked between passes, never inside one, so an in-flight RPC and its
/// receipt transaction always finish. Polling covers the private delivery notification
/// of the core worker.
pub struct DeliveryWorker {
    handle: tokio::task::JoinHandle<()>,
    stop: Arc<AtomicBool>,
}

impl DeliveryWorker {
    fn signal_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub fn spawn_delivery_worker(core: Arc<HarnessCore>) -> DeliveryWorker {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_for_task = Arc::clone(&stop);
    let handle = tokio::spawn(async move {
        loop {
            if stop_for_task.load(Ordering::Acquire) {
                break;
            }
            let delivered = core.deliver_pending().await.unwrap_or(0);
            if delivered == 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            } else {
                tokio::task::yield_now().await;
            }
        }
    });
    DeliveryWorker { handle, stop }
}

/// Stops delivery after the current pass: drains the outbox, waits for the adapter
/// followers, and joins the worker once its in-flight RPC and receipt transaction have
/// finished. Runs while the caller still holds the database lock. A worker whose pass
/// exceeds the deadline is left running with its claim for lease recovery (the same
/// stable command id re-dispatches idempotently on the next start) instead of being
/// aborted mid-RPC.
/// Stops delivery in order inside one deadline: the producers first (the outbox drains
/// and the delivery worker finishes its current pass - an in-flight RPC and its receipt
/// transaction always commit - and is joined), then the adapter followers. The worker is
/// never aborted mid-RPC, and core-spawned mutation tasks are waited out to their final
/// commit; if the deadline passes or the followers cannot confirm they
/// stopped, [`Error::ShutdownDeadlineExceeded`] is returned: the caller must exit the
/// process without releasing the database lock (the kernel drops the flock only after
/// every thread is gone), and the claim recovers by lease on the next start, where the
/// same stable command id re-dispatches idempotently.
pub async fn stop_delivery(
    core: &Arc<HarnessCore>,
    adapter: Option<&Arc<T3Orchestrator>>,
    worker: DeliveryWorker,
    gate: Option<&AdmissionGate>,
    deadline: Duration,
) -> Result<(), Error> {
    worker.signal_stop();
    let DeliveryWorker { handle, stop } = worker;
    drop(stop);
    let mut followers_confirmed = adapter.is_none();
    let stop = async {
        if let Some(gate) = gate {
            gate.close();
            gate.wait_quiet().await;
        }
        // Mutations detached from their HTTP callers (approval claims and executions)
        // keep a core-tracked slot until their final commit; none of them may survive
        // the lock hand-over.
        core.wait_for_tasks().await;
        core.wait_for_outbox().await?;
        handle.await.map_err(|error| {
            Error::Core(HarnessError::Internal(format!(
                "delivery worker join failed: {error}"
            )))
        })?;
        if let Some(adapter) = adapter {
            followers_confirmed = adapter.wait_idle().await;
            if !followers_confirmed {
                eprintln!(
                    "arca-harnessd: adapter followers did not stop within the shutdown budget"
                );
            }
        }
        Ok::<(), Error>(())
    };
    match tokio::time::timeout(deadline, stop).await {
        Ok(Ok(())) if followers_confirmed => Ok(()),
        Ok(Ok(())) => {
            eprintln!("arca-harnessd: adapter followers did not confirm shutdown; failing closed");
            Err(Error::ShutdownDeadlineExceeded)
        }
        Ok(Err(error)) => Err(error),
        Err(_) => {
            eprintln!(
                "arca-harnessd: delivery still in flight after {deadline:?}; the claim is left for lease recovery and re-dispatches on the next start"
            );
            Err(Error::ShutdownDeadlineExceeded)
        }
    }
}

/// Wraps the core handed to the router. Reads pass through; mutating calls are counted
/// as in flight until they return and are refused with `Unavailable` once shutdown has
/// closed the gate, so no database write can begin after the shutdown deadline starts.
pub struct AdmissionGate {
    inner: Arc<HarnessCore>,
    closed: AtomicBool,
    in_flight: AtomicUsize,
    pause: std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
}

impl AdmissionGate {
    /// Wraps the core served by [`serve_core_on_socket`]; hosts that drive the serving
    /// future themselves construct the same gate so tests can exercise admission.
    pub fn new(inner: Arc<HarnessCore>) -> Self {
        Self {
            inner,
            closed: AtomicBool::new(false),
            in_flight: AtomicUsize::new(0),
            pause: std::sync::Mutex::new(None),
        }
    }
}

/// Decrements the in-flight counter on drop, so every admitted mutation is counted
/// exactly until its future returns.
struct InFlightGuard<'a> {
    counter: &'a AtomicUsize,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

impl AdmissionGate {
    async fn admit(&self) -> Result<InFlightGuard<'_>, HarnessError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(HarnessError::Unavailable(
                "the daemon is shutting down".into(),
            ));
        }
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        // The gate is one-shot: re-check after registering so a mutation that raced the
        // close is refused instead of being waited for. The guard unregisters on drop,
        // so the in-flight count always returns to zero.
        if self.closed.load(Ordering::Acquire) {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return Err(HarnessError::Unavailable(
                "the daemon is shutting down".into(),
            ));
        }
        Ok(InFlightGuard {
            counter: &self.in_flight,
        })
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// Resolves once no admitted mutation is in flight.
    pub async fn wait_quiet(&self) {
        while self.in_flight.load(Ordering::Acquire) > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[async_trait::async_trait]
impl HarnessService for AdmissionGate {
    async fn create_run(
        &self,
        user: &UserId,
        request: CreateRunRequest,
    ) -> Result<(RunSummary, bool), HarnessError> {
        let _guard = self.admit().await?;
        let pause = self.pause.lock().unwrap().take();
        if let Some(pause) = pause {
            let _ = pause.await;
        }
        self.inner.create_run(user, request).await
    }

    async fn list_runs(&self, user: &UserId) -> Result<RunList, HarnessError> {
        self.inner.list_runs(user).await
    }

    async fn get_run(&self, user: &UserId, run_id: &RunId) -> Result<RunSummary, HarnessError> {
        self.inner.get_run(user, run_id).await
    }

    async fn events_after(
        &self,
        user: &UserId,
        run_id: &RunId,
        after: Option<u64>,
    ) -> Result<EventsPage, HarnessError> {
        self.inner.events_after(user, run_id, after).await
    }

    async fn post_message(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessError> {
        let _guard = self.admit().await?;
        self.inner.post_message(user, run_id, request).await
    }

    async fn stop_run(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessError> {
        let _guard = self.admit().await?;
        self.inner.stop_run(user, run_id, request).await
    }

    async fn respond_approval(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessError> {
        let _guard = self.admit().await?;
        self.inner
            .respond_approval(user, approval_id, request)
            .await
    }

    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<EventCommitted> {
        self.inner.subscribe()
    }
}

/// Binds the per-user socket, starts the delivery worker, and serves the local router
/// with the service identity until the shutdown signal resolves. The serving future owns
/// the shutdown path and the database lock: it is awaited to completion, never dropped.
/// When the signal fires, the socket stops accepting, the outbox is drained, the adapter
/// followers are awaited, and the delivery worker is terminated while the lock is still
/// held; the lock guard drops only when this function returns.
pub async fn serve_core_on_socket(
    config: DaemonConfig,
    core: Arc<HarnessCore>,
    adapter: Option<Arc<T3Orchestrator>>,
    // Held for the daemon's lifetime; released when this function returns.
    database_lock: DatabaseLock,
    shutdown: ShutdownSignal,
    deadline: Duration,
) -> Result<(), Error> {
    // Bind before the delivery worker exists: a bind failure leaves no task behind.
    let listener = UnixListener::bind(&config.socket_path)?;
    let worker = spawn_delivery_worker(core.clone());
    eprintln!(
        "arca-harnessd listening on {}",
        config.socket_path.display()
    );
    // The router sees the admission gate, not the raw core: reads pass through, and a
    // mutation admitted before the gate closed is waited for at shutdown.
    let gate = Arc::new(AdmissionGate {
        inner: core.clone(),
        closed: AtomicBool::new(false),
        in_flight: AtomicUsize::new(0),
        pause: std::sync::Mutex::new(None),
    });
    let service: Arc<dyn HarnessService> = gate.clone();
    let identity = ServiceIdentity {
        issuer: config.issuer.clone(),
        user_id: UserId(config.user_id.clone()),
    };
    // The serving future owns the accept loop; aborting it at shutdown stops accepting
    // and drops the listener. The per-connection tasks die with the process on the
    // fail-closed path, and close on their own once their runs go terminal otherwise.
    let mut server =
        tokio::spawn(async move { serve_unix(listener, local_router(service, identity)).await });

    let serve_result = tokio::select! {
        served = &mut server => {
            // The accept loop failed on its own; shut down and report the error. A
            // cancelled accept loop is not an error.
            match served {
                Ok(result) => result.map_err(Error::from),
                Err(join_error) if join_error.is_cancelled() => Ok(()),
                Err(error) => Err(Error::Io(std::io::Error::other(error.to_string()))),
            }
        }
        _ = shutdown => {
            eprintln!("arca-harnessd shutdown signal received; no longer accepting");
            server.abort();
            let _ = (&mut server).await;
            Ok(())
        }
    };
    eprintln!("arca-harnessd shutting down");
    match stop_delivery(&core, adapter.as_ref(), worker, Some(&gate), deadline).await {
        Ok(()) => {
            database_lock.release();
            serve_result
        }
        Err(error @ Error::ShutdownDeadlineExceeded) => {
            // The database lock must stay held past this point: keep the lock file
            // handle open (the kernel drops the flock only when the process and all of
            // its threads are gone) and hand the typed error to the caller, which must
            // exit the process immediately.
            std::mem::forget(database_lock);
            eprintln!("arca-harnessd: {error}");
            Err(error)
        }
        Err(error) => {
            database_lock.release();
            Err(error)
        }
    }
}

pub fn build_project_map(config: &DaemonConfig) -> Result<ProjectMap, Error> {
    let mut entries = HashMap::new();
    for project in &config.projects {
        let Some(t3_project_id) = &project.t3_project_id else {
            return Err(Error::Config(format!(
                "project {} requires t3ProjectId while the t3 section is configured",
                project.id
            )));
        };
        let Some(model) = &project.model else {
            return Err(Error::Config(format!(
                "project {} requires model while the t3 section is configured",
                project.id
            )));
        };
        let Some(runtime_mode) = project.runtime_mode else {
            return Err(Error::Config(format!(
                "project {} requires runtimeMode while the t3 section is configured",
                project.id
            )));
        };
        entries.insert(
            ProjectId(project.id.clone()),
            ProjectEntry {
                t3_project_id: arca_t3::ProjectId::new(t3_project_id.clone()),
                model_selection: model_selection(model),
                runtime_mode,
                test_commands: project.test_commands.clone(),
            },
        );
    }
    Ok(ProjectMap::new(entries))
}

fn model_selection(model: &ModelConfig) -> ModelSelection {
    ModelSelection {
        instance_id: ProviderInstanceId::new(model.instance_id.clone()),
        model: model.model.clone(),
        options: model.options.clone(),
    }
}
