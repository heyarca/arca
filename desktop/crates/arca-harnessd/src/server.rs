//! Serving: bind the validated loopback address, open the core with the system clock and
//! the T3 adapter, and serve until SIGTERM or SIGINT. axum's graceful shutdown lets
//! in-flight requests finish before the process exits.

use std::collections::HashMap;
use std::sync::Arc;

use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::executor::ActionExecutor;
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::{Authenticator, HarnessService, ProjectId, UserId};
use arca_harness_http::router;
use arca_harness_t3::{ProjectEntry, ProjectMap, T3Orchestrator};
use arca_t3::{ModelSelection, ProviderInstanceId, T3Auth};
use tokio::net::TcpListener;

use crate::Error;
use crate::config::{DaemonConfig, ModelConfig};
use crate::policy::ConfigProjectPolicy;

pub async fn bind_listener(config: &DaemonConfig) -> Result<TcpListener, Error> {
    let listener = TcpListener::bind(config.bind).await?;
    Ok(listener)
}

/// The full daemon path against a real T3: connect the adapter, open the core with it,
/// attach the adapter to the core, spawn the delivery worker, and serve until shutdown.
pub async fn serve_t3_with(
    config: DaemonConfig,
    listener: TcpListener,
    auth: T3Auth,
    executor: Arc<dyn ActionExecutor>,
    authenticator: Arc<dyn Authenticator>,
) -> Result<(), Error> {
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
    core.spawn_delivery_worker();
    serve_core(listener, core, authenticator).await
}

fn build_project_map(config: &DaemonConfig) -> Result<ProjectMap, Error> {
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

/// Serves an already-open core on an already-bound listener. Exposed for tests that hold
/// the core handle.
pub async fn serve_core(
    listener: TcpListener,
    core: Arc<HarnessCore>,
    authenticator: Arc<dyn Authenticator>,
) -> Result<(), Error> {
    let service: Arc<dyn HarnessService> = core;
    let address = listener.local_addr()?;
    eprintln!("arca-harnessd listening on {address}");
    let result = axum::serve(listener, router(service, authenticator))
        .with_graceful_shutdown(shutdown_signal())
        .await;
    eprintln!("arca-harnessd shutting down");
    Ok(result?)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    tokio::select! {
        _ = terminate => {},
        _ = interrupt => {},
    }
}
