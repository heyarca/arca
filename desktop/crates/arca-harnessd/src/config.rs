//! The daemon configuration file: strict JSON, validated before the service binds. The T3
//! auth secret and the tcp caller secret are not part of the file; they are read from the
//! macOS Keychain unless a secret file is configured (see `crate::secret`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use arca_harness_api::DEFAULT_SOCKET_PATH;
use arca_harness_http::ensure_loopback;
use arca_t3::RuntimeMode;
use serde::Deserialize;
use url::Url;

use crate::Error;
use crate::socket::refuse_symlink_components;

/// `$HOME` joined with the contract's per-user socket path.
fn default_socket_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(DEFAULT_SOCKET_PATH)
}

/// The loopback port of the Harness v3 API (docs/architecture/v3, PR #82).
fn default_tcp_listen() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4733)
}

/// How long shutdown waits for an in-flight delivery before the process exits without
/// releasing the database lock.
fn default_worker_deadline_ms() -> u64 {
    10_000
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DaemonConfig {
    pub database_path: PathBuf,
    /// Canonical origin of the Arca deployment that issued `userId`; served as the
    /// identity issuer and checked by local clients.
    pub issuer: String,
    #[serde(default = "default_socket_path")]
    pub socket_path: PathBuf,
    /// Shutdown budget for an in-flight delivery in milliseconds. Past the deadline the
    /// process exits without releasing the database lock and the claim recovers by lease
    /// on the next start.
    #[serde(default = "default_worker_deadline_ms")]
    pub worker_deadline_ms: u64,
    pub user_id: String,
    /// Caller authentication of the tcp endpoint. The socket needs no token; without the
    /// tcp endpoint this section is unused.
    #[serde(default)]
    pub auth: Option<AuthConfig>,
    /// The loopback TCP endpoint of docs/architecture/v3 (PR #82). Absent or null means
    /// the daemon serves the Unix socket only.
    #[serde(default)]
    pub tcp: Option<TcpConfig>,
    #[serde(default)]
    pub t3: Option<T3Config>,
    pub projects: Vec<ProjectConfig>,
}

/// The loopback TCP endpoint serving the Harness v3 API to local clients.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TcpConfig {
    /// Loopback address the v3 API serves on; `127.0.0.1:4733` by default.
    #[serde(default = "default_tcp_listen")]
    pub listen: SocketAddr,
}

/// Caller authentication of the tcp endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AuthConfig {
    /// File holding the caller secret as an alternative to the Keychain item: absolute,
    /// mode 0600, owned by the running user, no symlinks on the path.
    #[serde(default)]
    pub caller_secret_file: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectConfig {
    pub id: String,
    pub repo_path: PathBuf,
    #[serde(default)]
    pub t3_project_id: Option<String>,
    #[serde(default)]
    pub model: Option<ModelConfig>,
    #[serde(default)]
    pub runtime_mode: Option<RuntimeMode>,
    /// The pinned ref every per-run worktree starts from; required while t3 is
    /// configured (the adapter refuses an unpinned launch).
    #[serde(default)]
    pub base_ref: Option<String>,
    #[serde(default)]
    pub test_commands: Vec<String>,
}

