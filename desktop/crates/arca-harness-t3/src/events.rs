//! T3 event mapping. Each T3 domain event maps to zero or more
//! `OrchestratorUpdate`s for `HarnessCore::apply_update`; the full table with
//! the pinned source of every field is in the crate README. Events that map
//! to nothing still replay after a reconnect and are re-derived from the
//! snapshot state; they are never dropped silently.

use std::path::Path;
use std::path::PathBuf;

use arca_harness::orchestrator::OrchestratorSnapshot;
use arca_harness::orchestrator::OrchestratorSnapshotState;
use arca_harness::orchestrator::OrchestratorUpdate;
use arca_harness_api::DiffFile;
use arca_harness_api::StepStatus;
use arca_harness_api::WorkflowStep;
use arca_t3::DomainEvent;
use serde_json::Value;

/// A diff patch is attached only when it is at most this many bytes.
pub const MAX_PATCH_BYTES: usize = 8192;
/// Command output kept in a Tests summary, counted in characters.
pub const TEST_SUMMARY_MAX_CHARS: usize = 500;
/// The stable error code for a T3 run that reports `failed`.
pub const FAILED_RUN_CODE: &str = "runFailed";
pub const FAILED_RUN_MESSAGE: &str = "the T3 run reported status failed";

/// Maps one T3 domain event against the project's configured build/test
/// commands and the normalization root. `test_commands` decides whether a
/// finished `command_execution` turn item is a `Tests` result or a plain
/// `Step`; the root (the verified run worktree) validates every diff path
/// into a relative display path, and a diff whose paths all fail validation
/// maps to nothing.
pub fn map_event(
    event: &DomainEvent,
    test_commands: &[String],
    worktree_root: Option<&Path>,
    turn: Option<(String, String)>,
) -> Vec<OrchestratorUpdate> {
    let payload = &event.payload;
    match event.event_type.as_str() {
        "run.updated" => map_run_updated(event, payload, turn),
        "message.updated" => map_message(payload),
        "turn-item.updated" => map_turn_item(payload, test_commands, worktree_root),
        _ => Vec::new(),
    }
}

/// Normalizes one upstream path into a display path relative to the
/// authorized project root. Absolute paths must already sit inside the
/// root; relative paths resolve against it. Anything that escapes the root
/// or has no root to resolve against is omitted.
pub fn normalized_display_path(root: &Path, raw: &Path) -> Option<String> {
    let candidate = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.join(raw)
    };
    let normalized = crate::policy::lexically_normalized(&candidate);
    let base = crate::policy::lexically_normalized(root);
    let relative = normalized.strip_prefix(&base).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }
    Some(relative.to_string_lossy().into_owned())
}

/// Whether a run event's header and payload name the same run. A mismatch
/// means the backend's identity cannot be trusted for this mapping.
pub fn run_ids_consistent(event: &DomainEvent) -> bool {
    if !matches!(event.event_type.as_str(), "run.created" | "run.updated") {
        return true;
    }
    let payload_id = event.payload.get("id").and_then(Value::as_str);
    match (&event.run_id, payload_id) {
        (Some(header), Some(payload)) => header == payload,
        _ => true,
    }
}

