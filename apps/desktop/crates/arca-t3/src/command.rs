use crate::ids::CommandId;
use crate::ids::MessageId;
use crate::ids::ProjectId;
use crate::ids::ProviderInstanceId;
use crate::ids::RunId;
use crate::ids::RuntimeRequestId;
use crate::ids::ThreadId;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// `OrchestrationV2Actor` (`packages/contracts/src/orchestrationV2.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    User,
    Agent,
    System,
}

/// `OrchestrationV2CreationSource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreationSource {
    Web,
    Mobile,
    Mcp,
    Provider,
    Server,
}

/// `ModelSelection` (`packages/contracts/src/modelSelection.ts`): the wire struct
/// with `instanceId`, `model` and optional `options`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelection {
    pub instance_id: ProviderInstanceId,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub options: Option<Value>,
}

/// `RuntimeMode` (`packages/contracts/src/providerPolicy.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeMode {
    ApprovalRequired,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}

/// `ProviderInteractionMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderInteractionMode {
    Default,
    Plan,
}

/// One `ChatAttachment` union member (`packages/contracts/src/chatAttachment.ts`).
/// The three union members carry the same core fields and differ only in
/// validation constraints, so the discriminator stays a string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachment {
    pub r#type: String,
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub source: Option<Value>,
}

/// Delivery modes exposed by the desktop composer. Steering names the running turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DispatchMode {
    QueueAfterActive,
    #[default]
    StartImmediately,
    SteerActive {
        #[serde(rename = "targetRunId")]
        target_run_id: RunId,
    },
}

/// The client `OrchestrationV2Command` members Arca dispatches, serialized with
/// the same `type` tag and field names as the pinned TypeScript contract.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum DispatchCommand {
    #[serde(rename = "thread.create")]
    ThreadCreate(ThreadCreate),
    #[serde(rename = "message.dispatch")]
    MessageDispatch(MessageDispatch),
    #[serde(rename = "run.interrupt")]
    RunInterrupt(RunInterrupt),
    #[serde(rename = "queued-run.cancel")]
    QueuedRunCancel(QueuedRunCancel),
    #[serde(rename = "runtime-request.respond")]
    RuntimeRequestRespond(RuntimeRequestRespond),
}

/// `thread.create` (`packages/contracts/src/orchestrationV2.ts:3324-3370`).
/// The server-only `initialMessage` field is not settable by a client.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCreate {
    pub command_id: CommandId,
    pub thread_id: ThreadId,
    pub project_id: ProjectId,
    pub title: String,
    pub model_selection: ModelSelection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: ProviderInteractionMode,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub created_by: Actor,
    pub creation_source: CreationSource,
}

/// `message.dispatch` (`packages/contracts/src/orchestrationV2.ts:3610-3657`),
/// reduced to the fields Arca sends. `dispatchMode` is required on the wire.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDispatch {
    pub command_id: CommandId,
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub text: String,
    pub attachments: Vec<ChatAttachment>,
    pub dispatch_mode: DispatchMode,
    pub created_by: Actor,
    pub creation_source: CreationSource,
}

/// `run.interrupt` (`packages/contracts/src/orchestrationV2.ts:3697-3704`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInterrupt {
    pub command_id: CommandId,
    pub thread_id: ThreadId,
    pub run_id: RunId,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub hold_queue: Option<bool>,
}

/// `queued-run.cancel` (`packages/contracts/src/orchestrationV2.ts:3731-3735`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedRunCancel {
    pub command_id: CommandId,
    pub thread_id: ThreadId,
    pub run_id: RunId,
}

/// `runtime-request.respond` (`packages/contracts/src/orchestrationV2.ts:3747-3756`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeRequestRespond {
    pub command_id: CommandId,
    pub thread_id: ThreadId,
    pub request_id: RuntimeRequestId,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub decision: Option<ApprovalDecision>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub feedback: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub answers: Option<serde_json::Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub attachments_by_question_id: Option<Value>,
}

/// `ProviderApprovalDecision` (`packages/contracts/src/providerPolicy.ts:58-65`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalDecision {
    Accept,
    AcceptForSession,
    AcceptAlways,
    Decline,
    Cancel,
}

/// `orchestration.dispatchCommand` success: the committed receipt sequence
/// (`OrchestrationV2DispatchCommandResult`). It is not a completion signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandReceipt {
    pub sequence: u64,
}

/// `orchestration.launchThread` input
/// (`OrchestrationV2ThreadLaunchInput`, `packages/contracts/src/orchestrationV2.ts:4176-4196`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchThreadInput {
    pub command_id: CommandId,
    pub project_id: ProjectId,
    pub title: String,
    pub model_selection: ModelSelection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: ProviderInteractionMode,
    pub workspace_strategy: WorkspaceStrategy,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub initial_message: Option<LaunchInitialMessage>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub thread_id: Option<ThreadId>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub creation_source: Option<CreationSource>,
}

