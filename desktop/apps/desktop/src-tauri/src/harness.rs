//! Native bridge to the per-user Harness v3 service (docs/rust-rewrite/t3.md option A). The
//! service is reached only through the per-user Unix socket under the home directory, with
//! no bearer secret: the socket peer credential and the provisioned service identity
//! authenticate the daemon. Every command resolves the linked identity from the sign-in
//! state and refuses to act without one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use arca_core::harness::{HarnessClient, HarnessClientError, StreamItem};
use arca_harness_api::{
    ApprovalDecision, ApprovalId, ApprovalRespondRequest, ApprovalSummary, CreateRunRequest,
    DEFAULT_SOCKET_PATH, IdempotencyKey, PostMessageRequest, ProjectId, RunId, RunList, RunSummary,
    ServiceIdentity, StopRunRequest, UserId,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tokio::sync::{Notify, watch};

/// The per-user Harness socket under the home directory.
const HARNESS_SOCKET_ENV: &str = "ARCA_HARNESS_SOCKET";

/// Typed command error. The kinds are shaped exactly like the shared `DesktopError` additions
/// the harness commands need, so the generated bindings and the UI mapping stay stable if
/// they move into that type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum HarnessCommandError {
    Harness { error: HarnessClientError },
    HarnessUnsafeSocket,
    HarnessIdentityMismatch,
    HarnessNotSetUp,
    HarnessNotLinked,
    HarnessUnavailable,
}

