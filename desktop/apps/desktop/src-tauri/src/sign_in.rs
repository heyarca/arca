use std::{
    future::{Future, poll_fn},
    pin::pin,
    sync::{Arc, Mutex},
    task::Poll,
};

use arca_core::{
    arca::{ArcaClient, ArcaError},
    secrets::KeychainSecretStore,
    sign_in::{POLL_INTERVAL, SignIn, SignInState},
};
use serde::Serialize;
use tauri::{AppHandle, EventTarget, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tauri_specta::Event;
use tokio::{
    sync::mpsc,
    time::{MissedTickBehavior, interval},
};

use crate::{commands::DesktopError, profile::local_profile};

#[derive(Clone, PartialEq, Serialize, specta::Type, Event)]
pub(crate) struct SignInStateChanged {
    state: SignInState,
    error: Option<DesktopError>,
}

pub(crate) struct ProfileSignIn {
    profile_id: String,
    client: Arc<ArcaClient>,
    secrets: Arc<KeychainSecretStore>,
    live: Mutex<LiveSignIn>,
    sign_out_gate: tokio::sync::Mutex<()>,
    events: mpsc::UnboundedSender<SignInStateChanged>,
}

struct LiveSignIn {
    controller: Arc<SignIn>,
    snapshot: SignInStateChanged,
    restoring: bool,
}

#[derive(Clone, Copy)]
enum Operation {
    Restore,
    Start,
    Poll,
    CheckAgain,
    SignOut,
}

pub(crate) fn initialize(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let profile_id = local_profile(&app.path().app_data_dir()?)?.to_string();
    let client = Arc::new(ArcaClient::from_env()?);
    #[cfg(not(feature = "e2e"))]
    let secrets = Arc::new(KeychainSecretStore::default());
    #[cfg(feature = "e2e")]
    let secrets = Arc::new(KeychainSecretStore::new("com.thezone.arca.desktop.e2e"));
    let controller = Arc::new(SignIn::new(&profile_id, client.clone(), secrets.clone()));
    let (events, mut event_rx) = mpsc::unbounded_channel::<SignInStateChanged>();
    app.manage(ProfileSignIn {
        profile_id,
        client,
        secrets,
        events,
        sign_out_gate: tokio::sync::Mutex::new(()),
        live: Mutex::new(LiveSignIn {
            controller,
            snapshot: SignInStateChanged {
                state: SignInState::Starting,
                error: None,
            },
            restoring: true,
        }),
    });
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
        let _ = state.drive(&handle, Operation::Restore).await;
        let mut ticks = interval(POLL_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let _ = state.drive(&handle, Operation::Poll).await;
        }
    });
    Ok(())
}

impl ProfileSignIn {
    fn publish(&self, live: &mut LiveSignIn, result: Option<&Result<(), DesktopError>>) {
        let state = if live.restoring {
            SignInState::Starting
        } else {
            live.controller.state()
        };
        let error = match result {
            Some(Err(error)) => Some(error.clone()),
            Some(Ok(())) => None,
            None if state == live.snapshot.state => live.snapshot.error.clone(),
            None => None,
        };
        let next = SignInStateChanged { state, error };
        if next != live.snapshot {
            live.snapshot = next.clone();
            // Queue under the state lock to preserve order without evaluating JavaScript under it.
            let _ = self.events.send(next);
        }
    }

    async fn drive(
        &self,
        app: &AppHandle,
        operation: Operation,
    ) -> Result<SignInState, DesktopError> {
        let controller = {
            let live = self
                .live
                .lock()
                .expect("The sign-in state lock is poisoned");
            if (live.restoring && !matches!(operation, Operation::Restore))
                || (matches!(operation, Operation::Poll)
                    && live.snapshot.state != SignInState::Waiting)
            {
                return Ok(live.snapshot.state.clone());
            }
            Arc::clone(&live.controller)
        };
        let mut work = pin!(async {
            match operation {
                Operation::Restore => controller.restore().await.map(|_| None),
                Operation::Start => controller.start().await,
                Operation::Poll => controller.poll().await.map(|_| None),
                Operation::CheckAgain => controller.check_again().await.map(|_| None),
                Operation::SignOut => controller.sign_out().await.map(|_| None),
            }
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
                    if matches!(operation, Operation::SignOut) && result.is_ok() {
                        live.controller = Arc::new(SignIn::new(
                            &self.profile_id,
                            self.client.clone(),
                            self.secrets.clone(),
                        ));
                    }
                    let result = result
                        .map_err(|error| match error {
                            ArcaError::SecretStore { .. }
                                if matches!(operation, Operation::SignOut) =>
                            {
                                DesktopError::SignOut { error }
                            }
                            _ => error.into(),
                        })
                        .and_then(|url| {
                            if let Some(url) = url
                                && app
                                    .opener()
                                    .open_url(url.as_url().as_str(), None::<&str>)
                                    .is_err()
                            {
                                controller.cancel();
                                return Err(DesktopError::OpenBrowser);
                            }
                            Ok(())
                        });
                    // Idempotent calls must not erase a stored startup or sign-out failure.
                    let report = (result.is_err()
                        || matches!(operation, Operation::Poll | Operation::CheckAgain)
                            && live.snapshot.state == SignInState::Waiting)
                        .then_some(&result);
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
    let mut live = state
        .live
        .lock()
        .expect("The sign-in state lock is poisoned");
    state.publish(&mut live, None);
    live.snapshot.clone()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn start_sign_in(
    app: AppHandle,
    state: State<'_, ProfileSignIn>,
) -> Result<SignInState, DesktopError> {
    state.drive(&app, Operation::Start).await
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn check_again(
    app: AppHandle,
    state: State<'_, ProfileSignIn>,
) -> Result<SignInState, DesktopError> {
    state.drive(&app, Operation::CheckAgain).await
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
pub(crate) async fn sign_out(
    app: AppHandle,
    state: State<'_, ProfileSignIn>,
) -> Result<SignInState, DesktopError> {
    let Ok(_in_flight) = state.sign_out_gate.try_lock() else {
        return Ok(state
            .live
            .lock()
            .expect("The sign-in state lock is poisoned")
            .snapshot
            .state
            .clone());
    };
    state.drive(&app, Operation::SignOut).await
}
