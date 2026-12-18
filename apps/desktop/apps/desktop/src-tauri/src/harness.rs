//! Native bridge to the per-user Harness v3 service (docs/rust-rewrite/t3.md option A). The
//! service is reached only through the per-user Unix socket under the home directory, with
//! no bearer secret: the socket peer credential and the provisioned service identity
//! authenticate the daemon. Every command resolves the linked identity from the sign-in
//! state and refuses to act without one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use arca_core::harness::{HarnessClient, HarnessClientError, HarnessSession, StreamItem};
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
    admission: Arc<tokio::sync::RwLock<()>>,
    subscriptions: Subscriptions,
    next_subscription: AtomicU64,
}

impl HarnessBridge {
    fn new(socket: PathBuf, admission: Arc<tokio::sync::RwLock<()>>) -> Self {
        Self {
            socket,
            admission,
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
        let admission = app.state::<crate::sign_in::ProfileSignIn>().admission();
        app.manage(HarnessBridge::new(harness_socket_path()?, admission));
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

/// Runs one harness call under the owner fence over one verified session. The handshake is
/// followed by a fresh fence check, so an operation admitted before the handshake is refused
/// after it, and the reply is refused when the owner changed while it was in flight.
async fn fenced_call<T, F>(
    app: &AppHandle,
    call: impl FnOnce(HarnessSession) -> F,
) -> Result<T, HarnessCommandError>
where
    F: std::future::Future<Output = Result<T, HarnessCommandError>>,
{
    let guard = owner_guard(app)?;
    let (connection, _) = resolved(app)?;
    let admission = bridge(app)?.admission.clone();
    fenced_session(guard, admission, connection.client, call).await
}

/// Runs one operation under the owner fence and the admission lock. The session handshake
/// completes outside the lock; the read side is taken right before the final fence check
/// and held through the request, so once sign-out begins (write side) no further request is
/// written; a mutation the service already received is not undone. The session API couples
/// sending and awaiting the reply, so the read side also spans the reply wait.
async fn fenced_session<T, F>(
    guard: OwnerGuard,
    admission: Arc<tokio::sync::RwLock<()>>,
    client: HarnessClient,
    call: impl FnOnce(HarnessSession) -> F,
) -> Result<T, HarnessCommandError>
where
    F: std::future::Future<Output = Result<T, HarnessCommandError>>,
{
    if !guard.current() {
        return Err(HarnessCommandError::HarnessNotLinked);
    }
    let session = client.connect().await?;
    let _admitted = admission.read().await;
    if !guard.current() {
        return Err(HarnessCommandError::HarnessNotLinked);
    }
    checked_reply(&guard, call(session).await)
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
/// One queued stream result: the item plus the owner generation it was enqueued under, so
/// the renderer can discard stale ones at the last step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HarnessStreamFrame {
    owner_generation: u64,
    item: HarnessStreamItem,
}

async fn stream_into(
    client: HarnessClient,
    run_id: RunId,
    last_event_id: Option<u64>,
    cancel: Arc<Notify>,
    fence: u64,
    changes: watch::Receiver<u64>,
    mut sink: impl FnMut(HarnessStreamFrame) -> bool,
) {
    // The delivered cursor starts at the resume position so a stream that ends without new
    // items still reports where the subscription stands.
    let mut cursor = last_event_id.unwrap_or(0);
    let mut wake = changes.clone();
    let mut events = std::pin::pin!(client.events(run_id, last_event_id));
    loop {
        // The generation is read fresh for every enqueue; a change that lands between this
        // read and the send is carried on the frame for the renderer to discard, and the
        // loop stops on the next read.
        let owner_generation = *changes.borrow();
        if owner_generation != fence {
            return;
        }
        enum Step {
            Cancel,
            Change,
            Item(Box<Option<Result<StreamItem, HarnessClientError>>>),
        }
        let step = tokio::select! {
            _ = cancel.notified() => Step::Cancel,
            // Wakes the parked stream on an owner change; the fence read above runs first.
            _ = wake.changed() => Step::Change,
            item = events.next() => Step::Item(Box::new(item)),
        };
        let owner_generation = *changes.borrow();
        if owner_generation != fence {
            return;
        }
        match step {
            Step::Cancel => return,
            Step::Change => {}
            // The client stream ends cleanly only on the server's terminal `end` frame.
            Step::Item(boxed) => match *boxed {
                None => break,
                Some(Ok(StreamItem::Event(event))) => {
                    cursor = event.sequence;
                    if !sink(HarnessStreamFrame {
                        owner_generation,
                        item: HarnessStreamItem::Event { event },
                    }) {
                        return;
                    }
                }
                Some(Ok(StreamItem::Snapshot { run, events })) => {
                    cursor = run
                        .last_event_sequence
                        .max(events.last().map_or(0, |event| event.sequence));
                    if !sink(HarnessStreamFrame {
                        owner_generation,
                        item: HarnessStreamItem::Snapshot { run, events },
                    }) {
                        return;
                    }
                }
                Some(Err(error)) => {
                    sink(HarnessStreamFrame {
                        owner_generation,
                        item: HarnessStreamItem::Error { error },
                    });
                    return;
                }
            },
        }
    }
    // End carries the same fence read; it is only sent while the fence still holds.
    let owner_generation = *changes.borrow();
    if owner_generation != fence {
        return;
    }
    sink(HarnessStreamFrame {
        owner_generation,
        item: HarnessStreamItem::End {
            last_event_sequence: cursor,
        },
    });
}

async fn list_runs(session: &HarnessSession) -> Result<RunList, HarnessCommandError> {
    Ok(session.list_runs().await?)
}

async fn create_run(
    session: &HarnessSession,
    request: CreateRunRequest,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(session.create_run(request).await?)
}

async fn get_run(
    session: &HarnessSession,
    run_id: RunId,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(session.get_run(&run_id).await?)
}

async fn post_message(
    session: &HarnessSession,
    run_id: RunId,
    request: PostMessageRequest,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(session.post_message(&run_id, request).await?)
}

async fn stop_run(
    session: &HarnessSession,
    run_id: RunId,
    request: StopRunRequest,
) -> Result<RunSummary, HarnessCommandError> {
    Ok(session.stop_run(&run_id, request).await?)
}

async fn respond_approval(
    session: &HarnessSession,
    approval_id: ApprovalId,
    request: ApprovalRespondRequest,
) -> Result<ApprovalSummary, HarnessCommandError> {
    Ok(session.respond_approval(&approval_id, request).await?)
}

/// Probes reachability through the run list. The handshake completes outside the
/// admission lock; the read side is taken before the run list, a generation change during
/// the handshake drops the former owner's run list, and staleness is decided only after
/// the probe settles.
async fn status_probe(
    guard: OwnerGuard,
    admission: Arc<tokio::sync::RwLock<()>>,
    client: HarnessClient,
) -> HarnessStatus {
    // The handshake completes outside the admission lock; the read side is taken only
    // once the connection is verified.
    let probed = async {
        let session = client.connect().await?;
        let _admitted = admission.read().await;
        if !guard.current() {
            return Err(HarnessCommandError::HarnessNotLinked);
        }
        session
            .list_runs()
            .await
            .map(|_| ())
            .map_err(HarnessCommandError::from)
    };
    match (probed.await, !guard.current()) {
        (_, true) => HarnessStatus {
            configured: false,
            reachable: false,
        },
        (Ok(()), false) => HarnessStatus {
            configured: true,
            reachable: true,
        },
        (Err(HarnessCommandError::HarnessUnavailable), false) => HarnessStatus {
            configured: true,
            reachable: false,
        },
        (Err(_), false) => HarnessStatus {
            configured: false,
            reachable: false,
        },
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_status(app: AppHandle) -> Result<HarnessStatus, HarnessCommandError> {
    let socket = bridge(&app)?.socket.clone();
    let guard = owner_guard(&app)?;
    let (connection, _) = resolved_with(&socket, &app)?;
    let admission = bridge(&app)?.admission.clone();
    Ok(status_probe(guard, admission, connection.client).await)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_list_runs(app: AppHandle) -> Result<RunList, HarnessCommandError> {
    fenced_call(&app, |session| async move { list_runs(&session).await }).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_create_run(
    app: AppHandle,
    project_id: String,
    text: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    fenced_call(&app, |session| async move {
        create_run(
            &session,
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
    fenced_call(&app, |session| async move {
        get_run(&session, RunId(run_id)).await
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
    fenced_call(&app, |session| async move {
        post_message(
            &session,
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
    fenced_call(&app, |session| async move {
        stop_run(
            &session,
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
    fenced_call(&app, |session| async move {
        respond_approval(
            &session,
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
    channel: Channel<HarnessStreamFrame>,
) -> Result<u64, HarnessCommandError> {
    let subscription_bridge = bridge(&app)?;
    let guard = owner_guard(&app)?;
    let (connection, _) = resolved_with(&subscription_bridge.socket.clone(), &app)?;
    let client = connection.client;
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
            client,
            RunId(run_id),
            last_event_id,
            cancel,
            fence,
            changes,
            |frame| channel.send(frame).is_ok(),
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
