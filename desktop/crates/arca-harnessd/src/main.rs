//! The arca-harnessd binary: `arca-harnessd --config <path>`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use arca_harness::orchestrator::OrchestratorPort;
use arca_harness_api::UserId;
use arca_harnessd::auth::LocalAuthenticator;
use arca_harnessd::config::DaemonConfig;
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::secret::load_or_create_caller_secret;
use arca_harnessd::{Error, run_with};

fn config_path() -> Result<PathBuf, Error> {
    let mut args = std::env::args_os();
    args.next();
    let mut path = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--config") => {
                let value = args
                    .next()
                    .ok_or_else(|| Error::Config("--config requires a file path".into()))?;
                path = Some(PathBuf::from(value));
            }
            _ => {
                return Err(Error::Config(format!(
                    "unknown argument: {}; usage: arca-harnessd --config <path>",
                    arg.to_string_lossy()
                )));
            }
        }
    }
    path.ok_or_else(|| Error::Config("usage: arca-harnessd --config <path>".into()))
}

/// Resolves the orchestrator from the t3 section. The real wiring is
/// `arca_harness_t3::T3Orchestrator::connect(t3.url, secret, projects, cursors)` followed by
/// `attach(core)`; it lands with the arca-harness-t3 adapter.
fn build_orchestrator(config: &DaemonConfig) -> Result<Arc<dyn OrchestratorPort>, Error> {
    if config.t3.is_none() {
        return Err(Error::T3NotConfigured);
    }
    Err(Error::T3AdapterNotBuilt)
}

async fn run() -> Result<(), Error> {
    let path = config_path()?;
    let config = DaemonConfig::load(&path)?;
    let orchestrator = build_orchestrator(&config)?;
    let secret = load_or_create_caller_secret(&config.user_id)?;
    let authenticator = Arc::new(LocalAuthenticator::new(
        UserId(config.user_id.clone()),
        secret,
    ));
    run_with(
        config,
        orchestrator,
        Arc::new(DisabledExecutor),
        authenticator,
    )
    .await
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arca-harnessd: {error}");
            ExitCode::FAILURE
        }
    }
}
