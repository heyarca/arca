//! Project authorization for this daemon: the configured user may use exactly the
//! configured projects; every other user or project is refused before any intake row
//! exists.

use arca_harness::policy::{AuthorizedProject, ProjectPolicy};
use arca_harness_api::{HarnessError, ProjectId, UserId};

use crate::config::ProjectConfig;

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
            Some(config) => Ok(AuthorizedProject {
                id: project.clone(),
                repo_path: config.repo_path.clone(),
                base_ref: config.base_ref.clone(),
            }),
            None => Err(HarnessError::Forbidden),
        }
    }
}
