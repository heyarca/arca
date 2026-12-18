//! The runtime request approval policy. Codex inside T3 asks Arca to approve
//! commands, file reads, file changes and permissions. The adapter answers
//! from one narrow rule: with a verified live session and a known run
//! worktree, file reads and file changes whose complete, readable target
//! paths all stay inside the worktree are allowed, and a command request
//! whose exact text matches one configured build/test command is allowed.
//! Everything else is denied (docs/rust-rewrite/t3.md, Arca narrows Codex
//! approvals). The pinned request payload carries no paths or command for
//! real Codex approvals, so those decline; what is being approved arrives
//! in the request detail fields when the server sends them.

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

/// Whether the payload names a live provider session that can take the
/// answer right now. A missing capability is not live: an unverifiable
/// capability is never treated as an answerable session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Live,
    Unavailable,
}

/// One pending runtime request, reduced to what the decision needs.
///
/// `paths` is `None` when the payload carries target entries that could not
/// be read completely (malformed shapes are never discarded into an
/// apparently-authoritative empty set), and `Some` with the parsed paths
/// otherwise; an empty `Some` means the payload named no targets at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRequestInfo {
    pub request_id: String,
    pub kind: RequestKind,
    pub status: String,
    pub capability: Capability,
    /// The live provider session the answer is bound to, when the payload
    /// names one.
    pub session: Option<String>,
    pub command: Option<String>,
    pub paths: Option<Vec<PathBuf>>,
}

