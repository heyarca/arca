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
    arca::{ArcaClient, ArcaError, ArcaServerClient, DeviceCredential},
    secrets::SecretStore,
    sign_in::{POLL_INTERVAL, SignIn, SignInState, StoredOwner},
};
use arca_store::RelayStore;
use serde::Serialize;
use tauri::{AppHandle, EventTarget, Manager, State};
use tauri_specta::Event;
use tokio::{
    sync::{mpsc, watch},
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
    owner_generation: u64,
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

/// The fenced owner of native work: an opaque generation plus the linked identity it was
/// issued for. Harness subscriptions and replies stay valid only under an unchanged fence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnerFence {
    pub(crate) generation: u64,
    pub(crate) issuer: String,
    pub(crate) user: String,
}

pub(crate) struct ProfileSignIn {
    profile_id: String,
    client: Arc<dyn ArcaServerClient>,
    secrets: Arc<dyn SecretStore>,
    live: Mutex<LiveSignIn>,
    relay: Arc<RelayStore>,
    sign_out_gate: tokio::sync::Mutex<()>,
    events: mpsc::UnboundedSender<SignInStateChanged>,
    owner_generations: watch::Sender<u64>,
    /// Admits native work: sign-out holds the write side while it retires an owner, so
    /// operations hold a read side only while their requests may still be written.
    admission: Arc<tokio::sync::RwLock<()>>,
}

