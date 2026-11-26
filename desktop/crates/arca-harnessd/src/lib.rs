//! arca-harnessd: the per-user Harness v3 service (docs/architecture/v3/ARCHITECTURE.md
//! section 1). One process per macOS user or host, loopback only, with its own SQLite WAL
//! database. The binary reads a JSON config file, authenticates local callers with a
//! Keychain-backed bearer secret, and serves the arca-harness-http router until SIGTERM or
//! SIGINT.

pub mod auth;
pub mod config;
pub mod executor;
pub mod policy;
pub mod secret;
pub mod server;

pub use auth::LocalAuthenticator;
pub use config::DaemonConfig;
pub use executor::DisabledExecutor;
pub use policy::ConfigProjectPolicy;
pub use secret::CallerSecret;
pub use server::{bind_listener, run_with, serve_core, serve_with};

/// Every failure the daemon reports at startup or while serving.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("local secret store failed: {0}")]
    SecretSource(String),
    #[error("the t3 section is missing; the harness serves nothing without an orchestrator")]
    T3NotConfigured,
    #[error("the t3 adapter is not built; wire arca-harness-t3 before starting the daemon")]
    T3AdapterNotBuilt,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Core(#[from] arca_harness_api::HarnessError),
}
