//! Device-local chat for the Chat screen. Threads and messages persist in the
//! app data directory through arca-chat; replies stream from the user's own
//! model key (a 0600 secret file in the app data directory or the login
//! Keychain) through the Anthropic Messages API, with the OpenAI Responses API
//! as the fallback. Keys never appear in IPC errors.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arca_chat::{ChatClient, ChatError, ChatStore, Provider, from_secret_file, from_store};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use url::Url;

use crate::profile;

const ANTHROPIC_KEY_FILE: &str = "chat-anthropic-key";
const OPENAI_KEY_FILE: &str = "chat-openai-key";
const KEYCHAIN_ANTHROPIC_ACCOUNT: &str = "chat.anthropic";
const KEYCHAIN_OPENAI_ACCOUNT: &str = "chat.openai";

pub(crate) type ChatThread = arca_chat::ChatThread;
pub(crate) type ChatMessage = arca_chat::ChatMessage;

pub(crate) fn initialize(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let directory = app.path().app_data_dir()?;
    let store = Arc::new(ChatStore::open(directory.join("chat.db"))?);
    app.manage(ChatService { store, directory });
    Ok(())
}

struct ChatService {
    store: Arc<ChatStore>,
    directory: PathBuf,
}

fn service(app: &AppHandle) -> Result<State<'_, ChatService>, ChatCommandError> {
    app.try_state::<ChatService>()
        .ok_or(ChatCommandError::Unavailable)
}

/// Blocking store work stays off the async runtime's worker threads.
async fn blocking<T, F>(task: F) -> Result<T, ChatCommandError>
where
    F: FnOnce() -> Result<T, ChatError> + Send + 'static,
    T: Send + 'static,
{
    match tauri::async_runtime::spawn_blocking(task).await {
        Ok(result) => result.map_err(ChatCommandError::from),
        Err(_) => Err(ChatCommandError::Persistence),
    }
}

/// One streamed reply piece, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ChatStreamFrame {
    Delta { text: String },
}

/// Typed command error. Only safe metadata crosses IPC: no paths, endpoints,
/// or key material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ChatCommandError {
    /// No model key is provisioned.
    NotConfigured,
    /// A provisioned key source is broken.
    KeySource,
    /// The chat service failed to start.
    Unavailable,
    /// Local storage failed.
    Persistence,
    NotFound,
    InvalidInput,
    /// The model service answered HTTP {status}.
    Api {
        status: u16,
    },
    /// The model reported an error for this request.
    Provider,
    /// The model reply could not be understood.
    InvalidResponse,
}

impl From<ChatError> for ChatCommandError {
    fn from(error: ChatError) -> Self {
        match error {
            ChatError::Persistence => Self::Persistence,
            ChatError::NotFound => Self::NotFound,
            ChatError::Transport => Self::Unavailable,
            ChatError::Api { status } => Self::Api { status },
            ChatError::Provider => Self::Provider,
            ChatError::InvalidResponse => Self::InvalidResponse,
        }
    }
}

fn load_key(
    file: &Path,
    store: &dyn arca_core::secrets::SecretStore,
    account: &str,
) -> Result<Option<arca_chat::ApiKey>, ChatCommandError> {
    match from_secret_file(file).map_err(|_| ChatCommandError::KeySource)? {
        Some(found) => Ok(Some(found)),
        None => from_store(store, account).map_err(|_| ChatCommandError::KeySource),
    }
}

/// The Anthropic key wins; the OpenAI key is the fallback. With neither, chat
/// is not configured.
fn resolve_client(directory: &Path) -> Result<ChatClient, ChatCommandError> {
    let keychain = profile::keychain();
    if let Some(api_key) = load_key(
        &directory.join(ANTHROPIC_KEY_FILE),
        &keychain,
        KEYCHAIN_ANTHROPIC_ACCOUNT,
    )? {
        return ChatClient::new(
            Provider::Anthropic,
            Url::parse(arca_chat::DEFAULT_ANTHROPIC_ENDPOINT)
                .map_err(|_| ChatCommandError::Unavailable)?,
            arca_chat::DEFAULT_ANTHROPIC_MODEL.to_owned(),
            api_key,
        )
        .map_err(ChatCommandError::from);
    }
    if let Some(api_key) = load_key(
        &directory.join(OPENAI_KEY_FILE),
        &keychain,
        KEYCHAIN_OPENAI_ACCOUNT,
    )? {
        return ChatClient::new(
            Provider::OpenAI,
            Url::parse(arca_chat::DEFAULT_OPENAI_ENDPOINT)
                .map_err(|_| ChatCommandError::Unavailable)?,
            arca_chat::DEFAULT_OPENAI_MODEL.to_owned(),
            api_key,
        )
        .map_err(ChatCommandError::from);
    }
    Err(ChatCommandError::NotConfigured)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn chat_create_thread(app: AppHandle) -> Result<ChatThread, ChatCommandError> {
    let store = Arc::clone(&service(&app)?.store);
    blocking(move || store.create_thread("")).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn chat_send_message(
    app: AppHandle,
    thread_id: String,
    text: String,
    on_delta: Channel<ChatStreamFrame>,
) -> Result<ChatMessage, ChatCommandError> {
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err(ChatCommandError::InvalidInput);
    }
    let service = service(&app)?;
    let store = Arc::clone(&service.store);
    let stored_thread_id = thread_id.clone();
    blocking(move || store.append_message(&stored_thread_id, arca_chat::ChatRole::User, &text))
        .await?;

    let client = resolve_client(&service.directory)?;
    let store = Arc::clone(&service.store);
    let stored_thread_id = thread_id.clone();
    let history = blocking(move || store.read_thread(&stored_thread_id))
        .await?
        .ok_or(ChatCommandError::NotFound)?
        .messages
        .into_iter()
        .map(|message| arca_chat::Turn {
            role: message.role,
            text: message.markdown,
        })
        .collect::<Vec<_>>();
    let reply = client
        .stream_reply(&history, |delta| {
            let _ = on_delta.send(ChatStreamFrame::Delta {
                text: delta.to_owned(),
            });
        })
        .await?;
    let store = Arc::clone(&service.store);
    blocking(move || store.append_message(&thread_id, arca_chat::ChatRole::Assistant, &reply)).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn chat_list_threads(app: AppHandle) -> Result<Vec<ChatThread>, ChatCommandError> {
    let store = Arc::clone(&service(&app)?.store);
    blocking(move || store.list_threads()).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn chat_read_thread(
    app: AppHandle,
    thread_id: String,
) -> Result<ChatThread, ChatCommandError> {
    let store = Arc::clone(&service(&app)?.store);
    blocking(move || store.read_thread(&thread_id))
        .await?
        .ok_or(ChatCommandError::NotFound)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn chat_delete_thread(
    app: AppHandle,
    thread_id: String,
) -> Result<(), ChatCommandError> {
    let store = Arc::clone(&service(&app)?.store);
    if blocking(move || store.delete_thread(&thread_id)).await? {
        Ok(())
    } else {
        Err(ChatCommandError::NotFound)
    }
}
