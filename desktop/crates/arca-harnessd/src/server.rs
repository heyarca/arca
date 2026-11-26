//! Serving: bind the validated loopback address, open the core with the system clock and
//! the T3 adapter, and serve until SIGTERM or SIGINT. axum's graceful shutdown lets
//! in-flight requests finish before the process exits.

use std::collections::HashMap;
use std::sync::Arc;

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
/// attach the adapter to the core, spawn the delivery worker, prepare the per-user Unix
/// socket location, and serve until shutdown.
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
    serve_core_on_socket(config, core, database_lock).await
}

/// Spawns the delivery worker, prepares the per-user socket location, and serves the local
/// router with the service identity until shutdown. The caller holds the database lock for
/// the daemon's lifetime; exposed for hosts that hold the core handle (for an adapter that
/// attaches before serving, and for tests).
pub async fn serve_core_on_socket(
    config: DaemonConfig,
    core: Arc<HarnessCore>,
    // Held for the daemon's lifetime; the lock itself is never used again.
    _database_lock: DatabaseLock,
) -> Result<(), Error> {
    core.spawn_delivery_worker();
    let listener = UnixListener::bind(&config.socket_path)?;
    eprintln!(
        "arca-harnessd listening on {}",
        config.socket_path.display()
    );
    let service: Arc<dyn HarnessService> = core;
    let identity = ServiceIdentity {
        issuer: config.issuer.clone(),
        user_id: UserId(config.user_id.clone()),
    };
    let served = serve_unix(listener, local_router(service, identity)).await;
    eprintln!("arca-harnessd shutting down");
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