/// `OrchestrationV2ThreadLaunchWorkspaceStrategy` members Arca uses
/// (`packages/contracts/src/orchestrationV2.ts:783-808`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum WorkspaceStrategy {
    #[serde(rename = "root")]
    Root {
        #[serde(skip_serializing_if = "Option::is_none", default)]
        branch: Option<String>,
    },
    #[serde(rename = "existing_worktree")]
    ExistingWorktree {
        worktree_path: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        branch: Option<String>,
    },
    #[serde(rename = "worktree")]
    Worktree {
        base_ref: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        branch: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        start_from_origin: Option<bool>,
    },
}

/// The optional initial message of a launch. `messageId` is optional on the
/// wire and defaults server-side.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchInitialMessage {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub message_id: Option<MessageId>,
    pub text: String,
    pub attachments: Vec<ChatAttachment>,
}

/// `OrchestrationV2ThreadLaunchResult`. The projection stays an opaque JSON
/// value because Arca reads it through its own projection rules.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchThreadResult {
    pub thread_id: ThreadId,
    pub projection: Value,
    pub resumed: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub sequence: Option<u64>,
}

/// `orchestration.subscribeThread` input
/// (`OrchestrationV2SubscribeThreadInput`, lines 4340-4351), reduced to the
/// fields Arca sends: no bounded-snapshot or compaction opt-ins.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeThreadInput {
    pub thread_id: ThreadId,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub after_sequence: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub request_completion_marker: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_command_serializes_with_contract_field_names() {
        let command = DispatchCommand::MessageDispatch(MessageDispatch {
            command_id: CommandId::new("cmd-1"),
            thread_id: ThreadId::new("thread-1"),
            message_id: MessageId::new("msg-1"),
            text: "Fix the failing test".to_string(),
            attachments: Vec::new(),
            dispatch_mode: DispatchMode::QueueAfterActive,
            created_by: Actor::User,
            creation_source: CreationSource::Web,
        });
        let json = serde_json::to_value(&command).unwrap();
        assert_eq!(json["type"], "message.dispatch");
        assert_eq!(json["commandId"], "cmd-1");
        assert_eq!(json["threadId"], "thread-1");
        assert_eq!(json["messageId"], "msg-1");
        assert_eq!(json["dispatchMode"]["type"], "queue_after_active");
        assert_eq!(json["createdBy"], "user");
        assert_eq!(json["creationSource"], "web");
        assert_eq!(json["attachments"], serde_json::json!([]));
    }

    #[test]
    fn thread_create_nulls_optional_workspace_fields() {
        let command = DispatchCommand::ThreadCreate(ThreadCreate {
            command_id: CommandId::new("cmd-2"),
            thread_id: ThreadId::new("thread-2"),
            project_id: ProjectId::new("project-1"),
            title: "T".to_string(),
            model_selection: ModelSelection {
                instance_id: ProviderInstanceId::new("codex-default"),
                model: "gpt-6.2".to_string(),
                options: None,
            },
            runtime_mode: RuntimeMode::ApprovalRequired,
            interaction_mode: ProviderInteractionMode::Default,
            branch: None,
            worktree_path: None,
            created_by: Actor::User,
            creation_source: CreationSource::Web,
        });
        let json = serde_json::to_value(&command).unwrap();
        assert_eq!(json["type"], "thread.create");
        assert_eq!(json["branch"], serde_json::Value::Null);
        assert_eq!(json["worktreePath"], serde_json::Value::Null);
        assert_eq!(json["modelSelection"]["instanceId"], "codex-default");
        assert_eq!(json["runtimeMode"], "approval-required");
    }

    #[test]
    fn launch_thread_worktree_strategy_uses_tagged_shape() {
        let input = LaunchThreadInput {
            command_id: CommandId::new("cmd-3"),
            project_id: ProjectId::new("project-1"),
            title: "T".to_string(),
            model_selection: ModelSelection {
                instance_id: ProviderInstanceId::new("codex-default"),
                model: "gpt-6.2".to_string(),
                options: None,
            },
            runtime_mode: RuntimeMode::AutoAcceptEdits,
            interaction_mode: ProviderInteractionMode::Default,
            workspace_strategy: WorkspaceStrategy::Worktree {
                base_ref: "abc1234".to_string(),
                branch: Some("arca/task".to_string()),
                start_from_origin: None,
            },
            initial_message: Some(LaunchInitialMessage {
                message_id: None,
                text: "hello".to_string(),
                attachments: Vec::new(),
            }),
            thread_id: None,
            creation_source: None,
        };
        let json = serde_json::to_value(&input).unwrap();
        assert_eq!(json["workspaceStrategy"]["type"], "worktree");
        assert_eq!(json["workspaceStrategy"]["baseRef"], "abc1234");
        assert_eq!(json["initialMessage"]["text"], "hello");
        assert!(json.get("messageId").is_none());
        assert!(
            json.get("initialMessage")
                .map(|m| m.get("messageId"))
                .unwrap()
                .is_none()
        );
    }
}
