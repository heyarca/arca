//! arca-harnessd: the per-user Harness v3 service (docs/architecture/v3/ARCHITECTURE.md
//! section 1). One process per macOS user or host, loopback only, with its own SQLite WAL
//! database. The binary reads a JSON config file and serves the arca-harness-http router
//! on the peer-filtered Unix socket and, when configured, on the authenticated loopback
//! TCP endpoint, until SIGTERM or SIGINT.

pub mod auth;
pub mod config;
mod connectors;
pub mod desktop_chat;
pub mod executor;
pub mod lock;
pub mod policy;
pub mod secret;
pub mod server;
pub mod socket;
pub mod tcp;

pub use auth::CallerAuthenticator;
pub use config::DaemonConfig;
pub use executor::DisabledExecutor;
pub use lock::DatabaseLock;
pub use policy::ConfigProjectPolicy;
pub use secret::{CallerSecret, load_caller_secret};
pub use server::{
    AdmissionGate, DeliveryWorker, ShutdownSignal, TcpEndpoint, WORKER_DEADLINE, build_project_map,
    serve_core, serve_t3_with, shutdown_signal, spawn_delivery_worker, stop_delivery,
};
pub use socket::prepare_socket_path;
pub use tcp::verify_server_proof;

/// Every failure the daemon reports at startup or while serving.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("local secret store failed: {0}")]
    SecretSource(String),
    #[error("the per-user socket location is not safe: {0}")]
    Socket(String),
    #[error("cannot bind the tcp endpoint on {addr}: {source}")]
    TcpBind {
        addr: std::net::SocketAddr,
        source: std::io::Error,
    },
    #[error("the database is already in use: {0}")]
    Lock(String),
    #[error(
        "the shutdown deadline passed while delivery was still in flight; the process must exit without releasing the database lock and the claim recovers by lease on the next start"
    )]
    ShutdownDeadlineExceeded,
    #[error("the t3 section is missing; the harness serves nothing without an orchestrator")]
    T3NotConfigured,
    #[error("the t3 adapter failed: {0}")]
    T3(#[from] arca_harness_t3::T3AdapterError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Core(#[from] arca_harness_api::HarnessError),
}
