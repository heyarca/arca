use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Discard an IPC response if its generation no longer matches the active relay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Scoped<T> {
    pub generation: u32,
    pub value: T,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct DeviceAuthorization {
    pub user_code: String,
    pub verification_url: String,
    pub interval_seconds: u32,
    pub expires_in_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DevicePoll {
    Pending { interval_seconds: u32 },
    Authorized { account: GitHubAccount },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct GitHubAccount {
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RelayRepository {
    pub full_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct RelayConnection {
    pub account: GitHubAccount,
    pub repository: RelayRepository,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MeetingList {
    Ready {
        meetings: Vec<MeetingSummary>,
    },
    Empty,
    Offline {
        meetings: Option<Vec<MeetingSummary>>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MeetingRead {
    Ready { meeting: Box<Meeting> },
    Missing,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MeetingSummary {
    pub uid: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub state_raw: String,
    pub source_raw: String,
    pub duration: f64,
    pub meeting_app: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    pub summary: MeetingSummary,
    pub segments: Vec<TranscriptSegment>,
    pub rough_markdown: Option<String>,
    pub enhanced_markdown: Option<String>,
    pub summary_markdown: Option<String>,
    pub decisions: Option<Vec<String>>,
    pub action_items: Option<Vec<MeetingActionItem>>,
    pub omitted_note_sections: Vec<MeetingNoteSection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MeetingNoteSection {
    Decisions,
    ActionItems,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub channel_raw: String,
    pub speaker_key: Option<String>,
    pub speaker_name: Option<String>,
    pub is_final: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MeetingActionItem {
    pub id: Option<String>,
    pub text: String,
    pub assignee_name: Option<String>,
    pub due: Option<f64>, // Swift Date stores seconds since 2001-01-01T00:00:00Z here.
    pub due_text: Option<String>,
    #[serde(rename = "todoTaskUID")]
    pub todo_task_uid: Option<String>,
    #[serde(rename = "calendarEventID")]
    pub calendar_event_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RelayError {
    #[error("Could not initialize the GitHub relay.")]
    Initialization,
    #[error("GitHub authorization is not available in this build.")]
    NotConfigured,
    #[error("Sign in to Arca before attaching a GitHub repository.")]
    NoProfile,
    #[error("Start GitHub authorization first.")]
    NoDeviceFlow,
    #[error("GitHub authorization expired.")]
    DeviceFlowExpired,
    #[error("GitHub authorization was denied.")]
    DeviceFlowDenied,
    #[error("The GitHub token is missing or no longer valid.")]
    InvalidToken,
    #[error("The GitHub account does not match the confirmed account.")]
    WrongAccount,
    #[error("Choose a private GitHub repository.")]
    PublicRepository,
    #[error("The GitHub repository is unavailable to this account.")]
    RepositoryUnavailable,
    #[error("Confirm a GitHub repository first.")]
    NotAttached,
    #[error("The GitHub connection changed before the request completed.")]
    Stale,
    #[error("The GitHub repository changed while reading meetings. Refresh the list.")]
    RevisionChanged,
    #[error("GitHub refused this request.")]
    Forbidden,
    #[error("GitHub rate limited this request. Try again later.")]
    RateLimited { retry_after_seconds: Option<u32> },
    #[error("GitHub is offline or unreachable.")]
    Offline,
    #[error("GitHub returned HTTP {status}.")]
    Http { status: u16 },
    #[error("GitHub returned more data than Arca can read in one response.")]
    ResponseTooLarge,
    #[error("GitHub returned an unexpected response.")]
    InvalidResponse,
    #[error("Could not access the saved GitHub connection.")]
    Persistence,
    #[error("The sessions entry is not a directory.")]
    InvalidSessionsDirectory,
    #[error("GitHub did not return a complete repository tree.")]
    IncompleteTree,
    #[error("The sessions directory exceeds the Arca listing limit.")]
    DirectoryLimit,
    #[error("The meeting data could not be read.")]
    InvalidMeeting,
}
