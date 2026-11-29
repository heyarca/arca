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
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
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

/// One runtime response that was sent. An intent stays until its request is
/// known settled on the source; a settled intent is never replayed but keeps
/// proving the answer happened.
/// One admitted message whose backend turn has not finished yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutstandingFollowup {
    /// The stable Arca message command id of the admitted message.
    pub message_command_id: String,
    /// The backend turn bound when the turn started (the T3 run id).
    pub backend_turn_id: Option<String>,
}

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
    /// The T3 project the launch was staged for, persisted at staging time
    /// so identity validation never depends on mutable configuration.
    #[serde(default)]
    pub t3_project_id: String,
    /// Follow-up messages delivered on this thread whose run has not yet
    /// turned terminal, keyed by the message's stable Arca command id and
    /// bound to its backend turn (the T3 run) once one starts. An observer
    /// stays while this is non-empty.
    #[serde(default)]
    pub outstanding_followups: Vec<OutstandingFollowup>,
    /// The intake dispatch command id, recorded at launch staging: a
    /// TurnStarted naming THIS id is the intake's own turn.
    #[serde(default)]
    pub intake_command_id: Option<String>,
    /// The deterministic T3 message id of the intake message: the intake
    /// run's userMessageId pins the intake turn's lineage.
    #[serde(default)]
    pub intake_message_id: Option<String>,
    /// The backend turn id of the INTAKE turn, bound when the intake run
    /// started (its userMessageId names the intake message).
    #[serde(default)]
    pub intake_turn_id: Option<String>,
    /// The harness owner recorded at launch staging. It lets the adapter
    /// re-read the committed core result (turn rows, run state) and derive
    /// bindings and retirement from it instead of from cursor movement.
    #[serde(default)]
    pub user_id: Option<String>,
    /// Message commands whose turn already finished in the core. A duplicate
    /// delivery of one of these is never tracked again: a finished turn
    /// cannot be resurrected.
    #[serde(default)]
    pub retired_followups: Vec<String>,
    /// Backend turn ids bound via TurnStarted: a snapshot may name one of
    /// these to finish that turn.
    #[serde(default)]
    pub bound_turn_backends: Vec<String>,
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
    state: Mutex<LedgerFile>,
    /// Identity refusals latched in memory BEFORE any fallible I/O: a
    /// quarantine whose persistence failed still blocks every effect and
    /// every resume path for this process, and a restart re-derives the
    /// refusal from the identity checks themselves.
    refused: Mutex<HashSet<String>>,
    /// Keeps the exclusive lock file alive for the ledger's lifetime.
    _lock: Mutex<Option<File>>,
}

