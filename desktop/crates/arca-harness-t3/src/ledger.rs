//! The adapter's dispatch ledger: which harness run maps to which T3 thread
//! under which backend instance, the learned worktree, the per-T3-run
//! statuses, durable runtime-response intents, and whether the mapping is
//! finished, quarantined or held for reconciliation. Mutations are staged on
//! a copy, persisted (private temp file, fsync, rename, directory fsync) and
//! only then published, so a failed write never leaves in-memory state that
//! disagrees with disk. The state directory is held under an exclusive lock
//! file carrying the owner's pid and process start time; a lock whose owner
//! is provably dead is stolen, a live owner's lock is never removed. Event
//! watermarks do NOT live here: they are committed by `HarnessCore` and read
//! with `source_watermark`.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde::Serialize;

use crate::error::T3AdapterError;

const LEDGER_FILE: &str = "registry.json";
const LOCK_FILE: &str = "registry.lock";

/// One runtime response that was sent. An intent stays until its request is
/// known settled on the source; a settled intent is never replayed but keeps
/// proving the answer happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingResponse {
    pub request_id: String,
    /// `accept` or `decline`, the wire spelling of `ApprovalDecision`.
    pub decision: String,
    /// The live provider session the answer was bound to.
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub settled: bool,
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
    /// The authorized project root, recorded for diff display-path
    /// normalization. It is never used as an approval sandbox.
    pub repo_root: PathBuf,
    /// The run worktree path, learned from the launch projection or thread
    /// events; `None` until T3 names one distinct from the repository root.
    pub worktree: Option<PathBuf>,
    /// T3 run id to status, for every run seen on the thread, in event
    /// order: the last entry for an id is its current status.
    #[serde(default)]
    pub runs: Vec<(String, String)>,
    pub terminal: bool,
    #[serde(default)]
    pub quarantined: bool,
    /// The thread mapping has been launched but not yet confirmed by a
    /// launch result; dispatch resumes the launch instead of reusing it.
    #[serde(default)]
    pub launching: bool,
    /// Terminal source evidence could not be applied to the core (for
    /// example a terminal snapshot over a queued run); the run needs a
    /// reconciliation pass.
    #[serde(default)]
    pub needs_reconciliation: bool,
    /// Runtime responses recorded before they are sent. `settled` intents
    /// are never replayed; unsettled ones replay after authoritative
    /// reconciliation with a matching live request.
    #[serde(default)]
    pub pending_responses: Vec<PendingResponse>,
}

impl FollowEntry {
    /// The T3 run the thread's stop should target: the most recently active
    /// run, then the most recently queued one, both judged in event order.
    /// `None` when no stoppable run is known.
    pub fn stop_target(&self) -> Option<(String, String)> {
        for wanted in ["running", "waiting", "queued"] {
            if let Some((id, status)) = self
                .runs
                .iter()
                .rev()
                .find(|(_, status)| status.as_str() == wanted)
            {
                return Some((id.clone(), status.clone()));
            }
        }
        None
    }

