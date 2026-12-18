//! Project authorization. The policy resolves a user and project to the pinned repository
//! location before any run intake is stored, and every dispatch and approved execution
//! carries the resolved context.

use std::path::PathBuf;

use arca_harness_api::{HarnessError, ProjectId, UserId};

/// The authorized view of one project for one user, pinned at intake time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedProject {
    pub id: ProjectId,
    pub repo_path: PathBuf,
    pub base_ref: Option<String>,
}

pub trait ProjectPolicy: Send + Sync + 'static {
    /// Resolves `(user, project)` to the authorized execution target or refuses the pair
    /// before any intake row exists.
    fn authorize(
        &self,
        user: &UserId,
        project: &ProjectId,
    ) -> Result<AuthorizedProject, HarnessError>;
}
