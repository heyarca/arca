//! The arca-harnessd binary: `arca-harnessd --config <path>`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use arca_harness_api::UserId;
use arca_harnessd::auth::LocalAuthenticator;
use arca_harnessd::config::{DaemonConfig, T3AuthKind};
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::secret::{load_or_create_caller_secret, load_or_create_t3_secret};
use arca_harnessd::{Error, bind_listener, serve_t3_with};
use arca_t3::T3Auth;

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

async fn run() -> Result<(), Error> {
    let path = config_path()?;
    let config = DaemonConfig::load(&path)?;
    let Some(t3) = &config.t3 else {
        return Err(Error::T3NotConfigured);
    };
    let authenticator = Arc::new(LocalAuthenticator::new(
        UserId(config.user_id.clone()),
        load_or_create_caller_secret(&config.user_id)?,
    ));
    let secret = load_or_create_t3_secret(&config.user_id)?;
    let auth = match t3.auth.kind {
        T3AuthKind::Bearer => T3Auth::Bearer(secret.expose().to_owned()),
        T3AuthKind::WsTicket => T3Auth::WsTicket(secret.expose().to_owned()),
    };
    let listener = bind_listener(&config).await?;
    serve_t3_with(
        config,
        listener,
        auth,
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
