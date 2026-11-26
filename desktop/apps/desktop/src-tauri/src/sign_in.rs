use std::{
    future::{Future, poll_fn},
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};

use arca_core::{
    arca::{AccountIdentity, ArcaClient, ArcaError, ArcaServerClient},
    secrets::SecretStore,
    sign_in::{POLL_INTERVAL, SignIn, SignInState, StoredOwner},
};
use arca_store::RelayStore;
use serde::Serialize;
use tauri::{AppHandle, EventTarget, Manager, State};
use tauri_specta::Event;
use tokio::{
    sync::mpsc,
    time::{MissedTickBehavior, interval},
};

use crate::{
    browser::open_sign_in,
    commands::DesktopError,
    profile::{keychain, local_profile},
    relay,
};

#[derive(Clone, PartialEq, Serialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SignInStateChanged {
    revision: u32,
    state: SignInState,
    error: Option<DesktopError>,
    relay_generation: u32,
    relay_configured: bool,
}

impl SignInStateChanged {
    fn error_after(
        &self,
        state: &SignInState,
        result: Option<&Result<(), DesktopError>>,
    ) -> Option<DesktopError> {
        match result {
            Some(Err(error)) => Some(error.clone()),
            Some(Ok(())) => None,
            None if *state == self.state => self.error.clone(),
            None => None,
        }
    }
}

pub(crate) fn verified_sign_out_owner(
    state: SignInState,
) -> Result<Option<StoredOwner>, DesktopError> {
    match state {
        SignInState::Saving => Err(ArcaError::SignOutWhileSaving.into()),
        SignInState::Linked { identity } => Ok(Some(StoredOwner {
            user_id: identity.user_id,
            organization_id: identity.organization_id,
        })),
        _ => Ok(None),
    }
}

pub(crate) fn sign_out_error(error: ArcaError) -> DesktopError {
    match error {
        ArcaError::SecretStore { .. } => DesktopError::SignOut { error },
        _ => error.into(),
    }
}

pub(crate) struct ProfileSignIn {
    profile_id: String,
    client: Arc<dyn ArcaServerClient>,
    secrets: Arc<dyn SecretStore>,
    live: Mutex<LiveSignIn>,
    relay: Arc<RelayStore>,
    sign_out_gate: tokio::sync::Mutex<()>,
    events: mpsc::UnboundedSender<SignInStateChanged>,
}

struct LiveSignIn {
    controller: Arc<SignIn>,
    snapshot: SignInStateChanged,
    restoring: bool,
    relay_suspended: bool,
    relay_retired: bool,
    owner_conflict: bool,
}

#[derive(Clone, Copy)]
enum Operation {
    Restore,
    Start,
    Poll,
    CheckAgain,
    SignOut,
}

impl Operation {
    fn report<'a>(
        self,
        prior: &SignInState,
        result: &'a Result<(), DesktopError>,
    ) -> Option<&'a Result<(), DesktopError>> {
        (result.is_err()
            || matches!(self, Self::SignOut)
            || (matches!(self, Self::Poll | Self::CheckAgain) && *prior == SignInState::Waiting))
            .then_some(result)
    }
}

pub(crate) fn initialize(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let directory = app.path().app_data_dir()?;
    let profile_id = local_profile(&directory)?.to_string();
    let client = Arc::new(ArcaClient::from_env()?);
    let secrets = Arc::new(keychain());
    let relay = relay::store(&directory)?;
    app.manage(Arc::clone(&relay));
    let (events, mut event_rx) = mpsc::unbounded_channel::<SignInStateChanged>();
    app.manage(ProfileSignIn::new(
        profile_id, client, secrets, relay, events,
    ));
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            if event
                .emit_to(&handle, EventTarget::webview_window("main"))
                .is_err()
            {
                eprintln!("Could not publish the sign-in state.");
            }
        }
    });
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<ProfileSignIn>();
        let _ = state.drive(Operation::Restore).await;
        let mut ticks = interval(POLL_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let _ = state.drive(Operation::Poll).await;
        }
    });
    Ok(())
}

