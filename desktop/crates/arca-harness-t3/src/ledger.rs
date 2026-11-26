//! The adapter's dispatch ledger: which harness run maps to which T3 thread
//! under which backend instance, the learned worktree, the per-T3-run
//! statuses, durable runtime-response intents, and whether the mapping is
//! finished or quarantined. It persists as one atomically replaced JSON file
//! with exclusive ownership. Event watermarks do NOT live here: they are
//! committed by `HarnessCore` and read with `source_watermark`.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde::Serialize;

use crate::error::T3AdapterError;

const LEDGER_FILE: &str = "registry.json";
const LOCK_FILE: &str = "registry.lock";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingResponse {
    pub request_id: String,
    /// `accept` or `decline`, the wire spelling of `ApprovalDecision`.
    pub decision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowEntry {
    pub thread_id: String,
    pub project_id: String,
    /// The backend instance that performed the launch. A ledger entry only
    /// authorizes work against this instance; a changed instance quarantines
    /// the entry instead of reusing it.
    pub backend_instance: String,
    /// The repository root, recorded for reconciliation diagnostics. It is
    /// never used as an approval sandbox.
    pub repo_root: PathBuf,
    /// The run worktree path, learned from the launch projection or thread
    /// events; `None` until T3 names one.
    pub worktree: Option<PathBuf>,
    /// T3 run id to status, for every run seen on the thread.
    #[serde(default)]
    pub runs: HashMap<String, String>,
    pub terminal: bool,
    #[serde(default)]
    pub quarantined: bool,
    /// Runtime responses sent but not yet confirmed by a receipt. Replayed
    /// after every reconnect; T3 deduplicates them by command id.
    #[serde(default)]
    pub pending_responses: Vec<PendingResponse>,
}

impl FollowEntry {
    /// The T3 run the thread's stop should target: an active run first, then
    /// a queued one. `None` when no stoppable run is known.
    pub fn stop_target(&self) -> Option<(String, String)> {
        for wanted in ["running", "waiting"] {
            if let Some((id, _)) = self
                .runs
                .iter()
                .find(|(_, status)| status.as_str() == wanted)
            {
                return Some((id.clone(), wanted.to_owned()));
            }
        }
        if let Some((id, _)) = self
            .runs
            .iter()
            .find(|(_, status)| status.as_str() == "queued")
        {
            return Some((id.clone(), "queued".to_owned()));
        }
        None
    }

    pub fn response_recorded(&self, request_id: &str) -> bool {
        self.pending_responses
            .iter()
            .any(|pending| pending.request_id == request_id)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerFile {
    runs: HashMap<String, FollowEntry>,
}

pub struct Ledger {
    path: PathBuf,
    lock_path: PathBuf,
    state: Mutex<LedgerFile>,
    /// Keeps the exclusive lock file alive for the ledger's lifetime.
    _lock: Mutex<Option<File>>,
}

impl Drop for Ledger {
    fn drop(&mut self) {
        drop(
            self._lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take(),
        );
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

impl Ledger {
    /// Opens the ledger with exclusive ownership of the state directory. Any
    /// read error other than a missing file refuses the open: a corrupt
    /// ledger is never treated as an empty one.
    pub fn open(state_dir: &Path) -> Result<Self, T3AdapterError> {
        std::fs::create_dir_all(state_dir)
            .map_err(|error| T3AdapterError::State(format!("{}: {error}", state_dir.display())))?;
        let path = state_dir.join(LEDGER_FILE);
        let state = match File::open(&path) {
            Ok(mut file) => {
                let mut text = String::new();
                file.read_to_string(&mut text).map_err(|error| {
                    T3AdapterError::State(format!("{}: {error}", path.display()))
                })?;
                serde_json::from_str(&text).map_err(|error| {
                    T3AdapterError::State(format!("{}: {error}", path.display()))
                })?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LedgerFile::default(),
            Err(error) => {
                return Err(T3AdapterError::State(format!(
                    "{}: {error}",
                    path.display()
                )));
            }
        };
        // The lock is taken only after the ledger parsed cleanly, so a
        // failed open never strands the lock file.
        let lock_path = state_dir.join(LOCK_FILE);
        let lock = acquire_lock(&lock_path)?;
        Ok(Self {
            path,
            lock_path,
            state: Mutex::new(state),
            _lock: Mutex::new(Some(lock)),
        })
    }

    /// Persists the file atomically: a private temp file, fsync, rename, then
    /// a directory fsync so the rename itself is durable.
    fn persist(&self, state: &LedgerFile) -> Result<(), T3AdapterError> {
        let text = serde_json::to_string_pretty(state).map_err(|error| {
            T3AdapterError::State(format!("ledger does not serialize: {error}"))
        })?;
        let unique = format!(
            "{}.tmp-{}-{}",
            LEDGER_FILE,
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|since| since.as_nanos())
                .unwrap_or_default()
        );
        let temp = self.path.with_file_name(unique);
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
        if let Ok(directory) = File::open(self.path.parent().unwrap_or(Path::new("."))) {
            let _ = directory.sync_all();
        }
        Ok(())
    }

    /// Applies one mutation under the ledger lock and persists the file.
    /// Persistence failures are returned; the caller decides whether the
    /// mutation is still usable.
    fn update<T>(&self, mutate: impl FnOnce(&mut LedgerFile) -> T) -> Result<T, T3AdapterError> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let result = mutate(&mut guard);
        self.persist(&guard)?;
        Ok(result)
    }

    fn read<T>(&self, read: impl FnOnce(&LedgerFile) -> T) -> T {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        read(&guard)
    }

    pub fn get(&self, run_id: &str) -> Option<FollowEntry> {
        self.read(|state| state.runs.get(run_id).cloned())
    }

    pub fn thread_for(&self, run_id: &str) -> Option<String> {
        self.get(run_id).map(|entry| entry.thread_id)
    }

    pub fn by_thread(&self, thread_id: &str) -> Option<(String, FollowEntry)> {
        self.read(|state| {
            state
                .runs
                .iter()
                .find(|(_, entry)| entry.thread_id == thread_id)
                .map(|(run_id, entry)| (run_id.clone(), entry.clone()))
        })
    }

    /// Every entry this adapter instance may follow: dispatched here, not
    /// finished and not quarantined.
    pub fn followable(&self, backend_instance: &str) -> Vec<(String, FollowEntry)> {
        self.read(|state| {
            state
                .runs
                .iter()
                .filter(|(_, entry)| {
                    !entry.terminal
                        && !entry.quarantined
                        && entry.backend_instance == backend_instance
                })
                .map(|(run_id, entry)| (run_id.clone(), entry.clone()))
                .collect()
        })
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

    /// Records one run event: the T3 run id and its status, only for run
    /// events, so non-run headers never retarget later decisions.
    pub fn record_run_event(
        &self,
        run_id: &str,
        t3_run_id: Option<String>,
        status: Option<String>,
    ) -> Result<(), T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            if let (Some(t3_run_id), Some(status)) = (t3_run_id, status) {
                entry.runs.insert(t3_run_id, status);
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

    /// Quarantines every entry launched by a different backend instance:
    /// a rebuilt T3 state directory may reuse thread ids, so old mappings
    /// are reconciled by hand instead of reused. Returns how many entries
    /// were newly quarantined.
    pub fn quarantine_foreign(&self, backend_instance: &str) -> usize {
        let count = self.read(|state| {
            state
                .runs
                .values()
                .filter(|entry| !entry.quarantined && entry.backend_instance != backend_instance)
                .count()
        });
        if count > 0
            && let Err(error) = self.update(|state| {
                for entry in state.runs.values_mut() {
                    if !entry.quarantined && entry.backend_instance != backend_instance {
                        entry.quarantined = true;
                    }
                }
            })
        {
            // The in-memory quarantine still holds for this process; only
            // the durable record failed and reconciliation needs it.
            log::warn!("quarantining foreign ledger entries did not persist: {error}");
        }
        count
    }

    /// Quarantines a mapping: the thread identity or backend is no longer
    /// trustworthy, so nothing may be sent to or read from it until a human
    /// reconciles. Quarantine is never lifted automatically.
    pub fn quarantine(&self, run_id: &str) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                entry.quarantined = true;
            }
        })
    }

    /// Records that a response was sent and not yet confirmed. A duplicate
    /// record for the same request is a no-op.
    pub fn record_response(
        &self,
        run_id: &str,
        request_id: &str,
        decision: &str,
    ) -> Result<bool, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return false;
            };
            if entry.response_recorded(request_id) {
                return false;
            }
            entry.pending_responses.push(PendingResponse {
                request_id: request_id.to_owned(),
                decision: decision.to_owned(),
            });
            true
        })
    }

    pub fn confirm_response(&self, run_id: &str, request_id: &str) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                entry
                    .pending_responses
                    .retain(|pending| pending.request_id != request_id);
            }
        })
    }

    pub fn pending_responses(&self, run_id: &str) -> Vec<PendingResponse> {
        self.read(|state| {
            state
                .runs
                .get(run_id)
                .map(|entry| entry.pending_responses.clone())
                .unwrap_or_default()
        })
    }
}

use std::io::Read;

/// Creates the exclusive lock file or refuses when any owner holds it. The
/// lock is removed when the ledger drops; a lock left behind by a killed
/// process must be removed by hand, which is the price of refusing a second
/// live open without a portable process-liveness check.
fn acquire_lock(lock_path: &Path) -> Result<File, T3AdapterError> {
    match File::create_new(lock_path) {
        Ok(mut lock) => {
            let _ = write!(lock, "{}", std::process::id());
            let _ = lock.sync_all();
            Ok(lock)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(T3AdapterError::State(format!(
                "{}: the ledger is already open by another adapter",
                lock_path.display()
            )))
        }
        Err(error) => Err(T3AdapterError::State(format!(
            "{}: {error}",
            lock_path.display()
        ))),
    }
}