impl From<HarnessClientError> for HarnessCommandError {
    fn from(error: HarnessClientError) -> Self {
        match error {
            HarnessClientError::Transport => Self::HarnessUnavailable,
            HarnessClientError::UnsafeSocket => Self::HarnessUnsafeSocket,
            HarnessClientError::IdentityMismatch => Self::HarnessIdentityMismatch,
            error => Self::Harness { error },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HarnessStatus {
    configured: bool,
    reachable: bool,
}

/// One item delivered to a subscribed webview, in stream order. The stream ends with `End`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum HarnessStreamItem {
    Event {
        event: arca_harness_api::RunEvent,
    },
    Snapshot {
        run: RunSummary,
        events: Vec<arca_harness_api::RunEvent>,
    },
    /// A fatal stream failure, redacted to the client error kind.
    Error {
        error: HarnessClientError,
    },
    End {
        last_event_sequence: u64,
    },
}

/// A client bound to the linked user's bearer secret.
#[derive(Debug)]
struct HarnessConnection {
    client: HarnessClient,
}

/// Parses the configured Harness endpoint.
/// Resolves the per-user Harness socket path: the home directory joined with the contract's
/// default socket path, or the `ARCA_HARNESS_SOCKET` endpoint override.
fn harness_socket_path() -> Result<PathBuf, HarnessCommandError> {
    match std::env::var(HARNESS_SOCKET_ENV) {
        Ok(raw) if !raw.trim().is_empty() => Ok(PathBuf::from(raw)),
        _ => {
            let home =
                std::env::var("HOME").map_err(|_| HarnessCommandError::HarnessUnsafeSocket)?;
            Ok(Path::new(&home).join(DEFAULT_SOCKET_PATH))
        }
    }
}

/// Freshness fence for native work: subscriptions and replies stay valid only while the
/// sampled owner generation is still current.
#[derive(Clone)]
struct OwnerGuard {
    generation: u64,
    changes: watch::Receiver<u64>,
}

impl OwnerGuard {
    fn current(&self) -> bool {
        *self.changes.borrow() == self.generation
    }
}

/// Samples the owner fence; None while the session is suspended or signed out.
fn owner_guard(app: &AppHandle) -> Result<OwnerGuard, HarnessCommandError> {
    let sign_in = app.state::<crate::sign_in::ProfileSignIn>();
    let fence = sign_in
        .owner_fence()
        .ok_or(HarnessCommandError::HarnessNotLinked)?;
    Ok(OwnerGuard {
        generation: fence.generation,
        changes: sign_in.owner_changes(),
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Registry of live subscriptions, keyed by subscription id.
type Subscriptions = Arc<Mutex<HashMap<u64, Arc<Notify>>>>;

fn unregister(subscriptions: &Subscriptions, subscription_id: u64) {
    lock(subscriptions).remove(&subscription_id);
}

/// Managed state of the harness bridge. Created on first use.
struct HarnessBridge {
    socket: PathBuf,
    subscriptions: Subscriptions,
    next_subscription: AtomicU64,
}

impl HarnessBridge {
    fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            subscriptions: Arc::default(),
            next_subscription: AtomicU64::new(1),
        }
    }

    fn register(&self) -> (u64, Arc<Notify>) {
        let subscription_id = self.next_subscription.fetch_add(1, Ordering::Relaxed);
        let cancel = Arc::new(Notify::new());
        lock(&self.subscriptions).insert(subscription_id, Arc::clone(&cancel));
        (subscription_id, cancel)
    }
}

/// The managed bridge, created on first use.
fn bridge(app: &AppHandle) -> Result<tauri::State<'_, HarnessBridge>, HarnessCommandError> {
    if app.try_state::<HarnessBridge>().is_none() {
        app.manage(HarnessBridge::new(harness_socket_path()?));
    }
    Ok(app.state::<HarnessBridge>())
}

/// Resolves the connection for the fenced linked owner. The socket client verifies the
/// daemon identity against the fence issuer and user before the first call.
fn resolved_with(
    socket: &Path,
    app: &AppHandle,
) -> Result<(HarnessConnection, crate::sign_in::OwnerFence), HarnessCommandError> {
    let fence = app
        .state::<crate::sign_in::ProfileSignIn>()
        .owner_fence()
        .ok_or(HarnessCommandError::HarnessNotLinked)?;
    let client = HarnessClient::local(
        socket.to_path_buf(),
        ServiceIdentity {
            issuer: fence.issuer.clone(),
            user_id: UserId(fence.user.clone()),
        },
    )?;
    Ok((HarnessConnection { client }, fence))
}

fn resolved(
    app: &AppHandle,
) -> Result<(HarnessConnection, crate::sign_in::OwnerFence), HarnessCommandError> {
    let socket = bridge(app)?.socket.clone();
    resolved_with(&socket, app)
}

/// Runs one harness call under the owner fence. The reply is refused when the owner
/// generation changed while the credentials were read or the call was in flight.
async fn fenced_call<T, F>(
    app: &AppHandle,
    call: impl FnOnce(HarnessConnection) -> F,
) -> Result<T, HarnessCommandError>
where
    F: std::future::Future<Output = Result<T, HarnessCommandError>>,
{
    let guard = owner_guard(app)?;
    let (connection, _) = resolved(app)?;
    if !guard.current() {
        return Err(HarnessCommandError::HarnessNotLinked);
    }
    checked_reply(&guard, call(connection).await)
}

/// A reply is delivered only under the fence it was issued with.
fn checked_reply<T>(
    guard: &OwnerGuard,
    result: Result<T, HarnessCommandError>,
) -> Result<T, HarnessCommandError> {
    if guard.current() {
        result
    } else {
        Err(HarnessCommandError::HarnessNotLinked)
    }
}

/// Forwards one client events stream into `sink` in order until the run ends, the owner
/// fence changes, the sink fails, or the subscription is cancelled. A cancelled or fenced-out
/// subscription sends no `End`; a fatal stream failure sends one redacted `Error` item.
fn fenced(changes: &watch::Receiver<u64>, fence: u64) -> bool {
    *changes.borrow() == fence
}

async fn stream_into(
    client: HarnessClient,
    run_id: RunId,
    last_event_id: Option<u64>,
    cancel: Arc<Notify>,
    fence: u64,
    mut changes: watch::Receiver<u64>,
    mut sink: impl FnMut(HarnessStreamItem) -> bool,
) {
    // The delivered cursor starts at the resume position so a stream that ends without new
    // items still reports where the subscription stands.
    let mut cursor = last_event_id.unwrap_or(0);
    if !fenced(&changes, fence) {
        return;
    }
    let mut events = std::pin::pin!(client.events(run_id, last_event_id));
    loop {
        tokio::select! {
            _ = cancel.notified() => return,
            // Wakes the parked stream on an owner change; the checks below run first.
            _ = changes.changed() => {}
            item = events.next() => match item {
                Some(Ok(StreamItem::Event(event))) => {
                    cursor = event.sequence;
                    if !fenced(&changes, fence) {
                        return;
                    }
                    if !sink(HarnessStreamItem::Event { event }) {
                        return;
                    }
                }
                Some(Ok(StreamItem::Snapshot { run, events })) => {
                    cursor = run
                        .last_event_sequence
                        .max(events.last().map_or(0, |event| event.sequence));
                    if !fenced(&changes, fence) {
                        return;
                    }
                    if !sink(HarnessStreamItem::Snapshot { run, events }) {
                        return;
                    }
                }
                Some(Err(error)) => {
                    if !fenced(&changes, fence) {
                        return;
                    }
                    sink(HarnessStreamItem::Error { error });
                    return;
                }
                None => break,
            },
        }
        if !fenced(&changes, fence) {
            return;
        }
    }
    sink(HarnessStreamItem::End {
        last_event_sequence: cursor,
    });
}

async fn list_runs(connection: &HarnessConnection) -> Result<RunList, HarnessCommandError> {
    Ok(connection.client.list_runs().await?)
}

async fn create_run(
    connection: &HarnessConnection,
    request: CreateRunRequest,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(connection.client.create_run(request).await?)
}

async fn get_run(
    connection: &HarnessConnection,
    run_id: RunId,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(connection.client.get_run(&run_id).await?)
}

async fn post_message(
    connection: &HarnessConnection,
    run_id: RunId,
    request: PostMessageRequest,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(connection.client.post_message(&run_id, request).await?)
}

async fn stop_run(
    connection: &HarnessConnection,
    run_id: RunId,
    request: StopRunRequest,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(connection.client.stop_run(&run_id, request).await?)
}

async fn respond_approval(
    connection: &HarnessConnection,
    approval_id: ApprovalId,
    request: ApprovalRespondRequest,
) -> Result<ApprovalSummary, HarnessCommandError> {
    Ok(connection
        .client
        .respond_approval(&approval_id, request)
        .await?)
}

/// Probes the service through the run list. Any answer that decodes as a Harness response
/// means the service is reachable; only transport failures report it as down.
async fn status_of(connection: Result<HarnessConnection, HarnessCommandError>) -> HarnessStatus {
    let Ok(connection) = connection else {
        return HarnessStatus {
            configured: false,
            reachable: false,
        };
    };
    let reachable = !matches!(
        connection.client.list_runs().await,
        Err(HarnessClientError::Transport) | Err(HarnessClientError::Unavailable)
    );
    HarnessStatus {
        configured: true,
        reachable,
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_status(app: AppHandle) -> Result<HarnessStatus, HarnessCommandError> {
    let socket = bridge(&app)?.socket.clone();
    let guard = owner_guard(&app)?;
    let (connection, _) = resolved_with(&socket, &app)?;
    if !guard.current() {
        return Ok(HarnessStatus {
            configured: false,
            reachable: false,
        });
    }
    let status = status_of(Ok(connection)).await;
    if guard.current() {
        Ok(status)
    } else {
        Ok(HarnessStatus {
            configured: false,
            reachable: false,
        })
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_list_runs(app: AppHandle) -> Result<RunList, HarnessCommandError> {
    fenced_call(
        &app,
        |connection| async move { list_runs(&connection).await },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_create_run(
    app: AppHandle,
    project_id: String,
    text: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    fenced_call(&app, |connection| async move {
        create_run(
            &connection,
            CreateRunRequest {
                project_id: ProjectId(project_id),
                text,
                idempotency_key: IdempotencyKey(idempotency_key),
            },
        )
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_get_run(
    app: AppHandle,
    run_id: String,
) -> Result<RunSummary, HarnessCommandError> {
    fenced_call(&app, |connection| async move {
        get_run(&connection, RunId(run_id)).await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_post_message(
    app: AppHandle,
    run_id: String,
    text: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    fenced_call(&app, |connection| async move {
        post_message(
            &connection,
            RunId(run_id),
            PostMessageRequest {
                text,
                idempotency_key: IdempotencyKey(idempotency_key),
            },
        )
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_stop_run(
    app: AppHandle,
    run_id: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    fenced_call(&app, |connection| async move {
        stop_run(
            &connection,
            RunId(run_id),
            StopRunRequest {
                idempotency_key: IdempotencyKey(idempotency_key),
            },
        )
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_respond_approval(
    app: AppHandle,
    approval_id: String,
    decision: ApprovalDecision,
    idempotency_key: String,
) -> Result<ApprovalSummary, HarnessCommandError> {
    fenced_call(&app, |connection| async move {
        respond_approval(
            &connection,
            ApprovalId(approval_id),
            ApprovalRespondRequest {
                decision,
                idempotency_key: IdempotencyKey(idempotency_key),
            },
        )
        .await
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_subscribe(
    app: AppHandle,
    run_id: String,
    last_event_id: Option<u64>,
    channel: Channel<HarnessStreamItem>,
) -> Result<u64, HarnessCommandError> {
    let subscription_bridge = bridge(&app)?;
    let guard = owner_guard(&app)?;
    let (connection, _) = resolved_with(&subscription_bridge.socket.clone(), &app)?;
    // A registration that lands after the old batch was drained belongs to no owner.
    if !guard.current() {
        return Err(HarnessCommandError::HarnessNotLinked);
    }
    let (subscription_id, cancel) = subscription_bridge.register();
    let subscriptions = Arc::clone(&subscription_bridge.subscriptions);
    let fence = guard.generation;
    let changes = guard.changes;
    tauri::async_runtime::spawn(async move {
        stream_into(
            connection.client,
            RunId(run_id),
            last_event_id,
            cancel,
            fence,
            changes,
            |item| channel.send(item).is_ok(),
        )
        .await;
        unregister(&subscriptions, subscription_id);
    });
    Ok(subscription_id)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_unsubscribe(
    app: AppHandle,
    subscription_id: u64,
) -> Result<(), HarnessCommandError> {
    let subscriptions = Arc::clone(&bridge(&app)?.subscriptions);
    if let Some(cancel) = lock(&subscriptions).remove(&subscription_id) {
        cancel.notify_one();
    }
    Ok(())
}

#[cfg(test)]
#[path = "harness_tests.rs"]
mod tests;
