//! The runtime request approval policy. Codex inside T3 asks Arca to approve
//! commands, file reads, file changes and permissions. The adapter answers
//! from one narrow rule: reads and edits that stay inside the run worktree
//! and the project's configured build/test commands are allowed, everything
//! else is denied (docs/rust-rewrite/t3.md, Arca narrows Codex approvals).

use std::path::Path;
use std::path::PathBuf;

use arca_t3::ApprovalDecision;
use serde_json::Value;

/// The T3 runtime request kinds this policy recognizes (`ProviderRequestKind`
/// in the pinned providerPolicy.ts plus the orchestration-only kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Command,
    FileRead,
    FileChange,
    Permission,
    McpElicitation,
    DynamicToolCall,
    UserInput,
    AuthRefresh,
    Other,
}

impl RequestKind {
    pub fn from_wire(value: &str) -> Self {
        match value {
            "command" => Self::Command,
            "file-read" => Self::FileRead,
            "file-change" => Self::FileChange,
            "permission" => Self::Permission,
            "mcp-elicitation" => Self::McpElicitation,
            "dynamic_tool_call" => Self::DynamicToolCall,
            "user_input" => Self::UserInput,
            "auth_refresh" => Self::AuthRefresh,
            _ => Self::Other,
        }
    }
}

/// One pending runtime request, reduced to what the decision needs. The
/// pinned `OrchestrationV2RuntimeRequest` payload carries `id`, `kind`,
/// `status` and `responseCapability`; what is being approved arrives in the
/// request detail fields and is optional: `command` or `prompt` for command
/// text, `path`, `paths` or `changes[].path` for file paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRequestInfo {
    pub request_id: String,
    pub kind: RequestKind,
    pub status: String,
    /// False only when the payload names a response capability that cannot
    /// take an answer right now, such as `not_resumable`.
    pub response_is_live: bool,
    pub command: Option<String>,
    pub paths: Vec<PathBuf>,
}

/// Parses a `runtime-request.updated` payload. Returns `None` when the
/// payload has no request id or kind.
pub fn extract_runtime_request(payload: &Value) -> Option<RuntimeRequestInfo> {
    let request_id = payload.get("id")?.as_str()?.to_owned();
    let kind = payload
        .get("kind")
        .and_then(Value::as_str)
        .map(RequestKind::from_wire)?;
    let status = payload
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let response_is_live = payload
        .get("responseCapability")
        .and_then(|capability| capability.get("type"))
        .and_then(Value::as_str)
        .map(|kind| kind == "live")
        .unwrap_or(true);
    let command = payload
        .get("command")
        .or_else(|| payload.get("prompt"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut paths = Vec::new();
    push_paths(payload.get("path"), &mut paths);
    push_paths(payload.get("paths"), &mut paths);
    if let Some(changes) = payload.get("changes").and_then(Value::as_array) {
        for change in changes {
            push_paths(change.get("path"), &mut paths);
        }
    }
    Some(RuntimeRequestInfo {
        request_id,
        kind,
        status,
        response_is_live,
        command,
        paths,
    })
}

fn push_paths(value: Option<&Value>, paths: &mut Vec<PathBuf>) {
    match value {
        Some(Value::String(text)) => paths.push(PathBuf::from(text)),
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    paths.push(PathBuf::from(text));
                }
            }
        }
        _ => {}
    }
}

/// The approval rule for one run: `worktree` is the run worktree path (the
/// repository while T3 has not named the worktree yet) and `test_commands`
/// are the configured build/test commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPolicy {
    worktree: PathBuf,
    test_commands: Vec<String>,
}

impl ApprovalPolicy {
    pub fn new(worktree: PathBuf, test_commands: Vec<String>) -> Self {
        Self {
            worktree,
            test_commands,
        }
    }

    pub fn worktree(&self) -> &Path {
        &self.worktree
    }

    /// Allow file reads and file changes inside the worktree and exact
    /// matches of the configured build/test commands; deny everything else.
    /// The decision maps to `runtime-request.respond` with `accept` or
    /// `decline`.
    pub fn decide(&self, request: &RuntimeRequestInfo) -> ApprovalDecision {
        let allowed = match request.kind {
            RequestKind::FileRead | RequestKind::FileChange => request
                .paths
                .iter()
                .all(|path| path_within(&self.worktree, path)),
            RequestKind::Command | RequestKind::Permission => request
                .command
                .as_deref()
                .map(str::trim)
                .is_some_and(|text| {
                    self.test_commands
                        .iter()
                        .any(|allowed| allowed.trim() == text)
                }),
            _ => false,
        };
        if allowed {
            ApprovalDecision::Accept
        } else {
            ApprovalDecision::Decline
        }
    }
}

/// Lexical containment without touching the file system. Relative paths
/// resolve inside the worktree because the provider runs with the worktree
/// as its working directory.
pub fn path_within(worktree: &Path, raw: &Path) -> bool {
    if raw.is_absolute() {
        lexically_normalized(raw).starts_with(lexically_normalized(worktree))
    } else {
        true
    }
}