    pub fn response_recorded(&self, request_id: &str) -> bool {
        self.pending_responses
            .iter()
            .any(|pending| pending.request_id == request_id)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    /// Opens the ledger with exclusive ownership of the state directory: the
    /// lock is acquired before anything is read, and any read error other
    /// than a missing file refuses the open.
    pub fn open(state_dir: &Path) -> Result<Self, T3AdapterError> {
        std::fs::create_dir_all(state_dir)
            .map_err(|error| T3AdapterError::State(format!("{}: {error}", state_dir.display())))?;
        let lock_path = state_dir.join(LOCK_FILE);
        let lock = acquire_lock(&lock_path)?;
        let path = state_dir.join(LEDGER_FILE);
        let read = File::open(&path).and_then(|mut file| {
            let mut text = String::new();
            file.read_to_string(&mut text)?;
            Ok(text)
        });
        let parsed = match read {
            Ok(text) => serde_json::from_str::<LedgerFile>(&text)
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", path.display()))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(LedgerFile::default()),
            Err(error) => Err(T3AdapterError::State(format!(
                "{}: {error}",
                path.display()
            ))),
        };
        if let Err(error) = parsed {
            // Never strand the lock over a failed open.
            let _ = std::fs::remove_file(&lock_path);
            return Err(error);
        }
        Ok(Self {
            path,
            lock_path,
            state: Mutex::new(parsed.unwrap_or_default()),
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
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
            }
            file.write_all(text.as_bytes())
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", temp.display())))?;
            file.sync_all()
                .map_err(|error| T3AdapterError::State(format!("{}: {error}", temp.display())))?;
        }
        std::fs::rename(&temp, &self.path)
            .map_err(|error| T3AdapterError::State(format!("{}: {error}", self.path.display())))?;
        let directory = File::open(self.path.parent().unwrap_or(Path::new(".")))
            .map_err(|error| T3AdapterError::State(format!("ledger directory: {error}")))?;
        directory
            .sync_all()
            .map_err(|error| T3AdapterError::State(format!("ledger directory fsync: {error}")))?;
        Ok(())
    }

    /// Stages the mutation on a copy, persists the copy and only then
    /// publishes it. A persist failure leaves the in-memory state untouched
    /// and is returned to the caller.
    fn update<T>(&self, mutate: impl FnOnce(&mut LedgerFile) -> T) -> Result<T, T3AdapterError> {
        let result = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut staged = guard.clone();
            let result = mutate(&mut staged);
            self.persist(&staged)?;
            *guard = staged;
            result
        };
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
    /// finished, not quarantined and not awaiting a launch result.
    pub fn followable(&self, backend_instance: &str) -> Vec<(String, FollowEntry)> {
        self.read(|state| {
            state
                .runs
                .iter()
                .filter(|(_, entry)| {
                    !entry.terminal
                        && !entry.quarantined
                        && !entry.launching
                        && entry.backend_instance == backend_instance
                })
                .map(|(run_id, entry)| (run_id.clone(), entry.clone()))
                .collect()
        })
    }

    /// Stages a launch binding before the launch RPC is sent so a lost
    /// receipt can never re-launch against a different backend unnoticed.
    pub fn stage_launch(&self, run_id: &str, entry: FollowEntry) -> Result<(), T3AdapterError> {
        self.update(|state| {
            state.runs.insert(run_id.to_owned(), entry);
        })
    }

    /// Publishes the confirmed launch result of a staged entry.
    pub fn complete_launch(
        &self,
        run_id: &str,
        thread_id: &str,
        worktree: Option<PathBuf>,
    ) -> Result<(), T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            entry.thread_id = thread_id.to_owned();
            entry.worktree = worktree;
            entry.launching = false;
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
                if let Some(seen) = entry.runs.iter_mut().find(|(id, _)| id == &t3_run_id) {
                    seen.1 = status;
                } else {
                    entry.runs.push((t3_run_id, status));
                }
            }
        })
    }

    /// Replaces the tracked per-run statuses with the snapshot's run set.
    pub fn record_run_statuses(
        &self,
        run_id: &str,
        runs: Vec<(String, String)>,
    ) -> Result<(), T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            entry.runs = runs;
        })
    }

    pub fn mark_terminal(&self, run_id: &str) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                entry.terminal = true;
            }
        })
    }

    pub fn mark_needs_reconciliation(&self, run_id: &str) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                entry.needs_reconciliation = true;
            }
        })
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

    /// Quarantines every entry launched by a different backend instance.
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

    /// Records that a response is about to be sent. The intent stays until
    /// its request settles on the source; settled intents are never
    /// replayed. A duplicate record is a no-op.
    pub fn record_response(
        &self,
        run_id: &str,
        pending: PendingResponse,
    ) -> Result<bool, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return false;
            };
            if entry.response_recorded(&pending.request_id) {
                return false;
            }
            entry.pending_responses.push(pending);
            true
        })
    }

    /// Marks a recorded response settled once the request is known resolved
    /// on the source. Settled intents are never sent again.
    pub fn settle_response(&self, run_id: &str, request_id: &str) -> Result<(), T3AdapterError> {
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                for pending in &mut entry.pending_responses {
                    if pending.request_id == request_id {
                        pending.settled = true;
                    }
                }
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

/// Creates the exclusive lock file or refuses when a live owner holds it.
/// The lock records the owner's pid and process start time; a lock whose
/// owner is provably dead (no such process, or the start time no longer
/// matches a recycled pid) is stolen. A live owner's lock is never removed.
fn acquire_lock(lock_path: &Path) -> Result<File, T3AdapterError> {
    loop {
        match File::create_new(lock_path) {
            Ok(mut lock) => {
                let _ = write!(
                    lock,
                    "{}\n{}",
                    std::process::id(),
                    process_start_time(std::process::id() as i32)
                );
                let _ = lock.sync_all();
                return Ok(lock);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                match lock_owner_state(lock_path) {
                    OwnerState::Alive => {
                        return Err(T3AdapterError::State(format!(
                            "{}: the ledger is already open by another adapter",
                            lock_path.display()
                        )));
                    }
                    OwnerState::Dead => {
                        let _ = std::fs::remove_file(lock_path);
                    }
                    OwnerState::Unknown => {
                        return Err(T3AdapterError::State(format!(
                            "{}: a lock exists and its owner cannot be verified; remove it by hand",
                            lock_path.display()
                        )));
                    }
                }
            }
            Err(error) => {
                return Err(T3AdapterError::State(format!(
                    "{}: {error}",
                    lock_path.display()
                )));
            }
        }
    }
}

enum OwnerState {
    Alive,
    Dead,
    Unknown,
}

fn lock_owner_state(lock_path: &Path) -> OwnerState {
    let Ok(mut file) = File::open(lock_path) else {
        return OwnerState::Unknown;
    };
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() {
        return OwnerState::Unknown;
    }
    let mut lines = text.lines();
    let Some(pid_text) = lines.next().map(|line| line.trim().to_owned()) else {
        return OwnerState::Unknown;
    };
    let Ok(pid) = pid_text.parse::<i32>() else {
        return OwnerState::Unknown;
    };
    let recorded_start = lines.next().unwrap_or_default().trim().to_owned();
    let current_start = process_start_time(pid);
    if current_start.is_empty() {
        // No such process: the owner died.
        return OwnerState::Dead;
    }
    if recorded_start.is_empty() {
        // A pid is alive but the lock predates start-time recording: refuse
        // rather than guess.
        return OwnerState::Unknown;
    }
    if current_start == recorded_start {
        OwnerState::Alive
    } else {
        // The pid was recycled by a different process; the owner is dead.
        OwnerState::Dead
    }
}

/// The process start time as the host renders it, or an empty string when
/// the process does not exist or the host cannot answer.
fn process_start_time(pid: i32) -> String {
    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .map(|output| {
            if output.status.success() {
                String::from_utf8_lossy(&output.stdout).trim().to_owned()
            } else {
                String::new()
            }
        })
        .unwrap_or_default()
}
