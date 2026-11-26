//! Native bridge to the per-user Harness v3 service (docs/rust-rewrite/t3.md option A). The
//! service is a loopback HTTP endpoint that owns no desktop state; every command resolves the
//! linked identity from the sign-in state and the caller secret from the Keychain item the
//! harness service provisions for that user (service `com.thezone.arca.harnessd`, account
//! equal to the Arca user id). The bridge refuses to act without a linked identity.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use arca_core::harness::{HarnessClient, HarnessClientError, SecretToken, StreamItem};
use arca_harness_api::{
    ApprovalDecision, ApprovalId, ApprovalRespondRequest, ApprovalSummary, CreateRunRequest,
    IdempotencyKey, PostMessageRequest, ProjectId, RunId, RunList, RunSummary, StopRunRequest,
    UserId,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;
use tokio::time::interval;
use url::Url;

/// Loopback address of the per-user Harness service.
const DEFAULT_HARNESS_URL: &str = "http://127.0.0.1:4733";
/// Endpoint override, not a behavior switch: environment variables carry endpoints.
const HARNESS_URL_ENV: &str = "ARCA_HARNESS_URL";
/// The Keychain service the harness service stores the caller secret under; the account is
/// the Arca user id without a service prefix.
#[cfg(target_os = "macos")]
#[cfg(not(feature = "e2e"))]
const HARNESSD_KEYCHAIN_SERVICE: &str = "com.thezone.arca.harnessd";
/// The instrumented e2e build never reads product state, so it scopes the item like the
/// desktop keychain store does.
#[cfg(target_os = "macos")]
#[cfg(feature = "e2e")]
const HARNESSD_KEYCHAIN_SERVICE: &str = "com.thezone.arca.desktop.e2e.harnessd";
/// How often the subscription watcher rechecks the linked identity.
const IDENTITY_WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// Typed command error. The kinds are shaped exactly like the shared `DesktopError` additions
/// the harness commands need, so the generated bindings and the UI mapping stay stable if
/// they move into that type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum HarnessCommandError {
    Harness { error: HarnessClientError },
    HarnessNotSetUp,
    HarnessNotLinked,
    HarnessUnavailable,
}

