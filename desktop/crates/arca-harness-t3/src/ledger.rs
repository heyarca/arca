//! The adapter's dispatch ledger: which harness run maps to which T3
//! thread, the learned worktree and last seen T3 run, and whether the run is
//! finished. It persists as one atomically replaced JSON file so `attach`
//! can resume following after a restart. Event watermarks do NOT live here:
//! they are committed by `HarnessCore` and read with `source_watermark`.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Deserialize;
use serde::Serialize;

use crate::error::T3AdapterError;

const LEDGER_FILE: &str = "registry.json";
const LEDGER_TEMP: &str = "registry.json.tmp";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowEntry {
    pub thread_id: String,
    pub project_id: String,
    /// The repository root, used by the approval policy until T3 names the
    /// run worktree.
    pub repo_root: PathBuf,
    /// The run worktree path, learned from the launch projection or thread
    /// events; `None` until then.
    pub worktree: Option<PathBuf>,
    pub t3_run_id: Option<String>,
    pub t3_run_status: Option<String>,
    pub terminal: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerFile {
    runs: HashMap<String, FollowEntry>,
}

pub struct Ledger {
    path: PathBuf,
    state: Mutex<LedgerFile>,
}

impl Ledger {
    pub fn open(state_dir: &Path) -> Result<Self, T3AdapterError> {
        std::fs::create_dir_all(state_dir)
            .map_err(|error| T3AdapterError::State(format!("{}: {error}", state_dir.display())))?;
        let path = state_dir.join(LEDGER_FILE);
        let state = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", path.display())))?,
            Err(_) => LedgerFile::default(),
        };
        Ok(Self {
            path,
            state: Mutex::new(state),
        })
    }

    fn persist(&self, state: &LedgerFile) -> Result<(), T3AdapterError> {
        let text = serde_json::to_string_pretty(state).map_err(|error| {
            T3AdapterError::State(format!("ledger does not serialize: {error}"))
        })?;
        let temp = self.path.with_file_name(LEDGER_TEMP);
        {
            let mut file = File::create(&temp)
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", temp.display())))?;
            file.write_all(text.as_bytes())
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", temp.display())))?;
            file.sync_all()
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", temp.display())))?;
        }
        std::fs::rename(&temp, &self.path)
            .map_err(|error| T3AdapterError::State(format!("{}: {error}", self.path.display())))?;
        Ok(())
    }

    /// Applies one mutation under the ledger lock and persists the file
    /// after it. Persistence failures are logged and returned; the in-memory
    /// state stays authoritative for the running process.
    fn update<T>(&self, mutate: impl FnOnce(&mut LedgerFile) -> T) -> Result<T, T3AdapterError> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let result = mutate(&mut guard);
        self.persist(&guard)?;
        Ok(result)
    }

    pub fn get(&self, run_id: &str) -> Option<FollowEntry> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .runs
            .get(run_id)
            .cloned()
    }

    pub fn thread_for(&self, run_id: &str) -> Option<String> {
        self.get(run_id).map(|entry| entry.thread_id)
    }

    pub fn by_thread(&self, thread_id: &str) -> Option<(String, FollowEntry)> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .runs
            .iter()
            .find(|(_, entry)| entry.thread_id == thread_id)
            .map(|(run_id, entry)| (run_id.clone(), entry.clone()))
    }

    /// Every entry that should be followed: dispatched and not terminal.
    pub fn followable(&self) -> Vec<(String, FollowEntry)> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .runs
            .iter()
            .filter(|(_, entry)| !entry.terminal)
            .map(|(run_id, entry)| (run_id.clone(), entry.clone()))
            .collect()
    }

    pub fn insert(&self, run_id: &str, entry: FollowEntry) -> Result<(), T3AdapterError> {
        self.update(|state| {
            state.runs.insert(run_id.to_owned(), entry);
        })
    }

    pub fn set_worktree(&self, run_id: &str, worktree: PathBuf) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id)
                && entry.worktree.as_deref() != Some(worktree.as_path())
            {
                entry.worktree = Some(worktree);
            }
        })
    }

    pub fn record_run(
        &self,
        run_id: &str,
        t3_run_id: Option<String>,
        t3_run_status: Option<String>,
    ) -> Result<(), T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            if t3_run_id.is_some() {
                entry.t3_run_id = t3_run_id;
            }
            if t3_run_status.is_some() {
                entry.t3_run_status = t3_run_status;
            }
        })
    }

    pub fn mark_terminal(&self, run_id: &str) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                entry.terminal = true;
            }
        })
    }
}
