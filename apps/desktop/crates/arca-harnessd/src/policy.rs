//! Project authorization for this daemon: the configured user may use exactly the
//! configured projects; every other user or project is refused before any intake row
//! exists.

use std::path::Path;
use std::process::Command;

use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{HarnessError, ProjectId, UserId};

use crate::config::ProjectConfig;

/// Resolves the configured base ref to the commit it names at intake time (`git rev-parse`
/// in the repository, no network), so a moving branch cannot change an accepted run's
/// base.
fn resolve_base_ref(repo_path: &Path, base_ref: &str) -> Result<String, HarnessError> {
    let output = Command::new("git")
        .arg("rev-parse")
        .arg("--verify")
        .arg(format!("{base_ref}^{{commit}}"))
        .current_dir(repo_path)
        .output()
        .map_err(|error| {
            HarnessError::Internal(format!(
                "cannot run git in {}: {error}",
                repo_path.display()
            ))
        })?;
    if !output.status.success() {
        return Err(HarnessError::Internal(format!(
            "baseRef {base_ref:?} does not resolve to a commit in {}: {}",
            repo_path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[derive(Debug, Clone)]
pub struct ConfigProjectPolicy {
    user_id: UserId,
    projects: Vec<ProjectConfig>,
}

impl ConfigProjectPolicy {
    pub fn new(user_id: UserId, projects: Vec<ProjectConfig>) -> Self {
        Self { user_id, projects }
    }
}

impl ProjectPolicy for ConfigProjectPolicy {
    fn authorize(
        &self,
        user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError> {
        if *user != self.user_id {
            return Err(HarnessError::Forbidden);
        }
        match self
            .projects
            .iter()
            .find(|candidate| candidate.id == project.0)
        {
            Some(config) => {
                let repo_path = config.repo_path.clone();
                let base_ref = match &config.base_ref {
                    Some(base_ref) => Some(resolve_base_ref(&repo_path, base_ref)?),
                    None => None,
                };
                Ok(AuthorizedProject {
                    id: project.clone(),
                    repo_path,
                    base_ref,
                })
            }
            None => Err(HarnessError::Forbidden),
        }
    }
}