impl ProfileSignIn {
    fn new(
        profile_id: String,
        client: Arc<dyn ArcaServerClient>,
        secrets: Arc<dyn SecretStore>,
        relay: Arc<RelayStore>,
        events: mpsc::UnboundedSender<SignInStateChanged>,
    ) -> Self {
        let controller = Arc::new(SignIn::new(&profile_id, client.clone(), secrets.clone()));
        Self {
            profile_id,
            client,
            secrets,
            events,
            sign_out_gate: tokio::sync::Mutex::new(()),
            live: Mutex::new(LiveSignIn {
                controller,
                snapshot: SignInStateChanged {
                    revision: 0,
                    state: SignInState::Starting,
                    error: None,
                    relay_generation: relay.generation(),
                    relay_configured: relay::configured(),
                },
                restoring: true,
                relay_suspended: false,
                relay_retired: false,
                owner_conflict: false,
            }),
            relay,
        }
    }

    fn publish(&self, live: &mut LiveSignIn, result: Option<&Result<(), DesktopError>>) {
        let state = if live.owner_conflict {
            SignInState::Idle
        } else if live.restoring {
            SignInState::Starting
        } else {
            live.controller.state()
        };
        let error = if live.owner_conflict {
            Some(ArcaError::AccountChanged.into())
        } else {
            live.snapshot.error_after(&state, result)
        };
        let relay_generation = if live.relay_suspended || live.owner_conflict {
            self.relay.set_profile(None)
        } else {
            relay::select_profile(
                &self.relay,
                &self.profile_id,
                self.client.credential_scope(),
                &state,
            )
        };
        let mut next = SignInStateChanged {
            revision: live.snapshot.revision,
            state,
            error,
            relay_generation,
            relay_configured: relay::configured(),
        };
        if next != live.snapshot {
            next.revision = next
                .revision
                .checked_add(1)
                .expect("The sign-in snapshot revision overflowed");
            live.snapshot = next.clone();
            // Queue under the state lock to preserve order without evaluating JavaScript under it.
            let _ = self.events.send(next);
        }
    }

    pub(crate) fn relay_generation(&self) -> u32 {
        self.snapshot().relay_generation
    }

    /// The linked identity, only while the published sign-in state is Linked.
    pub(crate) fn linked_identity(&self) -> Option<AccountIdentity> {
        let live = match self.live.lock() {
            Ok(live) => live,
            Err(poisoned) => poisoned.into_inner(),
        };
        match live.snapshot.state.clone() {
            SignInState::Linked { identity } => Some(identity),
            _ => None,
        }
    }

    fn snapshot(&self) -> SignInStateChanged {
        let mut live = self
            .live
            .lock()
            .expect("The sign-in state lock is poisoned");
        self.publish(&mut live, None);
        live.snapshot.clone()
    }