impl From<HarnessClientError> for HarnessCommandError {
    fn from(error: HarnessClientError) -> Self {
        match error {
            HarnessClientError::Transport => Self::HarnessUnavailable,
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
fn harness_base() -> Result<Url, HarnessCommandError> {
    let raw = std::env::var(HARNESS_URL_ENV).unwrap_or_else(|_| DEFAULT_HARNESS_URL.to_owned());
    Url::parse(raw.trim()).map_err(|_| HarnessCommandError::Harness {
        error: HarnessClientError::InvalidBaseUrl,
    })
}

/// Reads the harness caller secret for one user. A missing item and an unreadable Keychain
/// both mean the harness is not set up for this user on this device.
#[cfg(target_os = "macos")]
fn caller_secret(user_id: &str) -> Result<Option<String>, HarnessCommandError> {
    let entry = keyring::Entry::new(HARNESSD_KEYCHAIN_SERVICE, user_id)
        .map_err(|_| HarnessCommandError::HarnessNotSetUp)?;
    match entry.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(HarnessCommandError::HarnessNotSetUp),
    }
}

/// Platforms without a caller secret store read nothing yet.
#[cfg(not(target_os = "macos"))]
fn caller_secret(_user_id: &str) -> Result<Option<String>, HarnessCommandError> {
    Err(HarnessCommandError::HarnessNotSetUp)
}

/// Builds the client for one linked user and secret.
fn connect(
    base: &Url,
    user: Option<&str>,
    secret: Option<String>,
) -> Result<HarnessConnection, HarnessCommandError> {
    let Some(_) = user else {
        return Err(HarnessCommandError::HarnessNotLinked);
    };
    let token = secret.ok_or(HarnessCommandError::HarnessNotSetUp)?;
    let client = HarnessClient::new(base.clone(), SecretToken::new(token))?;
    Ok(HarnessConnection { client })
}

fn linked_user(app: &AppHandle) -> Option<UserId> {
    let identity = app
        .state::<crate::sign_in::ProfileSignIn>()
        .linked_identity()?;
    Some(UserId(identity.user_id))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Registry of live subscriptions, keyed by subscription id.
type Subscriptions = Arc<Mutex<HashMap<u64, Arc<Notify>>>>;

fn cancel_all(subscriptions: &Mutex<HashMap<u64, Arc<Notify>>>) {
    for (_, cancel) in lock(subscriptions).drain() {
        cancel.notify_one();
    }
}

fn unregister(subscriptions: &Subscriptions, subscription_id: u64) {
    lock(subscriptions).remove(&subscription_id);
}

/// Managed state of the harness bridge. Created on first use; sign-out is enforced by a
/// watcher that cancels every subscription when the linked identity changes.
struct HarnessBridge {
    base: Url,
    subscriptions: Subscriptions,
    next_subscription: AtomicU64,
}

impl HarnessBridge {
    fn new(base: Url) -> Self {
        Self {
            base,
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

/// Watches the linked identity and cancels all subscriptions on sign-out or account change.
fn spawn_identity_watch(app: AppHandle) {
    let subscriptions = app.state::<HarnessBridge>().subscriptions.clone();
    tauri::async_runtime::spawn(async move {
        let mut watched = linked_user(&app);
        let mut ticks = interval(IDENTITY_WATCH_INTERVAL);
        loop {
            ticks.tick().await;
            let current = linked_user(&app);
            if current != watched {
                watched = current;
                cancel_all(&subscriptions);
            }
        }
    });
}

/// The managed bridge, created on first use.
fn bridge(app: &AppHandle) -> Result<tauri::State<'_, HarnessBridge>, HarnessCommandError> {
    if app.try_state::<HarnessBridge>().is_none() {
        let created = HarnessBridge::new(harness_base()?);
        if app.manage(created) {
            spawn_identity_watch(app.clone());
        }
    }
    Ok(app.state::<HarnessBridge>())
}

/// Resolves the connection for the current linked identity.
fn resolved_with(base: &Url, app: &AppHandle) -> Result<HarnessConnection, HarnessCommandError> {
    let user_id = linked_user(app).map(|user| user.0);
    let secret = match user_id.as_deref() {
        Some(user) => caller_secret(user)?,
        None => None,
    };
    connect(base, user_id.as_deref(), secret)
}

fn resolved(app: &AppHandle) -> Result<HarnessConnection, HarnessCommandError> {
    let base = bridge(app)?.base.clone();
    resolved_with(&base, app)
}

/// Forwards one client events stream into `sink` in order until the run ends, the sink
/// fails, or the subscription is cancelled. A cancelled subscription sends no `End`.
async fn stream_into(
    client: HarnessClient,
    run_id: RunId,
    last_event_id: Option<u64>,
    cancel: Arc<Notify>,
    mut sink: impl FnMut(HarnessStreamItem) -> bool,
) {
    let mut cursor = 0;
    let mut events = std::pin::pin!(client.events(run_id, last_event_id));
    loop {
        tokio::select! {
            _ = cancel.notified() => return,
            item = events.next() => match item {
                Some(Ok(StreamItem::Event(event))) => {
                    cursor = event.sequence;
                    if !sink(HarnessStreamItem::Event { event }) {
                        return;
                    }
                }
                Some(Ok(StreamItem::Snapshot { run, events })) => {
                    cursor = run
                        .last_event_sequence
                        .max(events.last().map_or(0, |event| event.sequence));
                    if !sink(HarnessStreamItem::Snapshot { run, events }) {
                        return;
                    }
                }
                Some(Err(_)) | None => break,
            },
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
    let base = bridge(&app)?.base.clone();
    Ok(status_of(resolved_with(&base, &app)).await)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_list_runs(app: AppHandle) -> Result<RunList, HarnessCommandError> {
    let connection = resolved(&app)?;
    list_runs(&connection).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_create_run(
    app: AppHandle,
    project_id: String,
    text: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    let connection = resolved(&app)?;
    create_run(
        &connection,
        CreateRunRequest {
            project_id: ProjectId(project_id),
            text,
            idempotency_key: IdempotencyKey(idempotency_key),
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_get_run(
    app: AppHandle,
    run_id: String,
) -> Result<RunSummary, HarnessCommandError> {
    let connection = resolved(&app)?;
    get_run(&connection, RunId(run_id)).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_post_message(
    app: AppHandle,
    run_id: String,
    text: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    let connection = resolved(&app)?;
    post_message(
        &connection,
        RunId(run_id),
        PostMessageRequest {
            text,
            idempotency_key: IdempotencyKey(idempotency_key),
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn harness_stop_run(
    app: AppHandle,
    run_id: String,
    idempotency_key: String,
) -> Result<RunSummary, HarnessCommandError> {
    let connection = resolved(&app)?;
    stop_run(
        &connection,
        RunId(run_id),
        StopRunRequest {
            idempotency_key: IdempotencyKey(idempotency_key),
        },
    )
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
    let connection = resolved(&app)?;
    respond_approval(
        &connection,
        ApprovalId(approval_id),
        ApprovalRespondRequest {
            decision,
            idempotency_key: IdempotencyKey(idempotency_key),
        },
    )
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
    let connection = resolved_with(&subscription_bridge.base.clone(), &app)?;
    let (subscription_id, cancel) = subscription_bridge.register();
    let subscriptions = Arc::clone(&subscription_bridge.subscriptions);
    tauri::async_runtime::spawn(async move {
        stream_into(
            connection.client,
            RunId(run_id),
            last_event_id,
            cancel,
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