/// The T3 run id of a run event, from the header or the payload `id`. Non-run
/// events name no run identity: their headers are display metadata and never
/// retarget later decisions.
pub fn t3_run_id(event: &DomainEvent) -> Option<String> {
    if !matches!(event.event_type.as_str(), "run.created" | "run.updated") {
        return None;
    }
    if let Some(run_id) = &event.run_id {
        return Some(run_id.clone());
    }
    event
        .payload
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The run status of a run event payload, for run events only.
pub fn t3_run_status(event: &DomainEvent) -> Option<String> {
    if !matches!(event.event_type.as_str(), "run.created" | "run.updated") {
        return None;
    }
    event
        .payload
        .get("status")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The T3 message id of the user message a run was started for
/// (`run.userMessageId`), pinning the run to its admitted message lineage.
pub fn run_user_message_id(event: &DomainEvent) -> Option<String> {
    if !matches!(event.event_type.as_str(), "run.created" | "run.updated") {
        return None;
    }
    event
        .payload
        .get("userMessageId")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The deterministic T3 message id for an admitted Arca message command:
/// both the intake launch and follow-up dispatches derive it the same way.
pub fn turn_message_id(message_command_id: &str) -> String {
    format!("{message_command_id}-message")
}

/// The admitted-message lineage of one thread: which T3 message ids map to
/// the intake turn and to which admitted follow-up commands.
#[derive(Debug, Clone, Default)]
pub struct TurnLineage {
    /// The deterministic T3 message id of the intake message.
    pub intake_message_id: Option<String>,
    /// The stable Arca command id of the intake dispatch: it names the
    /// intake turn row in the core.
    pub intake_command_id: Option<String>,
    /// The deterministic T3 message ids of admitted follow-up messages.
    pub followup_message_ids: Vec<String>,
}

impl TurnLineage {
    /// The command whose turn a run with this `user_message_id` started:
    /// the intake command for the intake message, the admitted follow-up
    /// command for its own message. An unknown lineage maps to nothing.
    pub fn turn_command_for(&self, user_message_id: &str) -> Option<String> {
        if self.intake_message_id.as_deref() == Some(user_message_id) {
            return self.intake_command_id.clone();
        }
        self.followup_message_ids
            .iter()
            .find(|id| id.as_str() == user_message_id)
            .map(|id| id.strip_suffix("-message").unwrap_or(id).to_owned())
    }
}

/// The run worktree path carried by thread events (`worktreePath` on the
/// thread payload) or by a thread projection (`projection.thread`).
pub fn worktree_from_value(value: &Value) -> Option<PathBuf> {
    let thread = value.get("thread").unwrap_or(value);
    let path = thread.get("worktreePath").and_then(Value::as_str)?;
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

/// What a snapshot re-derives: replacement state for the run, the full run
/// status set it carries, the thread identity to validate, and the pending
/// runtime requests the projection still carries.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotReconciliation {
    /// The atomic replacement snapshot for the core, when the projection
    /// carries a target state.
    pub snapshot: Option<OrchestratorSnapshot>,
    pub thread_id: Option<String>,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub run_status: Option<String>,
    pub runs: Vec<(String, String)>,
    pub pending_requests: Vec<Value>,
}

/// Re-derives replacement state from a thread snapshot projection. The
/// highest-ordinal run decides the lifecycle updates; a terminal status is
/// always preceded by `Started` so a snapshot can reconcile a queued Arca
/// run. Pending runtime requests survive the snapshot and are answered by
/// the adapter with the same deduplicated command ids as live ones.
/// The identity a snapshot claims, readable before any content extraction:
/// the thread id, the project id and the thread worktree.
pub fn snapshot_identity(projection: &Value) -> (Option<String>, Option<String>, Option<PathBuf>) {
    let thread = projection.get("thread").unwrap_or(&Value::Null);
    let thread_id = thread.get("id").and_then(Value::as_str).map(str::to_owned);
    let project_id = thread
        .get("projectId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let worktree = thread
        .get("worktreePath")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    (thread_id, project_id, worktree)
}

pub fn reconcile_snapshot(
    projection: &Value,
    test_commands: &[String],
    worktree_root: Option<&Path>,
    bound_backend_turn: Option<&str>,
) -> SnapshotReconciliation {
    let latest = projection
        .get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| {
            runs.iter()
                .filter_map(|run| {
                    let ordinal = run.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
                    let status = run.get("status").and_then(Value::as_str)?;
                    Some((ordinal, status, run))
                })
                .max_by_key(|(ordinal, _, _)| *ordinal)
        });
    let mut snapshot = None;
    let mut run_id = None;
    let mut run_status = None;
    if let Some((_, status, run)) = latest {
        run_status = Some(status.to_owned());
        run_id = run.get("id").and_then(Value::as_str).map(str::to_owned);
        let state = match status {
            "running" => Some(OrchestratorSnapshotState::Running),
            "completed" => Some(OrchestratorSnapshotState::Completed),
            "failed" => Some(OrchestratorSnapshotState::Failed),
            "interrupted" | "cancelled" => Some(OrchestratorSnapshotState::Stopped),
            // preparing, queued, starting, waiting: no target state to
            // apply. rolled_back never maps to a terminal state: the core
            // lands it on a reconciliation hold.
            "rolled_back" => Some(OrchestratorSnapshotState::RolledBack),
            _ => None,
        };
        // Replacement content extracted with the same lineage rules as live
        // events, scoped to the REPORTED run: the latest completed assistant
        // message of that run, the completed file-change turn items of that
        // run, and that run's latest finished test command (a failed test is
        // a finished result, never replaced by an earlier passing one).
        // Unknown counts stay None (never zero).
        let reported = run_id.clone();
        let from_reported = |row: &Value| {
            reported
                .as_deref()
                .is_some_and(|run| row.get("runId").and_then(Value::as_str) == Some(run))
        };
        let agent_message = projection
            .get("messages")
            .and_then(Value::as_array)
            .and_then(|messages| {
                messages
                    .iter()
                    .filter(|message| {
                        message.get("role").and_then(Value::as_str) == Some("assistant")
                            && message.get("streaming").and_then(Value::as_bool) == Some(false)
                    })
                    .filter(|message| from_reported(message))
                    .filter_map(|message| message.get("text").and_then(Value::as_str))
                    .next_back()
                    .map(str::to_owned)
            });
        let diff: Vec<DiffFile> = projection
            .get("turnItems")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| {
                        item.get("type").and_then(Value::as_str) == Some("file_change")
                            && item.get("status").and_then(Value::as_str) == Some("completed")
                    })
                    .filter(|item| from_reported(item))
                    .filter_map(|item| file_change_diff(item, worktree_root))
                    .flat_map(|update| match update {
                        OrchestratorUpdate::Diff { files } => files,
                        _ => Vec::new(),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let test_result = projection
            .get("turnItems")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .filter(|item| {
                        item.get("type").and_then(Value::as_str) == Some("command_execution")
                            && matches!(
                                item.get("status").and_then(Value::as_str),
                                Some("completed") | Some("failed")
                            )
                    })
                    .filter(|item| from_reported(item))
                    .rev()
                    .find(|item| {
                        item.get("input")
                            .and_then(Value::as_str)
                            .map(|text| test_commands.iter().any(|c| c.trim() == text.trim()))
                            .unwrap_or(false)
                    })
                    .map(|item| {
                        let succeeded = item.get("status").and_then(Value::as_str)
                            == Some("completed")
                            && !item
                                .get("exitCode")
                                .and_then(Value::as_i64)
                                .is_some_and(|code| code != 0)
                            && !(item.get("outputIndicatesFailure").and_then(Value::as_bool)
                                == Some(true));
                        let (passed, failed) = if succeeded { (1, 0) } else { (0, 1) };
                        (passed, failed, command_summary(item))
                    })
            });
        snapshot = state.map(|state| OrchestratorSnapshot {
            state,
            backend_turn_id: bound_backend_turn.map(str::to_owned),
            agent_message,
            // `Some(files)` REPLACES the run's diff; `None` carries no diff
            // information. An empty projection diff clears the summary.
            diff: Some(diff),
            test_result,
            failure: (status == "failed")
                .then(|| (FAILED_RUN_CODE.to_owned(), FAILED_RUN_MESSAGE.to_owned())),
        });
    }
    let runs = projection
        .get("runs")
        .and_then(Value::as_array)
        .map(|runs| {
            runs.iter()
                .filter_map(|run| {
                    let id = run.get("id").and_then(Value::as_str)?;
                    let status = run.get("status").and_then(Value::as_str)?;
                    Some((id.to_owned(), status.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    let pending_requests = projection
        .get("runtimeRequests")
        .and_then(Value::as_array)
        .map(|requests| {
            requests
                .iter()
                .filter(|request| request.get("status").and_then(Value::as_str) == Some("pending"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let thread_id = projection
        .get("thread")
        .and_then(|thread| thread.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let project_id = projection
        .get("thread")
        .and_then(|thread| thread.get("projectId"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    SnapshotReconciliation {
        snapshot,
        thread_id,
        project_id,
        run_id,
        run_status,
        runs,
        pending_requests,
    }
}

fn map_run_updated(
    event: &DomainEvent,
    payload: &Value,
    turn: Option<(String, String)>,
) -> Vec<OrchestratorUpdate> {
    let run_ref = || {
        event
            .run_id
            .clone()
            .or_else(|| payload.get("id").and_then(Value::as_str).map(str::to_owned))
    };
    match payload.get("status").and_then(Value::as_str) {
        // A started run names the admitted command whose turn it is: the
        // intake dispatch command for the intake message, the follow-up
        // command for its own. Without a resolvable command the start maps
        // to nothing, so the position is never consumed past an unbound
        // turn start.
        Some("running") => match turn {
            Some((message_command_id, backend_turn_id)) => {
                vec![OrchestratorUpdate::TurnStarted {
                    message_command_id,
                    backend_turn_id,
                }]
            }
            None => Vec::new(),
        },
        Some("completed") => vec![OrchestratorUpdate::Completed {
            backend_turn_id: run_ref(),
        }],
        Some("failed") => vec![failed_run(run_ref())],
        // T3 itself cancelled or interrupted the thread: terminal stop
        // evidence for the core (which maps it against any stop intent).
        Some("interrupted") | Some("cancelled") => vec![OrchestratorUpdate::Stopped],
        _ => Vec::new(),
    }
}

fn map_message(payload: &Value) -> Vec<OrchestratorUpdate> {
    let assistant = payload.get("role").and_then(Value::as_str) == Some("assistant");
    let streaming = payload.get("streaming").and_then(Value::as_bool) == Some(true);
    if assistant
        && !streaming
        && let Some(text) = payload.get("text").and_then(Value::as_str)
    {
        return vec![OrchestratorUpdate::AgentMessage {
            text: text.to_owned(),
        }];
    }
    Vec::new()
}

fn map_turn_item(
    payload: &Value,
    test_commands: &[String],
    worktree_root: Option<&Path>,
) -> Vec<OrchestratorUpdate> {
    let item_type = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let status = payload
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match (item_type, status) {
        ("file_change", "completed") => match file_change_diff(payload, worktree_root) {
            Some(diff) => vec![diff],
            None => Vec::new(),
        },
        ("command_execution", "completed" | "failed") => {
            vec![command_outcome(payload, test_commands, status)]
        }
        _ => Vec::new(),
    }
}

fn failed_run(backend_turn_id: Option<String>) -> OrchestratorUpdate {
    OrchestratorUpdate::Failed {
        code: FAILED_RUN_CODE.to_owned(),
        message: FAILED_RUN_MESSAGE.to_owned(),
        backend_turn_id,
    }
}

/// Maps a file change item to its diff. The pinned Codex adapter names only
/// the first file in `fileName` and lists every changed path in `changes`;
/// the subscription projection can strip diff bodies, so per-file patch and
/// counts are attached only when the item carries them, and a file without
/// readable metrics is still listed.
fn file_change_diff(payload: &Value, worktree_root: Option<&Path>) -> Option<OrchestratorUpdate> {
    let root = worktree_root?;
    let primary_raw = payload
        .get("fileName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let additions = option_count_field(payload.get("additions"));
    let deletions = option_count_field(payload.get("deletions"));
    let patch = payload
        .get("diffStr")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty() && text.len() <= MAX_PATCH_BYTES)
        .map(str::to_owned);
    let mut raw_paths = payload
        .get("changes")
        .and_then(Value::as_array)
        .map(|changes| {
            changes
                .iter()
                .filter_map(|change| change.get("path").and_then(Value::as_str))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if raw_paths.is_empty() {
        raw_paths.push(primary_raw.clone());
    }
    let mut files = Vec::new();
    for raw in &raw_paths {
        let Some(display) = normalized_display_path(root, Path::new(raw)) else {
            continue;
        };
        let carries_detail = raw == &primary_raw;
        let old_path = payload
            .get("changes")
            .and_then(Value::as_array)
            .and_then(|changes| {
                changes
                    .iter()
                    .find(|change| change.get("path").and_then(Value::as_str) == Some(raw))
            })
            .and_then(|change| change.get("oldPath"))
            .and_then(Value::as_str)
            .and_then(|old| normalized_display_path(root, Path::new(old)))
            .filter(|old| old != &display);
        files.push(DiffFile {
            path: display,
            old_path,
            additions: if carries_detail { additions } else { None },
            deletions: if carries_detail { deletions } else { None },
            patch: if carries_detail { patch.clone() } else { None },
        });
    }
    if files.is_empty() {
        return None;
    }
    Some(OrchestratorUpdate::Diff { files })
}
fn option_count_field(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(Value::as_u64)
        .and_then(|count| u32::try_from(count).ok())
}

fn command_outcome(payload: &Value, test_commands: &[String], status: &str) -> OrchestratorUpdate {
    let input = payload.get("input").and_then(Value::as_str).map(str::trim);
    let is_test = input.is_some_and(|text| test_commands.iter().any(|c| c.trim() == text));
    let succeeded = status == "completed"
        && !payload
            .get("exitCode")
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0)
        && !(payload
            .get("outputIndicatesFailure")
            .and_then(Value::as_bool)
            == Some(true));
    if is_test {
        let (passed, failed) = if succeeded { (1, 0) } else { (0, 1) };
        OrchestratorUpdate::Tests {
            passed,
            failed,
            summary: command_summary(payload),
        }
    } else {
        OrchestratorUpdate::Step {
            step: WorkflowStep::Test,
            status: if succeeded {
                StepStatus::Succeeded
            } else {
                StepStatus::Failed
            },
        }
    }
}

fn command_summary(payload: &Value) -> String {
    let output = payload
        .get("output")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let summary: String = output.chars().take(TEST_SUMMARY_MAX_CHARS).collect();
    if !summary.is_empty() {
        return summary;
    }
    if payload.get("outputOmitted").and_then(Value::as_bool) == Some(true) {
        "output withheld".to_owned()
    } else if let Some(code) = payload.get("exitCode").and_then(Value::as_i64) {
        format!("exit {code}")
    } else {
        "no command output".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_t3::EventId;
    use arca_t3::ThreadId;
    use serde_json::json;

    const ROOT: &str = "/repos/demo";

    fn event(event_type: &str, payload: Value) -> DomainEvent {
        DomainEvent {
            id: EventId::new("evt-1"),
            thread_id: ThreadId::new("thread-1"),
            run_id: Some("run-1".to_owned()),
            node_id: None,
            driver: None,
            provider_instance_id: None,
            raw_event_id: None,
            occurred_at: "2026-11-27T09:00:00.000Z".to_owned(),
            event_type: event_type.to_owned(),
            payload,
        }
    }

    #[test]
    fn run_statuses_map_to_lifecycle_updates() {
        // A running run without a resolvable admitted command binds nothing:
        // the start is never guessed, and the position replays once the
        // lineage exists.
        let updates = map_event(
            &event("run.updated", json!({"id": "run-1", "status": "running"})),
            &[],
            None,
            None,
        );
        assert!(updates.is_empty());

        let updates = map_event(
            &event(
                "run.updated",
                json!({"id": "run-1", "status": "running", "userMessageId": "cmd-1-message"}),
            ),
            &[],
            None,
            Some(("cmd-1".to_owned(), "run-1".to_owned())),
        );
        assert_eq!(
            updates,
            vec![OrchestratorUpdate::TurnStarted {
                message_command_id: "cmd-1".to_owned(),
                backend_turn_id: "run-1".to_owned(),
            }]
        );

        let updates = map_event(
            &event("run.updated", json!({"id": "run-1", "status": "completed"})),
            &[],
            None,
            None,
        );
        assert_eq!(
            updates,
            vec![OrchestratorUpdate::Completed {
                backend_turn_id: Some("run-1".to_owned())
            }]
        );

        let updates = map_event(
            &event("run.updated", json!({"id": "run-1", "status": "failed"})),
            &[],
            None,
            None,
        );
        assert_eq!(
            updates,
            vec![OrchestratorUpdate::Failed {
                code: FAILED_RUN_CODE.to_owned(),
                message: FAILED_RUN_MESSAGE.to_owned(),
                backend_turn_id: Some("run-1".to_owned()),
            }]
        );

        for status in ["interrupted", "cancelled"] {
            let updates = map_event(
                &event("run.updated", json!({"id": "run-1", "status": status})),
                &[],
                None,
                None,
            );
            assert_eq!(
                updates,
                vec![OrchestratorUpdate::Stopped],
                "status {status}"
            );
        }
    }

    #[test]
    fn non_terminal_run_statuses_map_to_nothing() {
        for status in ["preparing", "queued", "starting", "waiting", "rolled_back"] {
            let updates = map_event(
                &event("run.updated", json!({"id": "run-1", "status": status})),
                &[],
                None,
                None,
            );
            assert!(updates.is_empty(), "status {status} must not map");
        }
    }

    #[test]
    fn completed_assistant_message_maps_to_agent_message() {
        let updates = map_event(
            &event(
                "message.updated",
                json!({"id": "msg-1", "role": "assistant", "text": "done", "streaming": false}),
            ),
            &[],
            None,
            None,
        );
        assert_eq!(
            updates,
            vec![OrchestratorUpdate::AgentMessage {
                text: "done".to_owned()
            }]
        );
    }

    #[test]
    fn streaming_or_non_assistant_messages_map_to_nothing() {
        for payload in [
            json!({"id": "m", "role": "assistant", "text": "half", "streaming": true}),
            json!({"id": "m", "role": "user", "text": "go", "streaming": false}),
            json!({"id": "m", "role": "system", "text": "note", "streaming": false}),
        ] {
            assert!(map_event(&event("message.updated", payload), &[], None, None).is_empty());
        }
    }

    #[test]
    fn completed_file_change_maps_to_diff_with_small_patch_only() {
        let small = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "file_change", "status": "completed",
                    "fileName": "src/lib.rs", "additions": 12, "deletions": 3,
                    "diffStr": "@@ -1 +1 @@"
                }),
            ),
            &[],
            Some(Path::new("/repo")),
            None,
        );
        let OrchestratorUpdate::Diff { files } = small.into_iter().next().unwrap() else {
            panic!("expected a diff");
        };
        assert_eq!(files[0].path, "src/lib.rs");
        assert_eq!(files[0].additions, Some(12));
        assert_eq!(files[0].deletions, Some(3));
        assert_eq!(files[0].patch.as_deref(), Some("@@ -1 +1 @@"));

        let large = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "file_change", "status": "completed",
                    "fileName": "big.txt",
                    "diffStr": "x".repeat(MAX_PATCH_BYTES + 1)
                }),
            ),
            &[],
            Some(Path::new("/repo")),
            None,
        );
        let OrchestratorUpdate::Diff { files } = large.into_iter().next().unwrap() else {
            panic!("expected a diff");
        };
        assert_eq!(files[0].patch, None);
    }

    #[test]
    fn empty_diff_text_carries_no_patch() {
        let mapped = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "file_change", "status": "completed",
                    "fileName": "src/lib.rs", "diffStr": ""
                }),
            ),
            &[],
            Some(Path::new("/repo")),
            None,
        );
        let OrchestratorUpdate::Diff { files } = mapped.into_iter().next().expect("diff") else {
            panic!("expected a diff");
        };
        assert_eq!(files[0].patch, None, "an empty diff text is no patch");
    }

    #[test]
    fn multi_file_changes_list_every_path_with_unknown_metrics_on_the_rest() {
        let updates = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "file_change", "status": "completed",
                    "fileName": "src/first.rs", "additions": 4, "deletions": 1,
                    "changes": [
                        {"operation": "write", "path": "src/first.rs"},
                        {"operation": "write", "path": "src/second.rs"},
                        {"operation": "delete", "path": "src/old.rs"}
                    ]
                }),
            ),
            &[],
            Some(Path::new("/repo")),
            None,
        );
        let OrchestratorUpdate::Diff { files } = updates.into_iter().next().unwrap() else {
            panic!("expected a diff");
        };
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["src/first.rs", "src/second.rs", "src/old.rs"]);
        assert_eq!(files[0].additions, Some(4));
        assert_eq!(
            files[1].additions, None,
            "unreadable metrics are not invented"
        );
        assert_eq!(files[2].patch, None);
    }

    #[test]
    fn test_command_execution_maps_to_tests_and_other_commands_to_steps() {
        let commands = vec!["cargo test".to_owned()];
        let tests = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "command_execution", "status": "completed",
                    "input": "cargo test", "output": "ok", "exitCode": 0
                }),
            ),
            &commands,
            Some(Path::new(ROOT)),
            None,
        );
        assert_eq!(
            tests,
            vec![OrchestratorUpdate::Tests {
                passed: 1,
                failed: 0,
                summary: "ok".to_owned(),
            }]
        );

        let step = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "command_execution", "status": "completed",
                    "input": "ls -la", "exitCode": 0
                }),
            ),
            &commands,
            Some(Path::new(ROOT)),
            None,
        );
        assert_eq!(
            step,
            vec![OrchestratorUpdate::Step {
                step: WorkflowStep::Test,
                status: StepStatus::Succeeded,
            }]
        );

        let failed_step = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "command_execution", "status": "completed",
                    "input": "ls -la", "exitCode": 2
                }),
            ),
            &commands,
            Some(Path::new(ROOT)),
            None,
        );
        assert_eq!(
            failed_step,
            vec![OrchestratorUpdate::Step {
                step: WorkflowStep::Test,
                status: StepStatus::Failed,
            }]
        );

        let failed_test = map_event(
            &event(
                "turn-item.updated",
                json!({
                    "type": "command_execution", "status": "failed",
                    "input": "cargo test", "outputOmitted": true
                }),
            ),
            &commands,
            Some(Path::new(ROOT)),
            None,
        );
        assert_eq!(
            failed_test,
            vec![OrchestratorUpdate::Tests {
                passed: 0,
                failed: 1,
                summary: "output withheld".to_owned(),
            }]
        );
    }

    #[test]
    fn pending_and_unknown_turn_items_map_to_nothing() {
        for payload in [
            json!({"type": "file_change", "status": "running", "fileName": "a.rs"}),
            json!({"type": "assistant_message", "status": "completed", "text": "hi"}),
            json!({"type": "approval_request", "status": "pending"}),
            json!({"type": "reasoning", "status": "completed", "text": "hmm"}),
        ] {
            assert!(map_event(&event("turn-item.updated", payload), &[], None, None).is_empty());
        }
    }

    #[test]
    fn unknown_event_types_map_to_nothing() {
        let updates = map_event(
            &event("thread.settled", json!({"id": "thread-1", "settled": true})),
            &[],
            None,
            None,
        );
        assert!(updates.is_empty());
    }

    #[test]
    fn snapshot_reconciliation_replaces_state_and_keeps_pending_requests() {
        let projection = json!({
            "thread": {"id": "thread-1", "worktreePath": "/repos/demo/.wt/run-1"},
            "runs": [
                {"id": "run-1", "ordinal": 1, "status": "completed"},
                {"id": "run-2", "ordinal": 2, "status": "running"}
            ],
            "runtimeRequests": [
                {"id": "req-1", "kind": "file-change", "status": "pending"},
                {"id": "req-2", "kind": "permission", "status": "resolved"}
            ]
        });
        let reconciliation = reconcile_snapshot(&projection, &[], Some(Path::new(ROOT)), None);
        assert!(matches!(
            reconciliation.snapshot.as_ref().map(|s| &s.state),
            Some(OrchestratorSnapshotState::Running)
        ));
        assert_eq!(reconciliation.run_id.as_deref(), Some("run-2"));
        assert_eq!(reconciliation.run_status.as_deref(), Some("running"));
        assert_eq!(reconciliation.runs.len(), 2);
        assert_eq!(reconciliation.pending_requests.len(), 1);
        assert_eq!(
            worktree_from_value(&projection),
            Some(PathBuf::from("/repos/demo/.wt/run-1"))
        );

        let failed = json!({"runs": [{"id": "r", "ordinal": 1, "status": "failed"}]});
        let reconciliation = reconcile_snapshot(&failed, &[], Some(Path::new(ROOT)), None);
        assert!(matches!(
            reconciliation.snapshot.as_ref().map(|s| &s.state),
            Some(OrchestratorSnapshotState::Failed)
        ));
        let cancelled = json!({"runs": [{"id": "r", "ordinal": 1, "status": "cancelled"}]});
        assert!(matches!(
            reconcile_snapshot(&cancelled, &[], Some(Path::new(ROOT)), None)
                .snapshot
                .as_ref()
                .map(|s| &s.state),
            Some(OrchestratorSnapshotState::Stopped)
        ));
        let rolled_back = json!({"runs": [{"id": "r", "ordinal": 1, "status": "rolled_back"}]});
        assert!(matches!(
            reconcile_snapshot(&rolled_back, &[], Some(Path::new(ROOT)), None)
                .snapshot
                .as_ref()
                .map(|s| &s.state),
            Some(OrchestratorSnapshotState::RolledBack)
        ));
        let empty = json!({"runs": [], "runtimeRequests": []});
        let reconciliation = reconcile_snapshot(&empty, &[], Some(Path::new(ROOT)), None);
        assert_eq!(reconciliation.snapshot, None);
        assert_eq!(reconciliation.run_id, None);
        assert_eq!(reconciliation.runs, Vec::new());
        assert!(reconciliation.pending_requests.is_empty());
    }

    #[test]
    fn attempt_events_do_not_retarget_or_quarantine_their_parent_run() {
        for kind in ["run-attempt.created", "run-attempt.updated"] {
            let attempt = event(
                kind,
                json!({
                    "id": "run-attempt:run-1:attempt:1",
                    "runId": "run-1",
                    "status": "running",
                    "userMessageId": "not-a-run-message"
                }),
            );
            assert!(run_ids_consistent(&attempt));
            assert_eq!(t3_run_id(&attempt), None);
            assert_eq!(t3_run_status(&attempt), None);
            assert_eq!(run_user_message_id(&attempt), None);
            assert!(map_event(&attempt, &[], None, None).is_empty());
        }
    }

    #[test]
    fn run_identity_comes_only_from_run_events() {
        assert_eq!(
            t3_run_id(&event("run.updated", json!({"id": "x"}))).as_deref(),
            Some("run-1")
        );
        let mut no_header = event("run.created", json!({"id": "run-9"}));
        no_header.run_id = None;
        assert_eq!(t3_run_id(&no_header).as_deref(), Some("run-9"));
        no_header.event_type = "message.updated".to_owned();
        assert_eq!(
            t3_run_id(&no_header),
            None,
            "a message header never names the run a decision targets"
        );
        assert_eq!(t3_run_status(&no_header), None);
    }
}
