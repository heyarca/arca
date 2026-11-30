//! Serving: bind the validated loopback address, open the core with the system clock and
//! the T3 adapter, and serve until SIGTERM or SIGINT. axum's graceful shutdown lets
//! in-flight requests finish before the process exits.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::executor::ActionExecutor;
use arca_harness::policy::ProjectPolicy;
use futures_util::future::FutureExt;
use std::future::Future;
use std::pin::Pin;

use arca_harness_api::{
    ApprovalId, ApprovalRespondRequest, ApprovalSummary, Authenticator, CreateRunRequest,
    EventCommitted, EventsPage, HarnessError, HarnessService, PostMessageRequest, ProjectId, RunId,
    RunList, RunSummary, ServiceIdentity, StopRunRequest, UserId,
};
use arca_harness_http::{local_router, serve_unix};
use arca_harness_t3::{ProjectEntry, ProjectMap, T3Orchestrator};
use arca_t3::{ModelSelection, ProviderInstanceId, T3Auth};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use tokio::net::{TcpSocket, UnixListener};

use crate::Error;
use crate::auth::CallerAuthenticator;
use crate::config::{DaemonConfig, ModelConfig};
use crate::lock::DatabaseLock;
use crate::policy::ConfigProjectPolicy;
use crate::secret::CallerSecret;
use crate::secret::load_caller_secret;
use crate::socket::prepare_socket_path;
use crate::tcp::tcp_router_with_routes;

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

/// The listen backlog of the tcp endpoint.
const ACCEPT_BACKLOG: u32 = 1024;

/// One reserved loopback TCP endpoint, the authenticator of its callers, and the
/// caller secret that answers its challenge proofs. The socket is bound and held but
/// not listening: [`serve_core`] starts the listener, so a client never reaches a port
/// that is not yet serving HTTP.
pub struct TcpEndpoint {
    pub socket: TcpSocket,
    pub authenticator: Arc<dyn Authenticator>,
    pub secret: CallerSecret,
}

/// A bound but not listening socket for one loopback address; a bind failure means
/// another process owns the address, and the error names it.
fn reserve_tcp_socket(addr: SocketAddr) -> Result<TcpSocket, Error> {
    let socket = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4(),
        SocketAddr::V6(_) => TcpSocket::new_v6(),
    }
    .map_err(|error| Error::TcpBind {
        addr,
        source: error,
    })?;
    socket.bind(addr).map_err(|error| Error::TcpBind {
        addr,
        source: error,
    })?;
    Ok(socket)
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
    // The tcp endpoint binds before the database lock, so a port another process holds
    // stops the start before anything on disk is opened or recovered.
    let tcp_listeners = bind_tcp_listeners(&config).await?;
    // The single-writer lock is the authoritative guard: even if the socket check races,
    // a second process cannot open the database for writing.
    let database_lock = DatabaseLock::acquire(&config.database_path)?;
    // The caller secret loads after the lock, so simultaneous first runs serialize and
    // one Keychain item is created and never overwritten. The early bind above stays.
    let caller_secret = (!tcp_listeners.is_empty())
        .then(|| {
            load_caller_secret(
                config
                    .auth
                    .as_ref()
                    .and_then(|auth| auth.caller_secret_file.as_deref()),
                &config.user_id,
            )
        })
        .transpose()?;
    let tcp = match caller_secret {
        Some(secret) => tcp_endpoints(tcp_listeners, secret, &config.user_id),
        None => Vec::new(),
    };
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
    serve_core(
        config,
        core,
        Some(orchestrator),
        tcp,
        database_lock,
        shutdown,
        deadline,
    )
    .await
}

/// Binds the configured loopback tcp endpoint and its caller authenticator. The listen
/// address was validated as loopback with the config; a bind failure means another
/// process owns the port, and the error names the address.
/// The other loopback address family on the same port, so neither family can be
/// squatted while the endpoint serves.
fn sibling_loopback(addr: SocketAddr) -> SocketAddr {
    match addr {
        SocketAddr::V4(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), addr.port()),
        SocketAddr::V6(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), addr.port()),
    }
}

