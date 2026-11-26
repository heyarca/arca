use std::{sync::Arc, time::Duration};

use arca_core::{
    arca::{AccountIdentity, AccountStats, ArcaClient, ArcaEndpoint, ArcaError, ArcaServerClient},
    secrets::MemorySecretStore,
    sign_in::{SignIn, SignInState},
    transport::{
        HeaderValue, HttpError, HttpRequest, HttpResponse, HttpTransport, ReqwestTransport,
    },
};
use serde_json::json;
use wiremock::{
    Mock, MockBuilder, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

const DEVICE: &str = "fixture-device";
const TOKEN: &str = "d1.fixture-device.fixture-signature";
const MINT: &str = "/api/arca/device";
const ME: &str = "/api/arca/me";

async fn mock_mint(server: &MockServer, count: u64) {
    Mock::given(method("POST"))
        .and(path(MINT))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deviceId": DEVICE,
            "token": TOKEN,
        })))
        .expect(count)
        .mount(server)
        .await;
}

fn whoami() -> MockBuilder {
    Mock::given(method("GET"))
        .and(path(ME))
        .and(header("x-arca-device", TOKEN))
}

fn linked_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "linked": true,
        "deviceId": DEVICE,
        "userId": "fixture-user",
        "organizationId": "fixture-org",
        "email": "fixture@example.test",
        "plan": "free",
        "stats": {"sessionCount": 2, "audioHours": 1.5}
    }))
}

fn expected_linked() -> SignInState {
    SignInState::Linked {
        identity: AccountIdentity {
            user_id: "fixture-user".into(),
            organization_id: "fixture-org".into(),
            email: "fixture@example.test".into(),
            plan: Some("free".into()),
            stats: Some(AccountStats {
                session_count: 2,
                audio_hours: 1.5,
            }),
        },
    }
}

fn with_client(server: &MockServer) -> Arc<ArcaClient> {
    Arc::new(ArcaClient::new(&server.uri()).unwrap())
}

fn sign_in(server: &MockServer) -> SignIn {
    SignIn::new(with_client(server), Arc::new(MemorySecretStore::default()))
}

#[tokio::test]
async fn browser_uses_device_flow_and_status_supplies_the_account() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(2)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let secrets = Arc::new(MemorySecretStore::default());
    let flow = SignIn::new(client.clone(), secrets.clone());

    assert_eq!(flow.restore().await.unwrap(), SignInState::Idle);
    let url = flow.start().await.unwrap().unwrap();
    assert_eq!(url.origin().ascii_serialization(), server.uri());
    assert_eq!(url.path(), "/api/arca/auth/google");
    let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(query.get("flow").unwrap(), "device");
    assert_eq!(query.get("device").unwrap(), TOKEN);
    assert_eq!(flow.state(), SignInState::Waiting);
    assert_eq!(flow.poll().await.unwrap(), expected_linked());
    // A new runtime trusts only the server's current answer, not cached identity.
    let reopened = SignIn::new(client, secrets);
    assert_eq!(reopened.restore().await.unwrap(), expected_linked());
    assert_eq!(reopened.restore().await.unwrap(), expected_linked());
    server.verify().await;
}

#[tokio::test]
async fn check_again_does_not_wait_for_the_next_poll() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "linked": false,
            "deviceId": DEVICE,
        })))
        .up_to_n_times(1)
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let flow = sign_in(&server);

    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.poll().await.unwrap(), SignInState::Waiting);
    assert_eq!(flow.poll().await.unwrap(), SignInState::Waiting);
    assert_eq!(flow.check_again().await.unwrap(), expected_linked());
    server.verify().await;
}

#[tokio::test]
async fn cancel_ends_polling_without_persisting_credentials() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    Mock::given(path(ME))
        .respond_with(linked_response())
        .expect(0)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let secrets = Arc::new(MemorySecretStore::default());
    let flow = SignIn::new(client.clone(), secrets.clone());

    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.cancel(), SignInState::Cancelled);
    assert_eq!(flow.poll().await.unwrap(), SignInState::Cancelled);
    assert_eq!(flow.check_again().await.unwrap(), SignInState::Cancelled);
    let reopened = SignIn::new(client, secrets);
    assert_eq!(reopened.restore().await.unwrap(), SignInState::Idle);
    server.verify().await;
}

