//! Adapter configuration for authorized projects. The harness `ProjectPolicy`
//! pins the repository location and base ref; this map carries the T3 side:
//! which T3 project to launch in, the model, the runtime mode and the
//! configured build/test commands.

use std::collections::HashMap;

use arca_harness_api::ProjectId as HarnessProjectId;
use arca_t3::ModelSelection;
use arca_t3::ProjectId as T3ProjectId;
use arca_t3::RuntimeMode;

/// How many characters of the run text become the T3 thread title.
pub const TITLE_MAX_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEntry {
    pub t3_project_id: T3ProjectId,
    pub model_selection: ModelSelection,
    pub runtime_mode: RuntimeMode,
    /// The commands the adapter may auto-approve and reports as `Tests`.
    pub test_commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectMap(HashMap<HarnessProjectId, ProjectEntry>);

impl ProjectMap {
    pub fn new(entries: HashMap<HarnessProjectId, ProjectEntry>) -> Self {
        Self(entries)
    }

    /// The entry for a project, or `None` when the adapter must reject it.
    pub fn get(&self, project_id: &HarnessProjectId) -> Option<&ProjectEntry> {
        self.0.get(project_id)
    }

    /// Mutable access for tests that simulate configuration drift.
    pub fn get_mut(&mut self, project_id: &HarnessProjectId) -> Option<&mut ProjectEntry> {
        self.0.get_mut(project_id)
    }
}

/// The first non-empty line of the run text, cut to `TITLE_MAX_CHARS`.
pub fn run_title(text: &str) -> String {
    let title: String = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Arca run")
        .chars()
        .take(TITLE_MAX_CHARS)
        .collect();
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_is_the_first_non_empty_line_cut_to_the_limit() {
        assert_eq!(
            run_title("fix the login bug\nthen run tests"),
            "fix the login bug"
        );
        assert_eq!(run_title("   \n  ship it  "), "ship it");
        assert_eq!(run_title(""), "Arca run");
        let long = "x".repeat(TITLE_MAX_CHARS + 20);
        assert_eq!(run_title(&long).chars().count(), TITLE_MAX_CHARS);
    }
}
