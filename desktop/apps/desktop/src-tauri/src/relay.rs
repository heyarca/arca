use std::{
    future::{Future, poll_fn},
    path::Path,
    pin::pin,
    sync::Arc,
    task::Poll,
};

use arca_core::{
    arca::ArcaError,
    sign_in::{SignInState, StoredOwner},
};
use arca_store::{
    DeviceAuthorization, DevicePoll, JsonAttachmentStore, MeetingList, MeetingRead,
    RelayConnection, RelayError, RelayRepository, RelayStore, Scoped,
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::{commands::DesktopError, profile::keychain, sign_in::ProfileSignIn};

const GITHUB_CLIENT_ID: Option<&str> = option_env!("ARCA_GITHUB_CLIENT_ID");

pub(crate) fn configured() -> bool {
    GITHUB_CLIENT_ID.is_some_and(|id| !id.trim().is_empty())
}

pub(crate) fn store(directory: &Path) -> Result<Arc<RelayStore>, RelayError> {
    Ok(Arc::new(
        RelayStore::new(GITHUB_CLIENT_ID)?.with_persistence(
            keychain(),
            JsonAttachmentStore::new(directory.join("github-relay.json")),
        ),
    ))
}

fn owner_key(local_id: &str, origin: &str, organization: &str, user: &str) -> String {
    format!(
        "{local_id}:{}:{origin}:{}:{organization}:{user}",
        origin.len(),
        organization.len()
    )
}

pub(crate) fn select_profile(
    relay: &RelayStore,
    local_id: &str,
    origin: &str,
    state: &SignInState,
) -> u32 {
    relay.set_profile(match state {
        SignInState::Linked { identity } => Some(owner_key(
            local_id,
            origin,
            &identity.organization_id,
            &identity.user_id,
        )),
        _ => None,
    })
}

pub(crate) async fn cleanup_persisted_owner(
    relay: &RelayStore,
    controller: &arca_core::sign_in::SignIn,
    local_id: &str,
    origin: &str,
    verified_owner: Option<&StoredOwner>,
) -> Result<(), DesktopError> {
    let persisted_owner = controller
        .stored_owner()
        .await
        .map_err(super::sign_in::sign_out_error)?;
    if let (Some(persisted), Some(verified)) = (persisted_owner.as_ref(), verified_owner)
        && persisted != verified
    {
        return Err(ArcaError::AccountChanged.into());
    }
    if let Some(owner) = persisted_owner.as_ref().or(verified_owner) {
        disconnect_owner(
            relay,
            local_id,
            origin,
            &owner.organization_id,
            &owner.user_id,
        )
        .map_err(|error| DesktopError::SignOutRelay { error })?;
    }
    Ok(())
}

fn disconnect_owner(
    relay: &RelayStore,
    local_id: &str,
    origin: &str,
    organization: &str,
    user: &str,
) -> Result<(), RelayError> {
    let key = owner_key(local_id, origin, organization, user);
    let disconnect = || {
        relay
            .disconnect_local(&key, relay.inspect_local(&key)?)
            .map(|_| ())
    };
    match disconnect() {
        Err(RelayError::Stale) => disconnect(),
        result => result,
    }
}

#[derive(Serialize, specta::Type)]
#[serde(untagged)]
pub(crate) enum RelayStartError {
    Relay(RelayError),
    Browser(DesktopError),
}

impl From<RelayError> for RelayStartError {
    fn from(error: RelayError) -> Self {
        Self::Relay(error)
    }
}

async fn observe<T>(
    app: &AppHandle,
    operation: impl Future<Output = Result<Scoped<T>, RelayError>>,
) -> Result<Scoped<T>, RelayError> {
    let mut operation = pin!(operation);
    // A mutation can advance the generation before its network request returns.
    poll_fn(|cx| {
        let result = operation.as_mut().poll(cx);
        let generation = app.state::<ProfileSignIn>().relay_generation();
        match result {
            Poll::Ready(Ok(value)) if value.generation != generation => {
                Poll::Ready(Err(RelayError::Stale))
            }
            _ => result,
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_start_device_flow(
    expected_generation: u32,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<DeviceAuthorization>, RelayStartError> {
    let started = observe(&app, relay.start_device_flow(expected_generation)).await?;
    if app
        .opener()
        .open_url(started.value.verification_url.as_str(), None::<&str>)
        .is_err()
    {
        let _ = relay.cancel_device_flow(started.generation);
        app.state::<ProfileSignIn>().relay_generation();
        return Err(RelayStartError::Browser(DesktopError::OpenBrowser));
    }
    Ok(started)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_poll_device_flow(
    expected_generation: u32,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<DevicePoll>, RelayError> {
    observe(&app, relay.poll_device_flow(expected_generation)).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_cancel_device_flow(
    expected_generation: u32,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<()>, RelayError> {
    observe(&app, async {
        scoped_unit(relay.cancel_device_flow(expected_generation))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_repositories(
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<Vec<RelayRepository>>, RelayError> {
    observe(&app, relay.repositories()).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_confirm_repository(
    expected_generation: u32,
    expected_login: String,
    full_name: String,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<RelayConnection>, RelayError> {
    observe(
        &app,
        relay.confirm_repository(expected_generation, &expected_login, &full_name),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_restore_connection(
    expected_generation: u32,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<Option<RelayConnection>>, RelayError> {
    observe(&app, relay.restore_connection(expected_generation)).await
}

fn scoped_unit(result: Result<u32, RelayError>) -> Result<Scoped<()>, RelayError> {
    result.map(|generation| Scoped {
        generation,
        value: (),
    })
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_disconnect(
    expected_generation: u32,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<()>, RelayError> {
    observe(&app, async {
        scoped_unit(relay.disconnect(expected_generation))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_list_meetings(
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<MeetingList>, RelayError> {
    observe(&app, relay.list_meetings()).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn relay_read_meeting(
    uid: String,
    app: AppHandle,
    relay: State<'_, Arc<RelayStore>>,
) -> Result<Scoped<MeetingRead>, RelayError> {
    observe(&app, relay.read_meeting(&uid)).await
}

#[cfg(test)]
#[path = "relay_tests.rs"]
pub(crate) mod tests;
