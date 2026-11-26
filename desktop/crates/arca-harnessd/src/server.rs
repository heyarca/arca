//! Serving: bind the validated loopback address, open the core with the system clock, and
//! serve until SIGTERM or SIGINT. axum's graceful shutdown lets in-flight requests finish
//! before the process exits.

use std::sync::Arc;

use arca_harness::HarnessCore;
use arca_harness::clock::SystemClock;
use arca_harness::executor::ActionExecutor;
use arca_harness::orchestrator::OrchestratorPort;
use arca_harness::policy::ProjectPolicy;
use arca_harness_api::{Authenticator, HarnessService, UserId};
use arca_harness_http::router;
use tokio::net::TcpListener;

use crate::Error;
use crate::config::DaemonConfig;
use crate::policy::ConfigProjectPolicy;

/// Binds the config address and serves until shutdown.
pub async fn run_with(
    config: DaemonConfig,
    orchestrator: Arc<dyn OrchestratorPort>,
    executor: Arc<dyn ActionExecutor>,
    authenticator: Arc<dyn Authenticator>,
) -> Result<(), Error> {
    let listener = bind_listener(&config).await?;
    serve_with(&config, listener, orchestrator, executor, authenticator).await
}

pub async fn bind_listener(config: &DaemonConfig) -> Result<TcpListener, Error> {
    let listener = TcpListener::bind(config.bind).await?;
    Ok(listener)
}

/// Opens the core on the config database with the policy built from the configured user
/// and projects, and serves the bound listener.
pub async fn serve_with(
    config: &DaemonConfig,
    listener: TcpListener,
    orchestrator: Arc<dyn OrchestratorPort>,
    executor: Arc<dyn ActionExecutor>,
    authenticator: Arc<dyn Authenticator>,
) -> Result<(), Error> {
    let policy: Arc<dyn ProjectPolicy> = Arc::new(ConfigProjectPolicy::new(
        UserId(config.user_id.clone()),
        config.projects.clone(),
    ));
    let core = HarnessCore::open(
        &config.database_path,
        orchestrator,
        executor,
        Arc::new(SystemClock),
        policy,
    )
    .await?;
    core.spawn_delivery_worker();
    serve_core(listener, core, authenticator).await
}

/// Serves an already-open core on an already-bound listener. Exposed for tests and for a
/// future T3 adapter that attaches to the same core before the API starts.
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