/// Binds the configured loopback endpoint and the other loopback family on the same
/// port, before the database is opened: a bind failure means another process owns the
/// port, and the error names the address.
/// Reserves the configured loopback endpoint and the other loopback family on the same
/// port, before the database is opened: a bind failure means another process owns the
/// port, and the error names the address. The sockets listen only in [`serve_core`].
async fn bind_tcp_listeners(config: &DaemonConfig) -> Result<Vec<TcpSocket>, Error> {
    let Some(tcp) = &config.tcp else {
        return Ok(Vec::new());
    };
    let mut sockets = vec![reserve_tcp_socket(tcp.listen)?];
    let sibling = sibling_loopback(tcp.listen);
    match reserve_tcp_socket(sibling) {
        Ok(socket) => sockets.push(socket),
        Err(Error::TcpBind { addr, source }) if source.kind() == ErrorKind::AddrInUse => {
            return Err(Error::TcpBind { addr, source });
        }
        Err(Error::TcpBind { source, .. }) if source.kind() == ErrorKind::AddrNotAvailable => {
            eprintln!(
                "arca-harnessd: the host has no {sibling} loopback; the tcp endpoint serves the configured family only"
            );
        }
        Err(error) => return Err(error),
    }
    Ok(sockets)
}

/// Attaches the caller secret and its authenticator to the bound listeners. The secret
/// is loaded after the database lock, so two simultaneous first runs serialize on the
/// lock and the Keychain item is created exactly once, never overwritten.
fn tcp_endpoints(sockets: Vec<TcpSocket>, secret: CallerSecret, user_id: &str) -> Vec<TcpEndpoint> {
    let authenticator: Arc<dyn Authenticator> = Arc::new(CallerAuthenticator::new(
        UserId(user_id.to_owned()),
        secret.clone(),
    ));
    sockets
        .into_iter()
        .map(|socket| TcpEndpoint {
            socket,
            authenticator: Arc::clone(&authenticator),
            secret: secret.clone(),
        })
        .collect()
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

/// Stops delivery in order inside one deadline: the producers first (the admission gate
/// closes, in-flight admitted mutations and core-spawned mutation tasks settle, and the
/// outbox drains), then the delivery worker finishes its current pass - an in-flight RPC
/// and its receipt transaction always commit - and is joined, then the adapter followers
/// confirm they stopped. Every step runs even after an earlier step failed, and the
/// first error is kept: an outbox drain error does not return before the worker is
/// joined and the followers are checked. The worker is never aborted mid-RPC. When the
/// deadline passes or the followers cannot confirm they stopped,
/// [`Error::ShutdownDeadlineExceeded`] is returned. On any error the caller must exit
/// the process without releasing the database lock (the kernel drops the flock only
/// after every thread is gone), and a claim left in flight recovers by lease on the
/// next start, where the same stable command id re-dispatches idempotently.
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
    let stop = async {
        if let Some(gate) = gate {
            gate.close();
            gate.wait_quiet().await;
        }
        // Mutations detached from their HTTP callers (approval claims and executions)
        // keep a core-tracked slot until their final commit; none of them may survive
        // the lock hand-over.
        core.wait_for_tasks().await;
        finish_stop(core.wait_for_outbox(), handle, adapter).await
    };
    match tokio::time::timeout(deadline, stop).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(error),
        Err(_) => {
            delivery_still_in_flight(&deadline);
            Err(Error::ShutdownDeadlineExceeded)
        }
    }
}

fn delivery_still_in_flight(deadline: &Duration) {
    eprintln!(
        "arca-harnessd: delivery still in flight after {deadline:?}; the claim is left for lease recovery and re-dispatches on the next start"
    );
}

