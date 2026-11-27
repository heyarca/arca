use std::sync::atomic::{AtomicBool, Ordering};

use arca_core::secrets::{SecretStore, SecretStoreError};

use super::*;

struct RetryDelete(AtomicBool);

impl SecretStore for RetryDelete {
    fn get(&self, _: &str) -> Result<Option<String>, SecretStoreError> {
        Ok(None)
    }

    fn set(&self, _: &str, _: &str) -> Result<(), SecretStoreError> {
        panic!("Signing out does not write credentials")
    }

    fn delete(&self, _: &str) -> Result<(), SecretStoreError> {
        if self.0.swap(false, Ordering::SeqCst) {
            Err(SecretStoreError::Unavailable)
        } else {
            Ok(())
        }
    }
}

#[tokio::test]
async fn successful_sign_out_retry_clears_the_published_error() {
    let client = Arc::new(ArcaClient::new("http://127.0.0.1:4000").unwrap());
    let secrets = Arc::new(RetryDelete(AtomicBool::new(true)));
    let controller = SignIn::new("synthetic-profile", client.clone(), secrets.clone());
    assert_eq!(controller.restore().await.unwrap(), SignInState::Idle);
    let mut snapshot = SignInStateChanged {
        revision: 0,
        state: SignInState::Cancelled,
        error: None,
        relay_generation: 0,
        relay_configured: false,
        owner_generation: 0,
    };
    let failed = controller.sign_out().await.map_err(sign_out_error);
    assert_eq!(controller.state(), SignInState::Cancelled);
    snapshot.error = snapshot.error_after(
        &snapshot.state,
        Operation::SignOut.report(&snapshot.state, &failed),
    );
    assert!(matches!(snapshot.error, Some(DesktopError::SignOut { .. })));

    let retry = controller.sign_out().await.map_err(sign_out_error);
    assert_eq!(retry, Ok(()));
    let report = Operation::SignOut.report(&snapshot.state, &retry);
    assert!(
        report.is_some(),
        "Success must explicitly clear the error before the phase changes"
    );
    let fresh = SignIn::new("synthetic-profile", client, secrets);
    assert_eq!(fresh.state(), SignInState::Idle);
    snapshot.error = snapshot.error_after(&fresh.state(), report);
    assert!(snapshot.error.is_none());
}

#[tokio::test(start_paused = true)]
async fn conflicting_sign_out_withholds_old_identity_and_keeps_relay_fenced_until_cleanup() {
    use arca_store::{GitHubEndpoints, MemoryAttachmentStore, RelayError};
    use std::time::Duration;
    use url::Url;

    use crate::relay::tests::{
        ARCA_A, ArcaTransport, InspectableSecrets, LocalTransport, fixture_owner_key, linked,
    };

    let profile_id = "synthetic-live-owner-conflict";
    let issuer = Arc::new(ArcaClient::with_transport(ARCA_A, ArcaTransport("a")).unwrap());
    let arca_vault = Arc::new(InspectableSecrets::default());
    let relay_vault = InspectableSecrets::default();
    let relay_offline = Arc::new(AtomicBool::new(false));
    let github = Url::parse("http://127.0.0.1:4000").unwrap();
    let relay = Arc::new(
        RelayStore::with_transport(
            Some("synthetic-client"),
            LocalTransport(relay_offline.clone()),
            GitHubEndpoints {
                api: github.clone(),
                web: github,
            },
        )
        .unwrap()
        .with_persistence(relay_vault.clone(), MemoryAttachmentStore::default()),
    );
    for owner in ["a", "b"] {
        let generation = relay::select_profile(&relay, profile_id, ARCA_A, &linked(owner));
        let device = relay.start_device_flow(generation).await.unwrap();
        tokio::time::advance(Duration::from_secs(1)).await;
        relay.poll_device_flow(device.generation).await.unwrap();
        relay
            .confirm_repository(device.generation, "fixture", "fixture/private")
            .await
            .unwrap();
    }
    let original_relay_secrets = relay_vault.0.lock().unwrap().clone();
    assert_eq!(original_relay_secrets.len(), 2);
    let owner_a = fixture_owner_key(profile_id, "a");
    let owner_b = fixture_owner_key(profile_id, "b");

    let credential_source = SignIn::new(profile_id, issuer.clone(), arca_vault.clone());
    assert!(credential_source.start().await.unwrap().is_some());
    assert_eq!(credential_source.check_again().await.unwrap(), linked("a"));
    let original_arca_secrets = arca_vault.0.lock().unwrap().clone();
    let (events, mut event_rx) = mpsc::unbounded_channel();
    let manager = ProfileSignIn::new(
        profile_id.into(),
        issuer,
        arca_vault.clone(),
        relay.clone(),
        events,
    );
    assert_eq!(
        manager.drive(Operation::Restore).await.unwrap(),
        linked("a")
    );

    for record in arca_vault.0.lock().unwrap().values_mut() {
        let mut value = serde_json::from_str::<serde_json::Value>(record).unwrap();
        value["owner"]["user_id"] = "b".into();
        *record = value.to_string();
    }
    let conflicting_arca_secrets = arca_vault.0.lock().unwrap().clone();
    relay_offline.store(true, Ordering::SeqCst);
    let conflict: DesktopError = ArcaError::AccountChanged.into();
    assert_eq!(
        manager.drive(Operation::SignOut).await,
        Err(conflict.clone())
    );
    for _ in 0..2 {
        let snapshot = manager.snapshot();
        assert_eq!(snapshot.state, SignInState::Idle);
        assert_eq!(snapshot.error.as_ref(), Some(&conflict));
        assert_eq!(
            relay
                .restore_connection(snapshot.relay_generation)
                .await
                .unwrap_err(),
            RelayError::NoProfile
        );
        assert_eq!(
            relay.list_meetings().await.unwrap_err(),
            RelayError::NoProfile
        );
        assert_eq!(
            relay.read_meeting("synthetic-meeting").await.unwrap_err(),
            RelayError::NoProfile
        );
    }
    assert_eq!(manager.drive(Operation::Start).await, Err(conflict.clone()));
    assert_eq!(
        manager.drive(Operation::SignOut).await,
        Err(conflict.clone())
    );
    let mut last_event = None;
    while let Ok(snapshot) = event_rx.try_recv() {
        last_event = Some(snapshot);
    }
    let last_event = last_event.unwrap();
    assert_eq!(last_event.state, SignInState::Idle);
    assert_eq!(last_event.error, Some(conflict));
    assert_eq!(*arca_vault.0.lock().unwrap(), conflicting_arca_secrets);
    assert_eq!(*relay_vault.0.lock().unwrap(), original_relay_secrets);
    assert!(
        relay
            .inspect_local(&owner_a)
            .unwrap()
            .connection()
            .is_some()
    );
    assert!(
        relay
            .inspect_local(&owner_b)
            .unwrap()
            .connection()
            .is_some()
    );

    *arca_vault.0.lock().unwrap() = original_arca_secrets;
    assert_eq!(
        manager.drive(Operation::SignOut).await.unwrap(),
        SignInState::Idle
    );
    assert!(manager.snapshot().error.is_none());
    assert!(arca_vault.0.lock().unwrap().is_empty());
    assert!(
        relay
            .inspect_local(&owner_a)
            .unwrap()
            .connection()
            .is_none()
    );
    assert!(
        relay
            .inspect_local(&owner_b)
            .unwrap()
            .connection()
            .is_some()
    );
    assert_eq!(relay_vault.0.lock().unwrap().len(), 1);
}