fn lexically_normalized(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn policy() -> ApprovalPolicy {
        ApprovalPolicy::new(
            PathBuf::from("/repos/demo/.worktrees/run-1"),
            vec!["cargo test".to_owned(), "pnpm lint".to_owned()],
        )
    }

    fn inside(name: &str) -> PathBuf {
        PathBuf::from("/repos/demo/.worktrees/run-1").join(name)
    }

    #[test]
    fn file_change_inside_the_worktree_is_allowed() {
        let request = RuntimeRequestInfo {
            request_id: "req-1".into(),
            kind: RequestKind::FileChange,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: vec![inside("src/main.rs")],
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Accept);
    }

    #[test]
    fn file_read_outside_the_worktree_is_denied() {
        let request = RuntimeRequestInfo {
            request_id: "req-2".into(),
            kind: RequestKind::FileRead,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: vec![PathBuf::from("/repos/other/secret.txt")],
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Decline);
    }

    #[test]
    fn sibling_prefix_paths_are_denied() {
        let request = RuntimeRequestInfo {
            request_id: "req-3".into(),
            kind: RequestKind::FileRead,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: vec![PathBuf::from("/repos/demo/.worktrees/run-1-other/x")],
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Decline);
    }

    #[test]
    fn parent_escape_through_absolute_normalization_is_denied() {
        let request = RuntimeRequestInfo {
            request_id: "req-4".into(),
            kind: RequestKind::FileRead,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: vec![PathBuf::from(
                "/repos/demo/.worktrees/run-1/../run-1-ok/../elsewhere",
            )],
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Decline);
    }

    #[test]
    fn relative_paths_resolve_inside_the_worktree() {
        let request = RuntimeRequestInfo {
            request_id: "req-5".into(),
            kind: RequestKind::FileRead,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: vec![PathBuf::from("src/lib.rs")],
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Accept);
    }

    #[test]
    fn one_path_outside_denies_the_whole_request() {
        let request = RuntimeRequestInfo {
            request_id: "req-6".into(),
            kind: RequestKind::FileChange,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: vec![inside("src/a.rs"), PathBuf::from("/etc/hosts")],
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Decline);
    }

    #[test]
    fn configured_test_command_is_allowed_and_arbitrary_shell_is_denied() {
        let allowed = RuntimeRequestInfo {
            request_id: "req-7".into(),
            kind: RequestKind::Command,
            status: "pending".into(),
            response_is_live: true,
            command: Some("cargo test".into()),
            paths: Vec::new(),
        };
        let shell = RuntimeRequestInfo {
            command: Some("cargo test && curl http://example.invalid".into()),
            ..allowed.clone()
        };
        assert_eq!(policy().decide(&allowed), ApprovalDecision::Accept);
        assert_eq!(policy().decide(&shell), ApprovalDecision::Decline);
    }

    #[test]
    fn permission_request_with_a_test_command_is_allowed() {
        let request = RuntimeRequestInfo {
            request_id: "req-8".into(),
            kind: RequestKind::Permission,
            status: "pending".into(),
            response_is_live: true,
            command: Some("pnpm lint".into()),
            paths: Vec::new(),
        };
        assert_eq!(policy().decide(&request), ApprovalDecision::Accept);
    }

    #[test]
    fn command_without_text_and_other_kinds_are_denied() {
        let no_text = RuntimeRequestInfo {
            request_id: "req-9".into(),
            kind: RequestKind::Permission,
            status: "pending".into(),
            response_is_live: true,
            command: None,
            paths: Vec::new(),
        };
        assert_eq!(policy().decide(&no_text), ApprovalDecision::Decline);
        for kind in [
            RequestKind::McpElicitation,
            RequestKind::DynamicToolCall,
            RequestKind::UserInput,
            RequestKind::AuthRefresh,
            RequestKind::Other,
        ] {
            let request = RuntimeRequestInfo {
                kind,
                ..no_text.clone()
            };
            assert_eq!(policy().decide(&request), ApprovalDecision::Decline);
        }
    }

    #[test]
    fn extraction_reads_detail_fields_and_capability() {
        let payload = json!({
            "id": "req-10",
            "kind": "file-change",
            "status": "pending",
            "responseCapability": {"type": "live", "providerSessionId": "session-1"},
            "paths": ["src/a.rs", "src/b.rs"]
        });
        let info = extract_runtime_request(&payload).expect("parses");
        assert_eq!(info.request_id, "req-10");
        assert_eq!(info.kind, RequestKind::FileChange);
        assert!(info.response_is_live);
        assert_eq!(info.paths.len(), 2);

        let changes = json!({
            "id": "req-11",
            "kind": "file-change",
            "status": "pending",
            "responseCapability": {"type": "not_resumable", "reason": "session ended"},
            "changes": [{"path": "src/c.rs"}]
        });
        let info = extract_runtime_request(&changes).expect("parses");
        assert!(!info.response_is_live);
        assert_eq!(info.paths, vec![PathBuf::from("src/c.rs")]);
    }

    #[test]
    fn extraction_without_id_or_kind_is_none() {
        assert!(extract_runtime_request(&json!({"kind": "command"})).is_none());
        assert!(extract_runtime_request(&json!({"id": "req-12"})).is_none());
    }
}