/// The post-drain half of [`stop_delivery`], inside the caller's one shutdown deadline:
/// records the drain result, then joins the delivery worker, checks the adapter
/// followers, and decides the result - the drain error first, then a join failure, then
/// unconfirmed followers. Every step runs even after an earlier step failed, so a drain
/// error never returns before the worker is joined and the followers are checked. The
/// join and the follower check sit inside the caller's deadline; they never get a
/// second one. Private so tests can drive it with a controlled drain future and a held
/// worker.
async fn finish_stop(
    drain: impl Future<Output = Result<(), HarnessError>>,
    handle: tokio::task::JoinHandle<()>,
    adapter: Option<&Arc<T3Orchestrator>>,
) -> Result<(), Error> {
    let mut first_error: Option<Error> = None;
    if let Err(error) = drain.await {
        first_error = Some(error.into());
    }
    if let Err(join_error) = handle.await
        && first_error.is_none()
    {
        first_error = Some(Error::Core(HarnessError::Internal(format!(
            "delivery worker join failed: {join_error}"
        ))));
    }
    if let Some(adapter) = adapter
        && !adapter.wait_idle().await
    {
        eprintln!("arca-harnessd: adapter followers did not confirm shutdown; failing closed");
        if first_error.is_none() {
            first_error = Some(Error::ShutdownDeadlineExceeded);
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// The gate state: whether the gate is closed and how many admitted mutations are in
/// flight change together under one mutex, so a close and a concurrent admission
/// cannot miss each other.
#[derive(Default)]
struct AdmissionState {
    closed: bool,
    in_flight: usize,
}

/// Wraps the core handed to the router. Reads pass through; mutating calls are counted
/// as in flight until they return and are refused with `Unavailable` once shutdown has
/// closed the gate, so no database write can begin after the shutdown deadline starts.
pub struct AdmissionGate {
    inner: Arc<HarnessCore>,
    state: std::sync::Mutex<AdmissionState>,
    /// Notified whenever the in-flight count reaches zero.
    quiet: tokio::sync::Notify,
    pause: std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
}

impl AdmissionGate {
    /// Wraps the core served by [`serve_core_on_socket`]; hosts that drive the serving
    /// future themselves construct the same gate so tests can exercise admission.
    pub fn new(inner: Arc<HarnessCore>) -> Self {
        Self {
            inner,
            state: std::sync::Mutex::new(AdmissionState::default()),
            quiet: tokio::sync::Notify::new(),
            pause: std::sync::Mutex::new(None),
        }
    }
}

/// Decrements the in-flight count on drop, so every admitted mutation is counted
/// exactly until its future returns.
struct InFlightGuard<'a> {
    gate: &'a AdmissionGate,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap();
        state.in_flight -= 1;
        if state.in_flight == 0 {
            self.gate.quiet.notify_waiters();
        }
    }
}

impl AdmissionGate {
    /// Registers one admitted mutation unless the gate is closed. The check and the
    /// increment are one step under the state mutex, so a mutation admitted in a race
    /// with [`AdmissionGate::close`] is counted and waited for at shutdown instead of
    /// being missed.
    fn admit(&self) -> Result<InFlightGuard<'_>, HarnessError> {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return Err(HarnessError::Unavailable(
                "the daemon is shutting down".into(),
            ));
        }
        state.in_flight += 1;
        Ok(InFlightGuard { gate: self })
    }

    pub fn close(&self) {
        self.state.lock().unwrap().closed = true;
    }

    /// Resolves once no admitted mutation is in flight.
    pub async fn wait_quiet(&self) {
        loop {
            let notified = self.quiet.notified();
            if self.state.lock().unwrap().in_flight == 0 {
                return;
            }
            notified.await;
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
        let _guard = self.admit()?;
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
        let _guard = self.admit()?;
        self.inner.post_message(user, run_id, request).await
    }

    async fn stop_run(
        &self,
        user: &UserId,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessError> {
        let _guard = self.admit()?;
        self.inner.stop_run(user, run_id, request).await
    }

    async fn respond_approval(
        &self,
        user: &UserId,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessError> {
        let _guard = self.admit()?;
        self.inner
            .respond_approval(user, approval_id, request)
            .await
    }

    fn subscribe(&self) -> tokio::sync::broadcast::Receiver<EventCommitted> {
        self.inner.subscribe()
    }
}

/// Binds the per-user socket, starts the delivery worker, and serves the local router on
/// the socket and, when configured, the bearer-authenticated tcp router on the already
/// bound loopback listener, until the shutdown signal resolves. Both listeners share one
/// admission gate over the core. The serving future owns the shutdown path and the
/// database lock: it is awaited to completion, never dropped. When the signal fires,
/// both listeners stop accepting, the outbox is drained, the adapter followers are
/// awaited, and the delivery worker is terminated while the lock is still held; the
/// lock guard drops only when this function returns.
pub async fn serve_core(
    config: DaemonConfig,
    core: Arc<HarnessCore>,
    adapter: Option<Arc<T3Orchestrator>>,
    tcp: Vec<TcpEndpoint>,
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
        state: std::sync::Mutex::new(AdmissionState::default()),
        quiet: tokio::sync::Notify::new(),
        pause: std::sync::Mutex::new(None),
    });
    let service: Arc<dyn HarnessService> = gate.clone();
    let identity = ServiceIdentity {
        issuer: config.issuer.clone(),
        user_id: UserId(config.user_id.clone()),
    };
    // The serving futures own the accept loops; aborting them at shutdown stops
    // accepting and drops the listeners. The per-connection tasks die with the process
    // on the fail-closed path, and close on their own once their runs go terminal
    // otherwise. Every branch aborts every loop, so no accept task can survive with a
    // listener still open.
    let connectors = crate::connectors::router(
        config.database_path.with_file_name("brain.sqlite3"),
        &config.user_id,
    );
    let mut unix_server = tokio::spawn({
        let service = Arc::clone(&service);
        let identity = identity.clone();
        let connectors = connectors.clone();
        async move { serve_unix(listener, local_router(service, identity).merge(connectors)).await }
    });
    let mut tcp_server: Vec<tokio::task::JoinHandle<std::io::Result<()>>> = Vec::new();
    for endpoint in tcp {
        if let Ok(address) = endpoint.socket.local_addr() {
            eprintln!("arca-harnessd tcp listening on {address}");
        }
        // The port was held since startup; the listener opens here, so a client never
        // reaches a port that is not yet serving HTTP.
        let listener = endpoint.socket.listen(ACCEPT_BACKLOG)?;
        let router = tcp_router_with_routes(
            Arc::clone(&service),
            endpoint.authenticator,
            identity.clone(),
            endpoint.secret,
            connectors.clone(),
        );
        tcp_server.push(tokio::spawn(async move {
            arca_harness_http::serve(listener, router).await
        }));
    }

    let serve_result = tokio::select! {
        served = &mut unix_server => {
            for handle in tcp_server.drain(..) {
                handle.abort();
                let _ = handle.await;
            }
            accept_loop_outcome(served)
        }
        index = any_tcp_loop_ended(&mut tcp_server) => {
            unix_server.abort();
            let _ = (&mut unix_server).await;
            let ended = tcp_server.swap_remove(index);
            for handle in tcp_server.drain(..) {
                handle.abort();
                let _ = handle.await;
            }
            accept_loop_outcome(ended.await)
        }
        _ = shutdown => {
            eprintln!("arca-harnessd shutdown signal received; no longer accepting");
            unix_server.abort();
            let _ = (&mut unix_server).await;
            for handle in tcp_server.drain(..) {
                handle.abort();
                let _ = handle.await;
            }
            Ok(())
        }
    };
    eprintln!("arca-harnessd shutting down");
    match stop_delivery(&core, adapter.as_ref(), worker, Some(&gate), deadline).await {
        Ok(()) => {
            database_lock.release();
            serve_result
        }
        Err(error) => {
            // Fail closed: a deadline, an unconfirmed follower, or any step error leaves
            // writer quiescence unproven, so the lock file handle stays open (the kernel
            // drops the flock only when the process and all of its threads are gone) and
            // the caller must exit the process immediately.
            std::mem::forget(database_lock);
            eprintln!("arca-harnessd: {error}");
            Err(error)
        }
    }
}

