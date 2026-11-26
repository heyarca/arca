//! T3 event mapping. Each T3 domain event maps to zero or more
//! `OrchestratorUpdate`s for `HarnessCore::apply_update`; the full table with
//! the pinned source of every field is in the crate README. Events that map
//! to nothing still advance the source watermark; they are never dropped
//! silently because the caller always commits the sequence.

use std::path::PathBuf;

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
/// commands. `test_commands` decides whether a finished `command_execution`
/// turn item is a `Tests` result or a plain `Step`.
pub fn map_event(event: &DomainEvent, test_commands: &[String]) -> Vec<OrchestratorUpdate> {
    let payload = &event.payload;
    match event.event_type.as_str() {
        "run.updated" => map_run_updated(payload),
        "message.updated" => map_message(payload),
        "turn-item.updated" => map_turn_item(payload, test_commands),
        _ => Vec::new(),
    }
}

/// The T3 run id a run event names: the event header `runId`, or the payload
/// `id` of a `run.*` event.
pub fn t3_run_id(event: &DomainEvent) -> Option<String> {
    if let Some(run_id) = &event.run_id {
        return Some(run_id.clone());
    }
    if event.event_type.starts_with("run") {
        return event
            .payload
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned);
    }
    None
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

/// Re-derives the current run state from a thread snapshot projection. The
/// highest-ordinal run decides: `running`, `completed` or `failed`.
pub fn map_snapshot_projection(projection: &Value) -> Vec<OrchestratorUpdate> {
    let latest = projection
        .get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| {
            runs.iter()
                .filter_map(|run| {
                    let ordinal = run.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
                    let status = run.get("status").and_then(Value::as_str)?;
                    Some((ordinal, status))
                })
                .max_by_key(|(ordinal, _)| *ordinal)
        });
    match latest {
        Some((_, "running")) => vec![OrchestratorUpdate::Started],
        Some((_, "completed")) => vec![OrchestratorUpdate::Completed],
        Some((_, "failed")) => vec![failed_run()],
        _ => Vec::new(),
    }
}

fn map_run_updated(payload: &Value) -> Vec<OrchestratorUpdate> {
    match payload.get("status").and_then(Value::as_str) {
        Some("running") => vec![OrchestratorUpdate::Started],
        Some("completed") => vec![OrchestratorUpdate::Completed],
        Some("failed") => vec![failed_run()],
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

fn map_turn_item(payload: &Value, test_commands: &[String]) -> Vec<OrchestratorUpdate> {
    let item_type = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let status = payload
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match (item_type, status) {
        ("file_change", "completed") => vec![file_change_diff(payload)],
        ("command_execution", "completed" | "failed") => {
            vec![command_outcome(payload, test_commands, status)]
        }
        _ => Vec::new(),
    }
}

fn failed_run() -> OrchestratorUpdate {
    OrchestratorUpdate::Failed {
        code: FAILED_RUN_CODE.to_owned(),
        message: FAILED_RUN_MESSAGE.to_owned(),
    }
}

fn file_change_diff(payload: &Value) -> OrchestratorUpdate {
    let path = payload
        .get("fileName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let additions = count_field(payload.get("additions"));
    let deletions = count_field(payload.get("deletions"));
    let patch = payload
        .get("diffStr")
        .and_then(Value::as_str)
        .filter(|text| text.len() <= MAX_PATCH_BYTES)
        .map(str::to_owned);
    OrchestratorUpdate::Diff {
        files: vec![DiffFile {
            path,
            additions,
            deletions,
            patch,
        }],
    }
}

fn count_field(value: Option<&Value>) -> u32 {
    value
        .and_then(Value::as_u64)
        .and_then(|count| u32::try_from(count).ok())
        .unwrap_or(0)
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
        let updates = map_event(
            &event("run.updated", json!({"id": "run-1", "status": "running"})),
            &[],
        );
        assert_eq!(updates, vec![OrchestratorUpdate::Started]);

        let updates = map_event(
            &event("run.updated", json!({"id": "run-1", "status": "completed"})),
            &[],
        );
        assert_eq!(updates, vec![OrchestratorUpdate::Completed]);

        let updates = map_event(
            &event("run.updated", json!({"id": "run-1", "status": "failed"})),
            &[],
        );
        assert_eq!(
            updates,
            vec![OrchestratorUpdate::Failed {
                code: FAILED_RUN_CODE.to_owned(),
                message: FAILED_RUN_MESSAGE.to_owned(),
            }]
        );
    }

    #[test]
    fn non_terminal_run_statuses_map_to_nothing() {
        for status in ["preparing", "queued", "starting", "waiting", "rolled_back"] {
            let updates = map_event(
                &event("run.updated", json!({"id": "run-1", "status": status})),
                &[],
            );
            assert!(updates.is_empty(), "status {status} must not map");
        }
    }

    #[test]
    fn cancelled_and_interrupted_map_to_stopped() {
        for status in ["interrupted", "cancelled"] {
            let updates = map_event(
                &event("run.updated", json!({"id": "run-1", "status": status})),
                &[],
            );
            assert_eq!(
                updates,
                vec![OrchestratorUpdate::Stopped],
                "status {status}"
            );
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
            assert!(map_event(&event("message.updated", payload), &[]).is_empty());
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
        );
        let OrchestratorUpdate::Diff { files } = small.into_iter().next().unwrap() else {
            panic!("expected a diff");
        };
        assert_eq!(files[0].path, "src/lib.rs");
        assert_eq!(files[0].additions, 12);
        assert_eq!(files[0].deletions, 3);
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
        );
        let OrchestratorUpdate::Diff { files } = large.into_iter().next().unwrap() else {
            panic!("expected a diff");
        };
        assert_eq!(files[0].patch, None);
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
            assert!(map_event(&event("turn-item.updated", payload), &[]).is_empty());
        }
    }

    #[test]
    fn unknown_event_types_map_to_nothing() {
        let updates = map_event(
            &event("thread.settled", json!({"id": "thread-1", "settled": true})),
            &[],
        );
        assert!(updates.is_empty());
    }

    #[test]
    fn snapshot_projection_takes_the_latest_run() {
        let projection = json!({
            "thread": {"id": "thread-1", "worktreePath": "/repos/demo/.wt/run-1"},
            "runs": [
                {"id": "run-1", "ordinal": 1, "status": "completed"},
                {"id": "run-2", "ordinal": 2, "status": "running"}
            ]
        });
        assert_eq!(
            map_snapshot_projection(&projection),
            vec![OrchestratorUpdate::Started]
        );
        assert_eq!(
            worktree_from_value(&projection),
            Some(PathBuf::from("/repos/demo/.wt/run-1"))
        );

        let failed = json!({"runs": [{"id": "r", "ordinal": 1, "status": "failed"}]});
        assert_eq!(map_snapshot_projection(&failed), vec![failed_run()]);
        let empty = json!({"runs": []});
        assert!(map_snapshot_projection(&empty).is_empty());
    }

    #[test]
    fn t3_run_id_prefers_the_header_then_the_payload() {
        assert_eq!(
            t3_run_id(&event("run.updated", json!({"id": "x"}))).as_deref(),
            Some("run-1")
        );
        let mut no_header = event("run.created", json!({"id": "run-9"}));
        no_header.run_id = None;
        assert_eq!(t3_run_id(&no_header).as_deref(), Some("run-9"));
        no_header.event_type = "thread.settled".to_owned();
        assert_eq!(t3_run_id(&no_header), None);
    }
}
