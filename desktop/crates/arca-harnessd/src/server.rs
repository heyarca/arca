//! Serving: bind the validated loopback address, open the core with the system clock and
//! the T3 adapter, and serve until SIGTERM or SIGINT. axum's graceful shutdown lets
//! in-flight requests finish before the process exits.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::executor::ActionExecutor;
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::{HarnessService, ProjectId, ServiceIdentity, UserId};
use arca_harness_http::{local_router, serve_unix};
use arca_harness_t3::{ProjectEntry, ProjectMap, T3Orchestrator};
use arca_t3::{ModelSelection, ProviderInstanceId, T3Auth};
use tokio::net::UnixListener;

use crate::Error;
use crate::config::{DaemonConfig, ModelConfig};
use crate::lock::DatabaseLock;
use crate::policy::ConfigProjectPolicy;
use crate::socket::prepare_socket_path;

/// The full daemon path against a real T3: connect the adapter, open the core with it,
/// attach the adapter to the core, prepare the per-user Unix socket location, and serve
/// until shutdown.
pub async fn serve_t3_with(
    config: DaemonConfig,
    auth: T3Auth,
    executor: Arc<dyn ActionExecutor>,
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
    serve_core_on_socket(config, core, Some(orchestrator), database_lock).await
}

/// The daemon's own delivery worker, so shutdown can terminate and join it. The core's
/// spawn_delivery_worker is detached and cannot be stopped. Polling covers the private
/// delivery notification of the core worker.
pub fn spawn_delivery_worker(core: Arc<HarnessCore>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let delivered = core.deliver_pending().await.unwrap_or(0);
            if delivered == 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            } else {
                tokio::task::yield_now().await;
            }
        }
    })
}

/// Drains the outbox, waits for the adapter followers to finish, and terminates the
/// delivery worker. Runs while the caller still holds the database lock, so nothing
/// touches the database after the lock guard drops.
pub async fn stop_delivery(
    core: &Arc<HarnessCore>,
    adapter: Option<&Arc<T3Orchestrator>>,
    worker: tokio::task::JoinHandle<()>,
) {
    let _ = core.wait_for_outbox().await;
    if let Some(adapter) = adapter
        && !adapter.wait_idle().await
    {
        eprintln!("arca-harnessd: adapter followers did not stop within the shutdown budget");
    }
    worker.abort();
    let _ = worker.await;
}

/// Binds the per-user socket, starts the delivery worker, and serves the local router
/// with the service identity until shutdown. The caller holds the database lock for the
/// daemon's lifetime. When serving ends, the outbox is drained, the adapter followers are
/// awaited, and the delivery worker is terminated before this function returns and the
/// lock guard drops. Exposed for hosts that hold the core handle (for an adapter that
/// attaches before serving, and for tests).
pub async fn serve_core_on_socket(
    config: DaemonConfig,
    core: Arc<HarnessCore>,
    adapter: Option<Arc<T3Orchestrator>>,
    // Held for the daemon's lifetime; released when this function returns.
    database_lock: DatabaseLock,
) -> Result<(), Error> {
    // Bind before the delivery worker exists: a bind failure leaves no task behind.
    let listener = UnixListener::bind(&config.socket_path)?;
    let worker = spawn_delivery_worker(core.clone());
    eprintln!(
        "arca-harnessd listening on {}",
        config.socket_path.display()
    );
    let service: Arc<dyn HarnessService> = core.clone();
    let identity = ServiceIdentity {
        issuer: config.issuer.clone(),
        user_id: UserId(config.user_id.clone()),
    };
    let served = serve_unix(listener, local_router(service, identity)).await;
    eprintln!("arca-harnessd shutting down");
    stop_delivery(&core, adapter.as_ref(), worker).await;
    drop(database_lock);
    Ok(served?)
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