/// Parses a `runtime-request.updated` payload. Returns `None` when the
/// payload has no request id or kind, so no meaningful answer exists.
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
    let capability = match payload
        .get("responseCapability")
        .and_then(|capability| capability.get("type"))
        .and_then(Value::as_str)
    {
        Some("live") => Capability::Live,
        _ => Capability::Unavailable,
    };
    let session = payload
        .get("responseCapability")
        .and_then(|capability| capability.get("providerSessionId"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let command = payload
        .get("command")
        .or_else(|| payload.get("prompt"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let paths = extract_paths(payload);
    Some(RuntimeRequestInfo {
        request_id,
        kind,
        status,
        capability,
        session,
        command,
        paths,
    })
}

/// Reads the target paths of the request. `None` means the payload carries
/// target shapes that could not be read completely.
fn extract_paths(payload: &Value) -> Option<Vec<PathBuf>> {
    let mut paths = Vec::new();
    if let Some(single) = payload.get("path") {
        paths.push(PathBuf::from(single.as_str()?));
    }
    if let Some(list) = payload.get("paths") {
        for item in list.as_array()? {
            paths.push(PathBuf::from(item.as_str()?));
        }
    }
    if let Some(changes) = payload.get("changes") {
        for change in changes.as_array()? {
            paths.push(PathBuf::from(change.get("path").and_then(Value::as_str)?));
        }
    }
    Some(paths)
}

/// The approval rule for one run. `worktree` is the run worktree path; when
/// it is unknown (`None`) nothing that touches the filesystem or runs a
/// command can be verified, so every such request declines. There is no
/// repository-root fallback: an unpinned worktree is not a sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPolicy {
    worktree: Option<PathBuf>,
    test_commands: Vec<String>,
}

impl ApprovalPolicy {
    pub fn new(worktree: Option<PathBuf>, test_commands: Vec<String>) -> Self {
        Self {
            worktree,
            test_commands,
        }
    }

    pub fn worktree(&self) -> Option<&Path> {
        self.worktree.as_deref()
    }

    /// The only supported wire verdict on this pin, re-derived at every
    /// send: stored decisions are never trusted.
    pub fn current_decision() -> ApprovalDecision {
        Self::unsupported_verdict()
    }

    fn unsupported_verdict() -> ApprovalDecision {
        ApprovalDecision::Decline
    }

    /// The wire spelling of the only supported verdict.
    pub fn current_decision_wire() -> &'static str {
        "decline"
    }

    /// Declines every grant. On the pinned T3 Codex adapter a runtime
    /// request payload names an id, kind, status and response capability
    /// but carries no authoritative targets, argv, working directory,
    /// session binding or sandbox attestation, so no requested operation
    /// can be verified well enough to accept. Reads, edits and configured
    /// commands proceed under the provider's own approval-required policy;
    /// restoring adapter-side grants requires verified structured targets,
    /// argv, session, sandbox and cwd, none of which this pin exposes.
    pub fn decide(&self, request: &RuntimeRequestInfo) -> ApprovalDecision {
        log::debug!(
            "runtime request {} kind {:?}: grants are not supported on this pin and are declined",
            request.request_id,
            request.kind
        );
        ApprovalDecision::Decline
    }
}

/// Lexical containment without touching the file system. Only absolute paths
/// reach this function; constraining symlink targets, rename endpoints and
/// new-file parents is the executing sandbox's boundary, not a lexical one.
pub fn path_within(worktree: &Path, raw: &Path) -> bool {
    if raw.is_absolute() {
        lexically_normalized(raw).starts_with(lexically_normalized(worktree))
    } else {
        false
    }
}

pub(crate) fn lexically_normalized(path: &Path) -> PathBuf {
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

/// The wire spelling of an approval decision, used for durable intent
/// records.
pub trait DecisionWire {
    fn to_wire(&self) -> &'static str;
}

impl DecisionWire for ApprovalDecision {
    fn to_wire(&self) -> &'static str {
        match self {
            ApprovalDecision::Accept => "accept",
            ApprovalDecision::AcceptForSession => "acceptForSession",
            ApprovalDecision::AcceptAlways => "acceptAlways",
            ApprovalDecision::Decline => "decline",
            ApprovalDecision::Cancel => "cancel",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    const WORKTREE: &str = "/repos/demo/.worktrees/run-1";

    fn policy() -> ApprovalPolicy {
        ApprovalPolicy::new(
            Some(PathBuf::from(WORKTREE)),
            vec!["cargo test".to_owned(), "pnpm lint".to_owned()],
        )
    }

    fn info(
        kind: RequestKind,
        command: Option<&str>,
        paths: Option<Vec<PathBuf>>,
    ) -> RuntimeRequestInfo {
        RuntimeRequestInfo {
            request_id: "req-1".into(),
            kind,
            status: "pending".into(),
            capability: Capability::Live,
            session: Some("session-1".into()),
            command: command.map(str::to_owned),
            paths,
        }
    }

    #[test]
    fn every_grant_declines_on_this_pin() {
        // The pinned payload carries no authoritative targets, argv, session
        // binding, sandbox attestation or cwd, so nothing is acceptable.
        for request in [
            info(
                RequestKind::FileChange,
                None,
                Some(vec![PathBuf::from(format!("{WORKTREE}/src/main.rs"))]),
            ),
            info(
                RequestKind::FileRead,
                None,
                Some(vec![PathBuf::from("/etc/hosts")]),
            ),
            info(RequestKind::Command, Some("cargo test"), None),
            info(RequestKind::Permission, Some("cargo test"), None),
            info(RequestKind::McpElicitation, None, None),
            info(RequestKind::UserInput, None, None),
            info(RequestKind::Other, None, None),
        ] {
            assert_eq!(
                policy().decide(&request),
                ApprovalDecision::Decline,
                "kind {:?} must decline",
                request.kind
            );
        }
    }

    #[test]
    fn an_unknown_worktree_changes_nothing_because_nothing_is_allowed() {
        let bare = ApprovalPolicy::new(None, vec!["cargo test".to_owned()]);
        let file = info(
            RequestKind::FileChange,
            None,
            Some(vec![PathBuf::from("/repos/demo/.worktrees/run-1/src/a.rs")]),
        );
        assert_eq!(bare.decide(&file), ApprovalDecision::Decline);
    }

    #[test]
    fn extraction_is_strict_about_shapes_and_capability() {
        let pinned = json!({
            "id": "req-2", "kind": "file-change", "status": "pending",
            "responseCapability": {"type": "live", "providerSessionId": "s1"}
        });
        let info = extract_runtime_request(&pinned).expect("parses");
        assert_eq!(info.kind, RequestKind::FileChange);
        assert_eq!(info.capability, Capability::Live);
        assert_eq!(info.session.as_deref(), Some("s1"));
        assert_eq!(info.paths, Some(Vec::new()));

        let malformed = json!({
            "id": "req-3", "kind": "file-read", "status": "pending",
            "responseCapability": {"type": "live"},
            "paths": [42, "/repos/other/file"]
        });
        let info = extract_runtime_request(&malformed).expect("parses");
        assert_eq!(info.paths, None, "a malformed target set is unreadable");

        let no_capability = json!({
            "id": "req-4", "kind": "file-change", "status": "pending",
            "paths": ["/repos/demo/.worktrees/run-1/src/a.rs"]
        });
        let info = extract_runtime_request(&no_capability).expect("parses");
        assert_eq!(
            info.capability,
            Capability::Unavailable,
            "a missing capability is not live"
        );
        assert_eq!(info.session, None);

        let not_resumable = json!({
            "id": "req-5", "kind": "file-change", "status": "pending",
            "responseCapability": {"type": "not_resumable", "reason": "session ended"},
            "paths": ["/x"]
        });
        let info = extract_runtime_request(&not_resumable).expect("parses");
        assert_eq!(info.capability, Capability::Unavailable);

        assert!(extract_runtime_request(&json!({"kind": "command"})).is_none());
        assert!(extract_runtime_request(&json!({"id": "req-6"})).is_none());

        let changes = json!({
            "id": "req-7", "kind": "file-change", "status": "pending",
            "responseCapability": {"type": "live"},
            "changes": [{"operation": "write", "path": "src/c.rs"}, {"operation": "delete"}]
        });
        let info = extract_runtime_request(&changes).expect("parses");
        assert_eq!(info.paths, None, "a change without a path is unreadable");
    }
}
