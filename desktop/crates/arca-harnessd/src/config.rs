//! The daemon configuration file: strict JSON, validated before the service binds. T3 auth
//! secrets are not part of the file; they are read from the macOS Keychain (see
//! `crate::secret`).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use arca_harness_http::ensure_loopback;
use serde::Deserialize;

use crate::Error;

fn default_bind() -> SocketAddr {
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 4733)
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DaemonConfig {
    pub database_path: PathBuf,
    #[serde(default = "default_bind")]
    pub bind: SocketAddr,
    pub user_id: String,
    #[serde(default)]
    pub t3: Option<T3Config>,
    pub projects: Vec<ProjectConfig>,
    pub cursors_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectConfig {
    pub id: String,
    pub repo_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct T3Config {
    pub url: String,
    pub auth: T3AuthConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct T3AuthConfig {
    #[serde(rename = "type")]
    pub kind: T3AuthKind,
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
        ensure_loopback(self.bind).map_err(|error| Error::Config(error.to_string()))?;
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
        }
        Ok(())
    }
}
