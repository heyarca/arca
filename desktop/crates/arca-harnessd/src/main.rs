//! The arca-harnessd binary: `arca-harnessd --config <path>`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use arca_harnessd::config::{DaemonConfig, T3AuthKind};
use arca_harnessd::executor::DisabledExecutor;
use arca_harnessd::secret::load_or_create_t3_secret;
use arca_harnessd::{Error, ShutdownSignal, serve_t3_with, shutdown_signal};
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
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--desktop-chat")) {
        return arca_harnessd::desktop_chat::serve(std::env::args_os().skip(2).collect()).await;
    }
    let path = config_path()?;
    let config = DaemonConfig::load(&path)?;
    let Some(t3) = &config.t3 else {
        return Err(Error::T3NotConfigured);
    };
    let secret = match &t3.auth.secret_file {
        Some(path) => {
            let token = std::fs::read_to_string(path).map_err(|error| {
                Error::Config(format!(
                    "cannot read the t3 secret file {}: {error}",
                    path.display()
                ))
            })?;
            let token = token.trim();
            if token.is_empty() {
                return Err(Error::Config(format!(
                    "the t3 secret file {} must not be empty",
                    path.display()
                )));
            }
            token.to_owned()
        }
        None => load_or_create_t3_secret(&config.user_id)?
            .expose()
            .to_owned(),
    };
    let auth = match t3.auth.kind {
        T3AuthKind::Bearer => T3Auth::Bearer(secret),
        T3AuthKind::WsTicket => T3Auth::WsTicket(secret),
    };
    let shutdown: ShutdownSignal = Box::pin(shutdown_signal());
    let deadline = Duration::from_millis(config.worker_deadline_ms);
    serve_t3_with(config, auth, Arc::new(DisabledExecutor), shutdown, deadline).await
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error::ShutdownDeadlineExceeded) => {
            // The lock file handle stays open until this process is gone, so the kernel
            // releases the flock only after every thread has died; the claim recovers by
            // lease on the next start.
            eprintln!(
                "arca-harnessd: {}",
                arca_harnessd::Error::ShutdownDeadlineExceeded
            );
            std::process::exit(1);
        }
        Err(error) => {
            // Serve leaked the lock guard on the fail-closed shutdown path, so the
            // flock stays held until this process is gone regardless of the exit code.
            eprintln!("arca-harnessd: {error}");
            ExitCode::FAILURE
        }
    }
}
