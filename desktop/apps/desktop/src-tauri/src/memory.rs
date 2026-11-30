//! Native bridge to the device-local memory store. The store file lives in the
//! app data directory; every command runs its blocking CRUD on a worker thread.
//! The graph is local, so these commands need no linked account.

use arca_memory::{
    MemoryError, MemoryGraph, MemoryNode, MemoryNodeKind, MemoryStore, NewMemoryNode,
};
use serde::Serialize;
use tauri::{AppHandle, Manager};

/// Typed command error; the kinds match the shared `DesktopError` shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum MemoryCommandError {
    Store,
    BlankLabel,
    SelfLink,
    StrengthOutOfRange,
    UnknownNode,
}

impl From<MemoryError> for MemoryCommandError {
    fn from(error: MemoryError) -> Self {
        match error {
            MemoryError::BlankLabel => Self::BlankLabel,
            MemoryError::SelfLink => Self::SelfLink,
            MemoryError::StrengthOutOfRange => Self::StrengthOutOfRange,
            MemoryError::UnknownNode => Self::UnknownNode,
            MemoryError::Store => Self::Store,
        }
    }
}

/// The managed store, created during setup.
pub(crate) struct MemoryHandle {
    store: MemoryStore,
}

pub(crate) fn initialize(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let path = app.path().app_data_dir()?.join("memory.sqlite3");
    let store = MemoryStore::open(&path)
        .map_err(|error| format!("The memory store could not be opened: {error}"))?;
    app.manage(MemoryHandle { store });
    Ok(())
}

/// Runs one blocking store call on a worker thread.
async fn run<T>(
    app: &AppHandle,
    call: impl FnOnce(&MemoryStore) -> Result<T, MemoryError> + Send + 'static,
) -> Result<T, MemoryCommandError>
where
    T: Send + 'static,
{
    let store = app
        .try_state::<MemoryHandle>()
        .map(|handle| handle.store.clone())
        .ok_or(MemoryCommandError::Store)?;
    let result =
        tauri::async_runtime::spawn_blocking(move || call(&store).map_err(Into::into)).await;
    result.unwrap_or_else(|_| Err(MemoryCommandError::Store))
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_list_nodes(app: AppHandle) -> Result<MemoryGraph, MemoryCommandError> {
    run(&app, |store| store.list()).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_add_node(
    app: AppHandle,
    label: String,
    kind: MemoryNodeKind,
    text: Option<String>,
    source: Option<String>,
) -> Result<MemoryNode, MemoryCommandError> {
    let mut memory = NewMemoryNode::new(label, kind);
    if let Some(text) = text {
        memory = memory.with_text(text);
    }
    if let Some(source) = source {
        memory = memory.with_source(source);
    }
    run(&app, move |store| store.add(memory)).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_forget_node(
    app: AppHandle,
    id: String,
) -> Result<bool, MemoryCommandError> {
    run(&app, move |store| store.forget(&id)).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn memory_search(
    app: AppHandle,
    query: String,
) -> Result<Vec<MemoryNode>, MemoryCommandError> {
    run(&app, move |store| store.search(&query)).await
}
