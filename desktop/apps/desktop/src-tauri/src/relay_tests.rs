use std::{collections::HashMap, sync::Mutex, time::Duration};

use arca_core::{
    secrets::{SecretStore, SecretStoreError},
    transport::{HttpError, HttpRequest, HttpResponse, HttpTransport, Method, StatusCode, Url},
};
use arca_store::{GitHubEndpoints, MemoryAttachmentStore};
use serde_json::json;

use super::*;

const LOCAL_PROFILE: &str = "synthetic-local-profile";
const TOKEN: &str = "synthetic-relay-credential";

#[derive(Clone, Default)]
struct InspectableSecrets(Arc<Mutex<HashMap<String, String>>>);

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

struct LocalTransport;

#[async_trait::async_trait]
impl HttpTransport for LocalTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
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

fn linked(user: &str) -> SignInState {
    SignInState::Linked {
        identity: AccountIdentity {
            user_id: user.into(),
            organization_id: "synthetic-org".into(),
            email: "synthetic@example.test".into(),
            plan: None,
            stats: None,
        },
    }
}

#[tokio::test(start_paused = true)]
async fn sign_out_removes_relay_for_the_old_owner_and_requires_new_authorization() {
    let origin = Url::parse("http://127.0.0.1:4000").unwrap();
    let secrets = InspectableSecrets::default();
    let relay = RelayStore::with_transport(
        Some("synthetic-client"),
        LocalTransport,
        GitHubEndpoints {
            api: origin.clone(),
            web: origin,
        },
    )
    .unwrap()
    .with_persistence(secrets.clone(), MemoryAttachmentStore::default());
    let owner_a = linked("a");
    let owner_b = linked("b");
    let generation_a = select_profile(&relay, LOCAL_PROFILE, &owner_a);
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
    let generation_b = select_profile(&relay, LOCAL_PROFILE, &owner_b);
    assert!(
        relay
            .restore_connection(generation_b)
            .await
            .unwrap()
            .value
            .is_none()
    );
    let generation_a = select_profile(&relay, LOCAL_PROFILE, &owner_a);
    assert!(
        relay
            .restore_connection(generation_a)
            .await
            .unwrap()
            .value
            .is_some()
    );

    disconnect_linked(&relay, &owner_a).unwrap();
    select_profile(&relay, LOCAL_PROFILE, &SignInState::Cancelled);
    assert!(secrets.0.lock().unwrap().is_empty());
    assert_eq!(
        relay
            .restore_connection(attached.generation)
            .await
            .unwrap_err(),
        RelayError::Stale
    );

    for owner in [&owner_b, &owner_a] {
        let generation = select_profile(&relay, LOCAL_PROFILE, owner);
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