/// Resolves with the index of the tcp accept loop that ended; the handle stays in
/// place, so the caller can still await its outcome or abort every loop at shutdown.
/// Polling never mutates the loops, so a lost select race cannot leave a handle
/// detached with its listener still open.
async fn any_tcp_loop_ended(loops: &mut [tokio::task::JoinHandle<std::io::Result<()>>]) -> usize {
    std::future::poll_fn(|cx| {
        for (index, handle) in loops.iter_mut().enumerate() {
            if handle.poll_unpin(cx).is_ready() {
                return Poll::Ready(index);
            }
        }
        Poll::Pending
    })
    .await
}

/// An accept loop that ended on its own is an error; a cancelled loop is a shutdown.
fn accept_loop_outcome(
    served: Result<std::io::Result<()>, tokio::task::JoinError>,
) -> Result<(), Error> {
    match served {
        Ok(result) => result.map_err(Error::from),
        Err(join_error) if join_error.is_cancelled() => Ok(()),
        Err(error) => Err(Error::Io(std::io::Error::other(error.to_string()))),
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

#[cfg(test)]
mod bounded_waits {
    use std::time::Duration;

    /// The bound of every unit-test signal wait: a wedged scenario must fail with a
    /// message naming the signal instead of hanging the test binary.
    pub(super) const SIGNAL_BOUND: Duration = Duration::from_secs(300);

    /// Waits for a test signal inside `bound`; a wait that outlives it panics with the
    /// signal name.
    pub(super) async fn wait_for_signal<T>(
        signal: impl std::future::Future<Output = T>,
        bound: Duration,
        what: &str,
    ) -> T {
        match tokio::time::timeout(bound, signal).await {
            Ok(value) => value,
            Err(_) => panic!("the test never saw {what} within {bound:?}"),
        }
    }
}

#[cfg(test)]
mod finish_stop_tests {
    use super::*;

    use std::task::{Context, Poll};

    use bounded_waits::{SIGNAL_BOUND, wait_for_signal};
    use futures_util::future::FutureExt;

    /// A drain future that errors only when the test permits it, and signals the moment
    /// its result is handed over: after the signal the stop decision runs on a consumed
    /// drain error, with no timing dependence on the core's drain loop.
    struct GatedDrain {
        permit_rx: tokio::sync::oneshot::Receiver<()>,
        consumed_tx: Option<tokio::sync::oneshot::Sender<()>>,
    }

    impl Future for GatedDrain {
        type Output = Result<(), HarnessError>;

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            match self.permit_rx.poll_unpin(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(_) => {
                    if let Some(consumed) = self.consumed_tx.take() {
                        let _ = consumed.send(());
                    }
                    Poll::Ready(Err(HarnessError::Internal(
                        "outbox delivery did not settle".into(),
                    )))
                }
            }
        }
    }

    /// A worker-shaped task the test holds: its join resolves only when released.
    fn held_worker() -> (
        tokio::task::JoinHandle<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let handle = tokio::spawn(async move {
            let _ = release_rx.await;
        });
        (handle, release_tx)
    }

    /// The stop stays pending past the consumed drain error while the worker is held,
    /// and returns the drain error only after the worker's release let the join finish.
    /// With the join removed, the stop finishes inside the drain consumption and the
    /// pending probe fails.
    #[tokio::test]
    async fn finish_stop_joins_the_worker_past_the_consumed_drain_error() {
        let (permit_tx, permit_rx) = tokio::sync::oneshot::channel();
        let (consumed_tx, consumed_rx) = tokio::sync::oneshot::channel();
        let (handle, release_tx) = held_worker();
        let stop = tokio::spawn(finish_stop(
            GatedDrain {
                permit_rx,
                consumed_tx: Some(consumed_tx),
            },
            handle,
            None,
        ));

        permit_tx.send(()).unwrap();
        wait_for_signal(
            consumed_rx,
            SIGNAL_BOUND,
            "the controlled drain to hand over its error",
        )
        .await
        .unwrap();
        // The held worker cannot finish until it is released, so the stop task is
        // necessarily still pending here.
        assert!(
            !stop.is_finished(),
            "the stop finished while the worker was still held past the drain error"
        );

        release_tx.send(()).unwrap();
        let error = wait_for_signal(stop, SIGNAL_BOUND, "the stop to decide after the release")
            .await
            .unwrap()
            .unwrap_err();
        assert!(
            matches!(&error, Error::Core(HarnessError::Internal(message)) if message.contains("did not settle")),
            "{error}"
        );
    }

    /// The held worker never released: the join sits inside the caller's one deadline,
    /// and the deadline expiry is what reports ShutdownDeadlineExceeded, not the drain
    /// error and not success. The timeout here plays the caller role of
    /// [`stop_delivery`], whose single deadline wraps the whole stop.
    #[tokio::test]
    async fn finish_stop_reports_the_deadline_when_the_worker_is_never_released() {
        let (permit_tx, permit_rx) = tokio::sync::oneshot::channel();
        let (consumed_tx, consumed_rx) = tokio::sync::oneshot::channel();
        let (handle, _release_tx) = held_worker();
        let stop = tokio::spawn(tokio::time::timeout(
            Duration::from_millis(200),
            finish_stop(
                GatedDrain {
                    permit_rx,
                    consumed_tx: Some(consumed_tx),
                },
                handle,
                None,
            ),
        ));

        permit_tx.send(()).unwrap();
        wait_for_signal(
            consumed_rx,
            SIGNAL_BOUND,
            "the controlled drain to hand over its error",
        )
        .await
        .unwrap();
        assert!(
            !stop.is_finished(),
            "the stop finished while the worker was still held past the drain error"
        );

        let result = wait_for_signal(stop, SIGNAL_BOUND, "the deadline expiry")
            .await
            .unwrap();
        assert!(
            result.is_err(),
            "finish_stop finished without the held worker; expected the deadline expiry"
        );
    }
}

#[cfg(test)]
mod admission_gate_tests {
    use super::*;

    use crate::server::bounded_waits::{SIGNAL_BOUND, wait_for_signal};
    use arca_harness::clock::SystemClock;
    use arca_harness::orchestrator::FakeOrchestrator;
    use arca_harness_api::IdempotencyKey;

    use crate::executor::DisabledExecutor;

    fn test_policy(repo: &std::path::Path) -> Arc<ConfigProjectPolicy> {
        Arc::new(ConfigProjectPolicy::new(
            UserId("user-1".into()),
            vec![crate::config::ProjectConfig {
                id: "p1".into(),
                repo_path: repo.to_path_buf(),
                t3_project_id: None,
                model: None,
                runtime_mode: None,
                base_ref: None,
                test_commands: Vec::new(),
            }],
        ))
    }

    /// An admitted mutation parked inside its handler keeps wait_quiet pending, and
    /// quiet is reported only after its guard dropped. The park uses the gate's own
    /// pause hook, so the parked mutation is observed through the state mutex.
    #[tokio::test]
    async fn wait_quiet_waits_for_an_admitted_mutation_parked_in_its_handler() {
        let dir = tempfile::tempdir().unwrap();
        let core = HarnessCore::open(
            &dir.path().join("harness.db"),
            Arc::new(FakeOrchestrator::new()),
            Arc::new(DisabledExecutor),
            Arc::new(SystemClock),
            test_policy(dir.path()),
        )
        .await
        .unwrap();
        let (pause_tx, pause_rx) = tokio::sync::oneshot::channel();
        let gate = Arc::new(AdmissionGate {
            inner: core.clone(),
            state: std::sync::Mutex::new(AdmissionState::default()),
            quiet: tokio::sync::Notify::new(),
            pause: std::sync::Mutex::new(Some(pause_rx)),
        });
        let handler = tokio::spawn({
            let gate = Arc::clone(&gate);
            async move {
                gate.create_run(
                    &UserId("user-1".into()),
                    CreateRunRequest {
                        project_id: ProjectId("p1".into()),
                        text: "parked in the gate".into(),
                        idempotency_key: IdempotencyKey("gate-parked-1".into()),
                    },
                )
                .await
            }
        });
        loop {
            if gate.state.lock().unwrap().in_flight == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        gate.close();
        let quiet = tokio::time::timeout(Duration::from_millis(300), gate.wait_quiet()).await;
        assert!(
            quiet.is_err(),
            "quiet was reported while an admitted mutation was parked"
        );
        pause_tx.send(()).unwrap();
        wait_for_signal(
            handler,
            SIGNAL_BOUND,
            "the parked mutation to return after the release",
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_quiet())
            .await
            .expect("quiet never settled after the admitted mutation returned");
    }
}