impl Drop for Ledger {
    fn drop(&mut self) {
        // The lock file is NEVER unlinked: closing the descriptor releases
        // the kernel lock; unlinking first would let a new opener lock a new
        // inode while another process still holds the old one.
        drop(
            self._lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take(),
        );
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
            // A failed parse must not unlink the lock: the holder still owns
            // the directory's exclusivity while the error surfaces.
            return Err(error);
        }
        Ok(Self {
            path,
            state: Mutex::new(parsed.unwrap_or_default()),
            refused: Mutex::new(HashSet::new()),
            _lock: Mutex::new(Some(lock)),
        })
    }

    /// Latches a run's identity refusal in memory. Unfallible: it holds even
    /// when the durable quarantine write fails.
    fn latch_refused(&self, run_id: &str) {
        self.refused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(run_id.to_owned());
    }

    fn is_refused(&self, run_id: &str) -> bool {
        self.refused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(run_id)
    }

    /// The entry as it may be used: a latched refusal reads as quarantined
    /// even when the durable flag is missing.
    fn usable(&self, run_id: &str, mut entry: FollowEntry) -> FollowEntry {
        if self.is_refused(run_id) {
            entry.quarantined = true;
        }
        entry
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
            .map(|entry| self.usable(run_id, entry))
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
        .map(|(run_id, entry)| (run_id.clone(), self.usable(&run_id, entry)))
    }

    /// Runs with outstanding follow-ups, regardless of their terminal
    /// state: their observer must survive until the follow-up's own run
    /// settles. Only entries of `backend_instance` are reported: a foreign
    /// instance is never a resume target.
    pub fn with_outstanding_followups(&self, backend_instance: &str) -> Vec<String> {
        self.read(|state| {
            state
                .runs
                .iter()
                .filter(|(run_id, entry)| {
                    !entry.outstanding_followups.is_empty()
                        && !entry.quarantined
                        && entry.backend_instance == backend_instance
                        && !self.is_refused(run_id)
                })
                .map(|(run_id, _)| run_id.clone())
                .collect()
        })
    }

    /// Every entry this adapter instance may follow: dispatched here, not
    /// finished, not quarantined and not awaiting a launch result.
    pub fn followable(&self, backend_instance: &str) -> Vec<(String, FollowEntry)> {
        self.read(|state| {
            state
                .runs
                .iter()
                .filter(|(run_id, entry)| {
                    !entry.terminal
                        && !entry.quarantined
                        && !entry.launching
                        && entry.backend_instance == backend_instance
                        && !self.is_refused(run_id)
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

    /// Records a delivered follow-up keyed by its message command id,
    /// idempotently. Returns `false` when the message's turn already
    /// finished (a duplicate delivery of a retired command): the caller then
    /// skips the send and the observer instead of resurrecting the turn.
    /// The caller must fail the delivery when this fails: an untracked
    /// follow-up loses its observer.
    pub fn record_outstanding_followup(
        &self,
        run_id: &str,
        message_command_id: &str,
    ) -> Result<bool, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return false;
            };
            if entry
                .retired_followups
                .iter()
                .any(|retired| retired == message_command_id)
            {
                return false;
            }
            if entry
                .outstanding_followups
                .iter()
                .any(|f| f.message_command_id == message_command_id)
            {
                return true;
            }
            entry.outstanding_followups.push(OutstandingFollowup {
                message_command_id: message_command_id.to_owned(),
                backend_turn_id: None,
            });
            true
        })
    }

    /// Binds a started backend turn (the T3 run id) to its admitted message
    /// command: the intake command binds the intake turn, an admitted
    /// follow-up command binds that follow-up. An unknown command binds
    /// nothing, so a snapshot can never name an unbound turn.
    pub fn bind_turn(
        &self,
        run_id: &str,
        backend_turn_id: &str,
        message_command_id: Option<&str>,
    ) -> Result<(), T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            match message_command_id {
                Some(command) if entry.intake_command_id.as_deref() == Some(command) => {
                    entry.intake_turn_id = Some(backend_turn_id.to_owned());
                }
                Some(command) => {
                    if let Some(followup) = entry
                        .outstanding_followups
                        .iter_mut()
                        .find(|f| f.message_command_id == command)
                    {
                        followup.backend_turn_id = Some(backend_turn_id.to_owned());
                    }
                }
                None => {}
            }
            if !entry
                .bound_turn_backends
                .iter()
                .any(|bound| bound == backend_turn_id)
            {
                entry.bound_turn_backends.push(backend_turn_id.to_owned());
            }
        })
    }

    fn retire_at(entry: &mut FollowEntry, position: usize) {
        let retired = entry.outstanding_followups.remove(position);
        if !entry
            .retired_followups
            .contains(&retired.message_command_id)
        {
            entry.retired_followups.push(retired.message_command_id);
        }
    }

    /// Retires the outstanding follow-up whose message command the committed
    /// core result resolved. Returns whether an entry was retired.
    pub fn retire_followup_by_command(
        &self,
        run_id: &str,
        message_command_id: &str,
    ) -> Result<bool, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return false;
            };
            let Some(position) = entry
                .outstanding_followups
                .iter()
                .position(|f| f.message_command_id == message_command_id)
            else {
                return false;
            };
            Self::retire_at(entry, position);
            true
        })
    }

    /// Retires the outstanding follow-up whose OWN backend turn finished
    /// (exact backend id match); other follow-ups keep their observers.
    /// Returns whether an entry was retired.
    pub fn retire_backend_turn(
        &self,
        run_id: &str,
        backend_turn_id: &str,
    ) -> Result<bool, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return false;
            };
            let Some(position) = entry
                .outstanding_followups
                .iter()
                .position(|f| f.backend_turn_id.as_deref() == Some(backend_turn_id))
            else {
                return false;
            };
            Self::retire_at(entry, position);
            true
        })
    }

    /// Releases every outstanding follow-up: the whole run reached a
    /// committed outcome (or a confirmed stop), so no observer obligation
    /// remains. Returns how many rows were retired.
    pub fn retire_all_followups(&self, run_id: &str) -> Result<usize, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return 0;
            };
            let count = entry.outstanding_followups.len();
            for _ in 0..count {
                Self::retire_at(entry, 0);
            }
            count
        })
    }

    pub fn outstanding_followups(&self, run_id: &str) -> Vec<OutstandingFollowup> {
        self.read(|state| {
            state
                .runs
                .get(run_id)
                .map(|entry| entry.outstanding_followups.clone())
                .unwrap_or_default()
        })
    }

    /// Test hook: forgets every backend binding of a run (the crash window
    /// between the core commit and the ledger write).
    pub fn unbind_turns_for_test(&self, run_id: &str) {
        let _ = self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            entry.intake_turn_id = None;
            for followup in &mut entry.outstanding_followups {
                followup.backend_turn_id = None;
            }
            entry.bound_turn_backends.clear();
        });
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
    /// reconciles. The refusal is latched in memory before the fallible
    /// write, so a failed persistence still blocks every effect and every
    /// resume path. Quarantine is never lifted automatically.
    pub fn quarantine(&self, run_id: &str) -> Result<(), T3AdapterError> {
        self.latch_refused(run_id);
        self.update(|state| {
            if let Some(entry) = state.runs.get_mut(run_id) {
                entry.quarantined = true;
            }
        })
    }

    /// Quarantines every entry launched by a different backend instance.
    /// Each refusal is latched before the fallible write.
    pub fn quarantine_foreign(&self, backend_instance: &str) -> usize {
        let foreign = self.read(|state| {
            state
                .runs
                .keys()
                .filter(|run_id| {
                    state.runs.get(*run_id).is_some_and(|entry| {
                        !entry.quarantined && entry.backend_instance != backend_instance
                    })
                })
                .cloned()
                .collect::<Vec<_>>()
        });
        for run_id in &foreign {
            self.latch_refused(run_id);
        }
        let count = foreign.len();
        if count > 0
            && let Err(error) = self.update(|state| {
                for entry in state.runs.values_mut() {
                    if !entry.quarantined && entry.backend_instance != backend_instance {
                        entry.quarantined = true;
                    }
                }
            })
        {
            // The in-memory latch still holds for this process; only the
            // durable record failed and reconciliation needs it.
            log::warn!("quarantining foreign ledger entries did not persist: {error}");
        }
        count
    }

    /// Records that a response is about to be sent. The intent stays until
    /// its request settles on the source; settled intents are never
    /// replayed. A duplicate record is reconciled: the stored decision and
    /// session are replaced with the freshly derived ones, so a stale
    /// persisted verdict can never race a re-derived one.
    pub fn record_response(
        &self,
        run_id: &str,
        pending: PendingResponse,
    ) -> Result<bool, T3AdapterError> {
        self.update(|state| {
            let Some(entry) = state.runs.get_mut(run_id) else {
                return false;
            };
            let request_id = pending.request_id.clone();
            if let Some(existing) = entry
                .pending_responses
                .iter_mut()
                .find(|record| record.request_id == request_id)
            {
                if existing.settled {
                    return false;
                }
                *existing = pending;
                return true;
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

/// Opens the stable lock file and takes the kernel's exclusive advisory
/// lock on it before anything is read. The file is never unlinked: the
/// kernel releases the lock when the owning process dies, so a crashed
/// adapter never blocks a restart and two simultaneous openers can never
/// both hold it.
fn acquire_lock(lock_path: &Path) -> Result<File, T3AdapterError> {
    let file = File::create(lock_path)
        .map_err(|error| T3AdapterError::State(format!("{}: {error}", lock_path.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(error) => Err(T3AdapterError::State(format!(
            "{}: the ledger is already open by another adapter ({error})",
            lock_path.display()
        ))),
    }
}