#[tokio::test]
async fn expiry_stops_automatic_and_manual_checks() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    Mock::given(path(ME))
        .respond_with(linked_response())
        .expect(0)
        .mount(&server)
        .await;
    let flow = SignIn::with_lifetime(
        with_client(&server),
        Arc::new(MemorySecretStore::default()),
        Duration::ZERO,
    );

    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.state(), SignInState::Expired);
    assert_eq!(flow.poll().await.unwrap(), SignInState::Expired);
    assert_eq!(flow.check_again().await.unwrap(), SignInState::Expired);
    assert_eq!(flow.cancel(), SignInState::Expired);
    server.verify().await;
}

#[tokio::test]
async fn server_errors_are_typed_and_retry_keeps_the_pending_attempt() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(ResponseTemplate::new(503).set_body_string("Do not expose this body"))
        .up_to_n_times(1)
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let flow = sign_in(&server);

    flow.start().await.unwrap().unwrap();
    assert_eq!(
        flow.poll().await.unwrap_err(),
        ArcaError::Server {
            endpoint: ArcaEndpoint::Me,
            status: 503,
        }
    );
    assert_eq!(flow.state(), SignInState::Waiting);
    assert_eq!(flow.check_again().await.unwrap(), expected_linked());
    server.verify().await;
}

struct RewriteProof(Option<HeaderValue>, ReqwestTransport);

#[async_trait::async_trait]
impl HttpTransport for RewriteProof {
    async fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, HttpError> {
        if request.url.path() == ME {
            match self.0.clone() {
                Some(value) => {
                    request.headers.insert("x-arca-device", value);
                }
                None => {
                    request.headers.remove("x-arca-device");
                }
            }
        }
        self.1.send(request).await
    }
}

#[tokio::test]
async fn rejected_device_proof_cannot_link_the_account() {
    let server = MockServer::start().await;
    mock_mint(&server, 2).await;
    whoami()
        .respond_with(linked_response())
        .expect(0)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(ME))
        .respond_with(ResponseTemplate::new(401))
        .expect(2)
        .mount(&server)
        .await;

    for header_value in [Some(HeaderValue::from_static("d1.bad.bad")), None] {
        let client = ArcaClient::with_transport(
            &server.uri(),
            RewriteProof(header_value, ReqwestTransport::new().unwrap()),
        )
        .unwrap();
        let flow = SignIn::new(Arc::new(client), Arc::new(MemorySecretStore::default()));
        flow.start().await.unwrap().unwrap();
        assert_eq!(
            flow.poll().await.unwrap_err(),
            ArcaError::Server {
                endpoint: ArcaEndpoint::Me,
                status: 401,
            }
        );
        assert_eq!(flow.state(), SignInState::Waiting);
    }
    server.verify().await;
}

#[tokio::test]
async fn mint_rejects_a_token_for_a_different_device() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(MINT))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deviceId": "wrong-device",
            "token": TOKEN,
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = with_client(&server).mint_device().await;
    assert!(matches!(
        result,
        Err(ArcaError::InvalidResponse {
            endpoint: ArcaEndpoint::MintDevice
        })
    ));
    server.verify().await;
}

struct DelayedMe {
    transport: ReqwestTransport,
    received: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

#[async_trait::async_trait]
impl HttpTransport for DelayedMe {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let is_me = request.url.path() == ME;
        let response = self.transport.send(request).await?;
        if is_me {
            self.received.notify_one();
            self.release.notified().await;
        }
        Ok(response)
    }
}

#[tokio::test]
async fn late_response_cannot_link_a_restarted_attempt() {
    let server = MockServer::start().await;
    mock_mint(&server, 2).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let received = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let client = Arc::new(
        ArcaClient::with_transport(
            &server.uri(),
            DelayedMe {
                transport: ReqwestTransport::new().unwrap(),
                received: received.clone(),
                release: release.clone(),
            },
        )
        .unwrap(),
    );
    let secrets = Arc::new(MemorySecretStore::default());
    let flow = Arc::new(SignIn::new(client.clone(), secrets.clone()));

    flow.start().await.unwrap().unwrap();
    let pending = tokio::spawn({
        let flow = flow.clone();
        async move { flow.poll().await }
    });
    received.notified().await;
    assert_eq!(flow.cancel(), SignInState::Cancelled);
    flow.start().await.unwrap().unwrap();
    release.notify_one();
    assert_eq!(pending.await.unwrap().unwrap(), SignInState::Waiting);
    assert_eq!(
        SignIn::new(client, secrets).restore().await.unwrap(),
        SignInState::Idle
    );
    server.verify().await;
}
