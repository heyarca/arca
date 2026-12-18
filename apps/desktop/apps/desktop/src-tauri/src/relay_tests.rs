use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use arca_core::{
    arca::{AccountIdentity, ArcaClient, ArcaError, ArcaServerClient},
    secrets::{SecretStore, SecretStoreError},
    sign_in::SignIn,
    transport::{HttpError, HttpRequest, HttpResponse, HttpTransport, Method, StatusCode, Url},
};
use arca_store::{GitHubEndpoints, MemoryAttachmentStore};
use serde_json::json;

use super::*;

const LOCAL_PROFILE: &str = "synthetic-local-profile";
const TOKEN: &str = "synthetic-relay-credential";
pub(crate) const ARCA_A: &str = "http://localhost:4010/";
const ARCA_B: &str = "http://localhost:4020/";

#[derive(Clone, Default)]
pub(crate) struct InspectableSecrets(pub(crate) Arc<Mutex<HashMap<String, String>>>);

impl SecretStore for InspectableSecrets {
    fn get(&self, account: &str) -> Result<Option<String>, SecretStoreError> {
        Ok(self.0.lock().unwrap().get(account).cloned())
    }

    fn set(&self, account: &str, token: &str) -> Result<(), SecretStoreError> {
        self.0
            .lock()
            .unwrap()
            .insert(account.to_owned(), token.to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), SecretStoreError> {
        self.0.lock().unwrap().remove(account);
        Ok(())
    }
}

pub(crate) struct LocalTransport(pub(crate) Arc<AtomicBool>);
pub(crate) struct ArcaTransport(pub(crate) &'static str);

#[async_trait::async_trait]
impl HttpTransport for ArcaTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        assert_eq!(request.url.host_str(), Some("localhost"));
        let body = match (request.method, request.url.path()) {
            (Method::POST, "/api/arca/device") => {
                json!({ "deviceId": "synthetic-id", "token": "d1.synthetic-id.synthetic-signature" })
            }
            (Method::GET, "/api/arca/me") => {
                json!({ "deviceId": "synthetic-id", "linked": true, "userId": self.0, "organizationId": "synthetic-org", "email": "synthetic@example.test" })
            }
            _ => panic!("Unexpected request to synthetic Arca"),
        };
        Ok(HttpResponse {
            status: StatusCode::OK,
            headers: Default::default(),
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

#[async_trait::async_trait]
impl HttpTransport for LocalTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        assert!(
            !self.0.load(Ordering::SeqCst),
            "Offline cleanup must not use GitHub"
        );
        assert_eq!(request.url.host_str(), Some("127.0.0.1"));
        let body = match (request.method, request.url.path()) {
            (Method::POST, "/login/device/code") => json!({
                "device_code": "synthetic-device", "user_code": "TEST-ONLY",
                "verification_uri": "http://127.0.0.1:4000/login/device",
                "interval": 1, "expires_in": 30,
            }),
            (Method::POST, "/login/oauth/access_token") => json!({ "access_token": TOKEN }),
            (Method::GET, "/user") => json!({ "id": 1, "login": "fixture" }),
            (Method::GET, "/repos/fixture/private") => json!({
                "id": 2, "full_name": "fixture/private", "private": true,
                "visibility": "private", "default_branch": "main",
            }),
            (Method::GET, "/repos/fixture/private/branches/main") => json!({
                "commit": { "sha": "a".repeat(40), "commit": { "tree": { "sha": "b".repeat(40) } } },
            }),
            _ => panic!("Unexpected request to the synthetic relay"),
        };
        Ok(HttpResponse {
            status: StatusCode::OK,
            headers: Default::default(),
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

pub(crate) fn fixture_owner_key(profile: &str, user: &str) -> String {
    owner_key(profile, ARCA_A, "synthetic-org", user)
}

pub(crate) fn linked(user: &str) -> SignInState {
    SignInState::Linked {
        identity: AccountIdentity {
            user_id: user.into(),
            organization_id: "synthetic-org".into(),
            email: "synthetic@example.test".into(),
            name: None,
            plan: None,
            stats: None,
        },
    }
}

#[tokio::test(start_paused = true)]
async fn sign_out_removes_relay_for_the_old_owner_and_requires_new_authorization() {
    let origin = Url::parse("http://127.0.0.1:4000").unwrap();
    let secrets = InspectableSecrets::default();
    let relay_offline = Arc::new(AtomicBool::new(false));
    let relay = RelayStore::with_transport(
        Some("synthetic-client"),
        LocalTransport(relay_offline.clone()),
        GitHubEndpoints {
            api: origin.clone(),
            web: origin,
        },
    )
    .unwrap()
    .with_persistence(secrets.clone(), MemoryAttachmentStore::default());
    let owner_a = linked("a");
    let owner_b = linked("b");
    let generation_a = select_profile(&relay, LOCAL_PROFILE, ARCA_A, &owner_a);
    let device = relay.start_device_flow(generation_a).await.unwrap();
    tokio::time::advance(Duration::from_secs(1)).await;
    relay.poll_device_flow(device.generation).await.unwrap();
    let attached = relay
        .confirm_repository(device.generation, "fixture", "fixture/private")
        .await
        .unwrap();
    assert!(
        secrets
            .0
            .lock()
            .unwrap()
            .values()
            .any(|value| value == TOKEN)
    );

    // A different owner cannot restore A's attachment even before A explicitly disconnects.
    let generation_b = select_profile(&relay, LOCAL_PROFILE, ARCA_A, &owner_b);
    assert!(
        relay
            .restore_connection(generation_b)
            .await
            .unwrap()
            .value
            .is_none()
    );
    let generation_a = select_profile(&relay, LOCAL_PROFILE, ARCA_A, &owner_a);
    assert!(
        relay
            .restore_connection(generation_a)
            .await
            .unwrap()
            .value
            .is_some()
    );

    let same_ids_other_deployment = select_profile(&relay, LOCAL_PROFILE, ARCA_B, &owner_a);
    assert!(
        relay
            .restore_connection(same_ids_other_deployment)
            .await
            .unwrap()
            .value
            .is_none()
    );
    disconnect_owner(&relay, LOCAL_PROFILE, ARCA_B, "synthetic-org", "a").unwrap();
    assert!(
        secrets
            .0
            .lock()
            .unwrap()
            .values()
            .any(|value| value == TOKEN)
    );

    let arca_secrets = Arc::new(InspectableSecrets::default());
    let good_client = Arc::new(ArcaClient::with_transport(ARCA_A, ArcaTransport("a")).unwrap());
    let previous = SignIn::new(LOCAL_PROFILE, good_client.clone(), arca_secrets.clone());
    assert!(previous.start().await.unwrap().is_some());
    assert_eq!(previous.check_again().await.unwrap(), owner_a);
    let mismatched_client =
        Arc::new(ArcaClient::with_transport(ARCA_A, ArcaTransport("b")).unwrap());
    let restarted = SignIn::new(
        LOCAL_PROFILE,
        mismatched_client.clone(),
        arca_secrets.clone(),
    );
    assert_eq!(
        restarted.restore().await.unwrap_err(),
        ArcaError::AccountChanged
    );
    select_profile(&relay, LOCAL_PROFILE, ARCA_A, &restarted.state());
    relay_offline.store(true, Ordering::SeqCst);
    cleanup_persisted_owner(
        &relay,
        &restarted,
        LOCAL_PROFILE,
        mismatched_client.credential_scope(),
        None,
    )
    .await
    .unwrap();
    restarted.sign_out().await.unwrap();
    let relinked = SignIn::new(LOCAL_PROFILE, good_client, arca_secrets);
    assert!(relinked.start().await.unwrap().is_some());
    assert_eq!(relinked.check_again().await.unwrap(), owner_a);
    assert!(secrets.0.lock().unwrap().is_empty());
    assert_eq!(
        relay
            .restore_connection(attached.generation)
            .await
            .unwrap_err(),
        RelayError::Stale
    );

    for owner in [&owner_b, &owner_a] {
        let generation = select_profile(&relay, LOCAL_PROFILE, ARCA_A, owner);
        assert!(
            relay
                .restore_connection(generation)
                .await
                .unwrap()
                .value
                .is_none()
        );
        assert_eq!(
            relay.repositories().await.unwrap_err(),
            RelayError::InvalidToken
        );
    }
}

#[tokio::test(start_paused = true)]
async fn linked_sign_out_removes_relay_even_if_the_arca_device_item_was_deleted() {
    let profile = "synthetic-profile-missing-device";
    let gh = Url::parse("http://127.0.0.1:4000").unwrap();
    let secrets = InspectableSecrets::default();
    let relay_offline = Arc::new(AtomicBool::new(false));
    let relay = RelayStore::with_transport(
        Some("synthetic-client"),
        LocalTransport(relay_offline.clone()),
        GitHubEndpoints {
            api: gh.clone(),
            web: gh,
        },
    )
    .unwrap()
    .with_persistence(secrets.clone(), MemoryAttachmentStore::default());
    let owner_a = linked("a");
    for issuer in [ARCA_A, ARCA_B] {
        let generation = select_profile(&relay, profile, issuer, &owner_a);
        let device = relay.start_device_flow(generation).await.unwrap();
        tokio::time::advance(Duration::from_secs(1)).await;
        relay.poll_device_flow(device.generation).await.unwrap();
        relay
            .confirm_repository(device.generation, "fixture", "fixture/private")
            .await
            .unwrap();
    }
    let key_a = owner_key(profile, ARCA_A, "synthetic-org", "a");
    let key_b = owner_key(profile, ARCA_B, "synthetic-org", "a");
    // Simulate an orphaned second GitHub token slot from an interrupted store transaction.
    for key in [&key_a, &key_b] {
        secrets
            .set(&format!("github-relay:2:{key}"), "synthetic-orphan-token")
            .unwrap();
    }
    let before_cleanup = secrets.0.lock().unwrap().clone();
    assert_eq!(before_cleanup.len(), 4);

    let arca_secrets = Arc::new(InspectableSecrets::default());
    let client = Arc::new(ArcaClient::with_transport(ARCA_A, ArcaTransport("a")).unwrap());
    let controller = SignIn::new(profile, client.clone(), arca_secrets.clone());
    assert!(controller.start().await.unwrap().is_some());
    assert_eq!(controller.check_again().await.unwrap(), owner_a);
    let captured = crate::sign_in::verified_sign_out_owner(controller.state())
        .unwrap()
        .unwrap();
    assert_eq!(
        controller.stored_owner().await.unwrap().as_ref(),
        Some(&captured)
    );
    relay.set_profile(None);
    relay_offline.store(true, Ordering::SeqCst);
    let inconsistent = StoredOwner {
        user_id: "wrong-owner".into(),
        organization_id: captured.organization_id.clone(),
    };
    let failed = cleanup_persisted_owner(
        &relay,
        &controller,
        profile,
        client.credential_scope(),
        Some(&inconsistent),
    )
    .await;
    assert!(matches!(
        failed,
        Err(DesktopError::Arca {
            error: ArcaError::AccountChanged
        })
    ));
    assert_eq!(*secrets.0.lock().unwrap(), before_cleanup);

    arca_secrets.0.lock().unwrap().clear();
    assert!(controller.stored_owner().await.unwrap().is_none());
    assert_eq!(controller.state(), owner_a);
    cleanup_persisted_owner(
        &relay,
        &controller,
        profile,
        client.credential_scope(),
        Some(&captured),
    )
    .await
    .unwrap();
    controller.sign_out().await.unwrap();
    assert!(relay.inspect_local(&key_a).unwrap().connection().is_none());
    assert!(relay.inspect_local(&key_b).unwrap().connection().is_some());
    for slot in 1..=2 {
        assert!(
            secrets
                .get(&format!("github-relay:{slot}:{key_a}"))
                .unwrap()
                .is_none()
        );
        let same_slot = format!("github-relay:{slot}:{key_b}");
        assert_eq!(
            secrets.get(&same_slot).unwrap().as_ref(),
            before_cleanup.get(&same_slot)
        );
    }
}