/// The model selection of one project; `options` carries provider-specific JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ModelConfig {
    pub instance_id: String,
    pub model: String,
    #[serde(default)]
    pub options: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct T3Config {
    pub url: String,
    pub auth: T3AuthConfig,
    /// The stable id of this T3 installation across adapter restarts.
    pub backend_instance: String,
    /// The adapter ledger directory; absolute, created when missing.
    pub state_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct T3AuthConfig {
    #[serde(rename = "type")]
    pub kind: T3AuthKind,
    /// File holding the token as an alternative to the Keychain item: absolute, mode
    /// 0600, owned by the running user, no symlinks on the path.
    #[serde(default)]
    pub secret_file: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum T3AuthKind {
    Bearer,
    WsTicket,
}

impl DaemonConfig {
    pub fn load(path: &Path) -> Result<Self, Error> {
        let raw = std::fs::read_to_string(path)
            .map_err(|error| Error::Config(format!("cannot read {}: {error}", path.display())))?;
        Self::from_json(&raw)
    }

    pub fn from_json(raw: &str) -> Result<Self, Error> {
        let config: Self =
            serde_json::from_str(raw).map_err(|error| Error::Config(error.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), Error> {
        if self.issuer.trim().is_empty() {
            return Err(Error::Config("issuer must not be empty".to_owned()));
        }
        if self.worker_deadline_ms == 0 {
            return Err(Error::Config(
                "workerDeadlineMs must be greater than zero".to_owned(),
            ));
        }
        if !self.socket_path.is_absolute() {
            return Err(Error::Config(format!(
                "socketPath must be an absolute path: {}",
                self.socket_path.display()
            )));
        }
        if let Some(tcp) = &self.tcp
            && let Err(error) = ensure_loopback(tcp.listen)
        {
            return Err(Error::Config(error.to_string()));
        }
        if let Some(file) = self
            .auth
            .as_ref()
            .and_then(|auth| auth.caller_secret_file.as_deref())
        {
            validate_secret_file(file, "the caller secret file")?;
        }
        for project in &self.projects {
            if !project.repo_path.is_absolute() {
                return Err(Error::Config(format!(
                    "project {} repoPath must be an absolute path: {}",
                    project.id,
                    project.repo_path.display()
                )));
            }
            if !project.repo_path.is_dir() {
                return Err(Error::Config(format!(
                    "project {} repoPath must be an existing directory: {}",
                    project.id,
                    project.repo_path.display()
                )));
            }
            let configured = (
                project.t3_project_id.is_some(),
                project.model.is_some(),
                project.runtime_mode.is_some(),
                project.base_ref.is_some(),
            );
            match self.t3 {
                Some(_) if configured != (true, true, true, true) => {
                    return Err(Error::Config(format!(
                        "project {} requires t3ProjectId, model, runtimeMode and baseRef while the t3 section is configured",
                        project.id
                    )));
                }
                None if configured != (false, false, false, false) => {
                    return Err(Error::Config(format!(
                        "project {} carries t3 fields but the t3 section is null",
                        project.id
                    )));
                }
                _ => {}
            }
            if self.t3.is_some() {
                let base_ref_unpinned = project
                    .base_ref
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(|trimmed| trimmed.is_empty());
                if base_ref_unpinned {
                    return Err(Error::Config(format!(
                        "project {} baseRef must not be empty",
                        project.id
                    )));
                }
                if project.runtime_mode != Some(RuntimeMode::ApprovalRequired) {
                    return Err(Error::Config(format!(
                        "project {} runtimeMode must be approval-required",
                        project.id
                    )));
                }
            }
        }
        if let Some(t3) = &self.t3 {
            if t3.backend_instance.trim().is_empty() {
                return Err(Error::Config(
                    "t3.backendInstance must not be empty".to_owned(),
                ));
            }
            if !t3.state_dir.is_absolute() {
                return Err(Error::Config(format!(
                    "t3.stateDir must be an absolute path: {}",
                    t3.state_dir.display()
                )));
            }
            t3.url
                .parse::<Url>()
                .map_err(|error| Error::Config(format!("t3.url is not a valid URL: {error}")))?;
            if let Some(secret_file) = &t3.auth.secret_file {
                validate_secret_file(secret_file, "the t3 secret file")?;
            }
        }
        Ok(())
    }
}

/// A provisioned secret file must exist, belong to the running user, be owner-only, and
/// name no symlinks, so the secret cannot be swapped or widened through the path.
fn validate_secret_file(path: &Path, label: &str) -> Result<(), Error> {
    refuse_symlink_components(path).map_err(|error| Error::Config(error.to_string()))?;
    let meta = std::fs::symlink_metadata(path).map_err(|error| {
        Error::Config(format!("cannot read {label} {}: {error}", path.display()))
    })?;
    if !meta.is_file() {
        return Err(Error::Config(format!(
            "{} exists and is not a regular file",
            path.display()
        )));
    }
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(Error::Config(format!(
            "{} is owned by uid {}, not by the running user {}",
            path.display(),
            meta.uid(),
            unsafe { libc::geteuid() }
        )));
    }
    let mode = meta.permissions().mode() & 0o777;
    if mode != 0o600 {
        return Err(Error::Config(format!(
            "{} has mode {:o}; {label} must have mode 600",
            path.display(),
            mode
        )));
    }
    Ok(())
}