    async fn drive(&self, operation: Operation) -> Result<SignInState, DesktopError> {
        let (controller, relay_retired, verified_owner) = {
            let mut live = self
                .live
                .lock()
                .expect("The sign-in state lock is poisoned");
            if (live.restoring && !matches!(operation, Operation::Restore))
                || (matches!(operation, Operation::Poll)
                    && live.snapshot.state != SignInState::Waiting)
                || live.relay_suspended
            {
                return Ok(live.snapshot.state.clone());
            }
            if live.owner_conflict && !matches!(operation, Operation::SignOut) {
                return Err(ArcaError::AccountChanged.into());
            }
            let verified_owner = if matches!(operation, Operation::SignOut) {
                let owner = verified_sign_out_owner(live.controller.state())?;
                live.controller.cancel();
                live.relay_suspended = true;
                self.publish(&mut live, None);
                owner
            } else {
                None
            };
            (
                Arc::clone(&live.controller),
                AtomicBool::new(live.relay_retired),
                verified_owner,
            )
        };
        let mut work = pin!(async {
            if matches!(operation, Operation::SignOut) {
                if !relay_retired.load(Ordering::Relaxed) {
                    relay::cleanup_persisted_owner(
                        &self.relay,
                        &controller,
                        &self.profile_id,
                        self.client.credential_scope(),
                        verified_owner.as_ref(),
                    )
                    .await?;
                    relay_retired.store(true, Ordering::Relaxed);
                }
                return controller
                    .sign_out()
                    .await
                    .map(|_| None)
                    .map_err(sign_out_error);
            }
            match operation {
                Operation::Restore => controller.restore().await.map(|_| None),
                Operation::Start => controller.start().await,
                Operation::Poll => controller.poll().await.map(|_| None),
                Operation::CheckAgain => controller.check_again().await.map(|_| None),
                Operation::SignOut => unreachable!(),
            }
            .map_err(DesktopError::from)
        });
        poll_fn(|cx| {
            let mut live = self
                .live
                .lock()
                .expect("The sign-in state lock is poisoned");
            if !Arc::ptr_eq(&controller, &live.controller) {
                return Poll::Ready(Ok(live.snapshot.state.clone()));
            }
            match work.as_mut().poll(cx) {
                Poll::Pending => {
                    self.publish(&mut live, None);
                    Poll::Pending
                }
                Poll::Ready(result) => {
                    if matches!(operation, Operation::Restore) {
                        live.restoring = false;
                    }
                    if matches!(operation, Operation::SignOut) {
                        live.relay_suspended = false;
                        // Keep the relay fenced until sign-out finishes without an owner conflict.
                        live.owner_conflict = matches!(
                            result,
                            Err(DesktopError::Arca {
                                error: ArcaError::AccountChanged
                            })
                        ) || (live.owner_conflict && result.is_err());
                        live.relay_retired =
                            result.is_err() && relay_retired.load(Ordering::Relaxed);
                        if result.is_ok() {
                            live.controller = Arc::new(SignIn::new(
                                &self.profile_id,
                                self.client.clone(),
                                self.secrets.clone(),
                            ));
                        }
                    }
                    let result = result.and_then(|url| {
                        if let Some(url) = url
                            && !open_sign_in(&url)
                        {
                            controller.cancel();
                            return Err(DesktopError::OpenBrowser);
                        }
                        Ok(())
                    });
                    // Idempotent calls must not erase a stored startup or sign-out failure.
                    let report = operation.report(&live.snapshot.state, &result);
                    self.publish(&mut live, report);
                    Poll::Ready(result.map(|()| live.snapshot.state.clone()))
                }
            }
        })
        .await
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) fn sign_in_state(state: State<'_, ProfileSignIn>) -> SignInStateChanged {
    state.snapshot()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn start_sign_in(
    state: State<'_, ProfileSignIn>,
) -> Result<SignInState, DesktopError> {
    state.drive(Operation::Start).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn check_again(
    state: State<'_, ProfileSignIn>,
) -> Result<SignInState, DesktopError> {
    state.drive(Operation::CheckAgain).await
}

#[tauri::command]
#[specta::specta]
pub(crate) fn cancel_sign_in(state: State<'_, ProfileSignIn>) -> SignInState {
    let mut live = state
        .live
        .lock()
        .expect("The sign-in state lock is poisoned");
    if !live.restoring {
        live.controller.cancel();
        state.publish(&mut live, None);
    }
    live.snapshot.state.clone()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn sign_out(state: State<'_, ProfileSignIn>) -> Result<SignInState, DesktopError> {
    let Ok(_in_flight) = state.sign_out_gate.try_lock() else {
        return Ok(state
            .live
            .lock()
            .expect("The sign-in state lock is poisoned")
            .snapshot
            .state
            .clone());
    };
    state.drive(Operation::SignOut).await
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;