struct LiveSignIn {
    controller: Arc<SignIn>,
    snapshot: SignInStateChanged,
    restoring: bool,
    relay_suspended: bool,
    relay_retired: bool,
    owner_conflict: bool,
    owner_generation: u64,
    fenced_owner: Option<(String, String)>,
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
        let (owner_generations, _) = watch::channel(0);
        Self {
            profile_id,
            client,
            secrets,
            events,
            sign_out_gate: tokio::sync::Mutex::new(()),
            admission: Arc::default(),
            owner_generations,
            live: Mutex::new(LiveSignIn {
                controller,
                snapshot: SignInStateChanged {
                    revision: 0,
                    state: SignInState::Starting,
                    error: None,
                    relay_generation: relay.generation(),
                    relay_configured: relay::configured(),
                    owner_generation: 0,
                },
                restoring: true,
                relay_suspended: false,
                relay_retired: false,
                owner_conflict: false,
                owner_generation: 0,
                fenced_owner: None,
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
            owner_generation: 0,
        };
        let fenced_owner = match (&next.state, live.relay_suspended || live.owner_conflict) {
            (SignInState::Linked { identity }, false) => Some((
                self.client.credential_scope().to_owned(),
                identity.user_id.clone(),
            )),
            _ => None,
        };
        // The fence drops and the generation advances synchronously with suspension, conflict
        // and owner transitions, strictly before any account event is queued for the webview;
        // u64 wraps long before any realistic session count.
        if fenced_owner != live.fenced_owner {
            live.fenced_owner = fenced_owner;
            live.owner_generation = live.owner_generation.wrapping_add(1);
            self.owner_generations.send_replace(live.owner_generation);
        }
        next.owner_generation = live.owner_generation;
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

    /// The stored device credential of the linked owner, for native cloud calls.
    /// None while the session is suspended, in conflict, or signed out.
    pub(crate) async fn device_credential(&self) -> Option<DeviceCredential> {
        let controller = {
            let live = match self.live.lock() {
                Ok(live) => live,
                Err(poisoned) => poisoned.into_inner(),
            };
            if live.relay_suspended || live.owner_conflict {
                return None;
            }
            Arc::clone(&live.controller)
        };
        controller.stored_credential().await.ok().flatten()
    }

    /// The fence of the current linked owner. None while the session is suspended, in
    /// conflict, or signed out; the generation changes on every such transition.
    pub(crate) fn owner_fence(&self) -> Option<OwnerFence> {
        let live = match self.live.lock() {
            Ok(live) => live,
            Err(poisoned) => poisoned.into_inner(),
        };
        live.fenced_owner.as_ref().map(|(issuer, user)| OwnerFence {
            generation: live.owner_generation,
            issuer: issuer.clone(),
            user: user.clone(),
        })
    }

    /// The owner fence and the current owner generation, both read under one
    /// live-lock acquisition: a lease can never be paired with a generation
    /// from a different point in the sign-in timeline.
    pub(crate) fn owner_snapshot(&self) -> (Option<OwnerFence>, u64) {
        let live = match self.live.lock() {
            Ok(live) => live,
            Err(poisoned) => poisoned.into_inner(),
        };
        let fence = live.fenced_owner.as_ref().map(|(issuer, user)| OwnerFence {
            generation: live.owner_generation,
            issuer: issuer.clone(),
            user: user.clone(),
        });
        (fence, live.owner_generation)
    }

    /// Owner generation changes, for tasks that must stop when the owner changes.
    pub(crate) fn owner_changes(&self) -> watch::Receiver<u64> {
        self.owner_generations.subscribe()
    }

    /// The admission lock the native bridge reads per operation.
    pub(crate) fn admission(&self) -> Arc<tokio::sync::RwLock<()>> {
        Arc::clone(&self.admission)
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
        // Sign-out fences native work before it advances anything: in-flight operations
        // finish their requests first, and nothing new is admitted until it completes.
        let _admission = if matches!(operation, Operation::SignOut) {
            Some(self.admission.write().await)
        } else {
            None
        };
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

#[cfg(test)]
mod owner_fence_tests {
    use super::*;
    use crate::relay::tests::{ARCA_A, ArcaTransport, InspectableSecrets, linked};
    use arca_store::{MemoryAttachmentStore, RelayStore};
    use std::sync::Arc;

    /// A manager whose published state is Linked for the synthetic user.
    async fn linked_manager(
        profile: &str,
        vault: &Arc<InspectableSecrets>,
    ) -> (
        Arc<ProfileSignIn>,
        mpsc::UnboundedReceiver<SignInStateChanged>,
    ) {
        let issuer = Arc::new(ArcaClient::with_transport(ARCA_A, ArcaTransport("a")).unwrap());
        let source = SignIn::new(profile, issuer.clone(), vault.clone());
        assert!(source.start().await.unwrap().is_some());
        assert_eq!(source.check_again().await.unwrap(), linked("a"));
        let relay = Arc::new(RelayStore::new(None).unwrap().with_persistence(
            InspectableSecrets::default(),
            MemoryAttachmentStore::default(),
        ));
        let (events, event_rx) = mpsc::unbounded_channel();
        let manager = Arc::new(ProfileSignIn::new(
            profile.to_owned(),
            issuer,
            vault.clone(),
            relay,
            events,
        ));
        manager.drive(Operation::Restore).await.unwrap();
        (manager, event_rx)
    }

    #[tokio::test]
    async fn queued_events_carry_the_advanced_owner_generation() {
        let vault = Arc::new(InspectableSecrets::default());
        let (manager, mut event_rx) = linked_manager("fence-queue", &vault).await;
        let generation = manager.owner_fence().unwrap().generation;
        while let Ok(event) = event_rx.try_recv() {
            assert_eq!(event.owner_generation, generation);
        }

        // Every event queued after the fence advanced carries the advanced generation.
        assert!(manager.drive(Operation::SignOut).await.is_ok());
        let advanced = manager.owner_changes();
        assert!(*advanced.borrow() > generation);
        while let Ok(event) = event_rx.try_recv() {
            assert!(event.owner_generation > generation);
        }
    }

    #[tokio::test]
    async fn fence_tracks_suspension_without_a_clock() {
        let vault = Arc::new(InspectableSecrets::default());
        let (manager, _event_rx) = linked_manager("fence-suspension", &vault).await;
        let fence = manager.owner_fence().unwrap();
        assert_eq!(fence.user, "a");
        assert_eq!(fence.issuer, ARCA_A);
        let changes = manager.owner_changes();
        assert_eq!(*changes.borrow(), fence.generation);
        let original_generation = fence.generation;

        // The fence drops synchronously with the suspension, before cleanup finishes.
        let signing_out = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.drive(Operation::SignOut).await }
        });
        while manager.owner_fence().is_some() {
            tokio::task::yield_now().await;
        }
        assert!(*changes.borrow() > original_generation);
        signing_out.await.unwrap().unwrap();
        assert!(manager.owner_fence().is_none());
        assert!(*changes.borrow() > original_generation);
    }

    #[tokio::test]
    async fn fence_drops_on_an_owner_conflict() {
        let vault = Arc::new(InspectableSecrets::default());
        let (manager, _event_rx) = linked_manager("fence-conflict", &vault).await;
        let generation = manager.owner_fence().unwrap().generation;
        for record in vault.0.lock().unwrap().values_mut() {
            let mut value = serde_json::from_str::<serde_json::Value>(record).unwrap();
            value["owner"]["user_id"] = "b".into();
            *record = value.to_string();
        }
        assert!(manager.drive(Operation::SignOut).await.is_err());
        assert!(manager.owner_fence().is_none());
        let changes = manager.owner_changes();
        assert!(*changes.borrow() > generation);
    }

    #[tokio::test]
    async fn owner_snapshot_pairs_the_lease_with_one_generation() {
        let vault = Arc::new(InspectableSecrets::default());
        let (manager, _events) = linked_manager("fence-snapshot", &vault).await;
        let (fence, generation) = manager.owner_snapshot();
        let fence = fence.expect("linked");
        assert_eq!(fence.user, "a");
        assert_eq!(fence.issuer, ARCA_A);
        // One atomic read: the lease and the generation come from the same
        // live-lock acquisition and can never disagree.
        assert_eq!(fence.generation, generation);
        let original_generation = generation;

        // The snapshot advances with the fence across suspension, so masks
        // built while unlinked stay comparable for consumers.
        let signing_out = tokio::spawn({
            let manager = Arc::clone(&manager);
            async move { manager.drive(Operation::SignOut).await }
        });
        while manager.owner_snapshot().0.is_some() {
            tokio::task::yield_now().await;
        }
        let (fence, generation) = manager.owner_snapshot();
        assert!(fence.is_none());
        assert!(generation > original_generation);
        signing_out.await.unwrap().unwrap();
        let (fence, generation) = manager.owner_snapshot();
        assert!(fence.is_none());
        assert!(generation > original_generation);
    }
}
