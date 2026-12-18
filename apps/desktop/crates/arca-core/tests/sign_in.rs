use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use arca_core::{
    arca::{AccountIdentity, AccountStats, ArcaClient, ArcaEndpoint, ArcaError, ArcaServerClient},
    secrets::MemorySecretStore,
    sign_in::{SignIn, SignInState, StoredOwner},
    transport::{
        HeaderValue, HttpError, HttpRequest, HttpResponse, HttpTransport, ReqwestTransport,
    },
};
use serde_json::json;
use wiremock::{
    Mock, MockBuilder, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

const PROFILE: &str = "fixture-profile";
const DEVICE: &str = "fixture-device";
const TOKEN: &str = "d1.fixture-device.fixture-signature";
const NEXT_DEVICE: &str = "other-device";
const NEXT_TOKEN: &str = "d1.other-device.other-signature";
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

async fn mock_two_devices(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path(MINT))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"deviceId": DEVICE, "token": TOKEN})),
        )
        .up_to_n_times(1)
        .expect(1)
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(MINT))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"deviceId": NEXT_DEVICE, "token": NEXT_TOKEN})),
        )
        .expect(1)
        .mount(server)
        .await;
}

fn whoami() -> MockBuilder {
    whoami_with(TOKEN)
}

fn whoami_with(token: &str) -> MockBuilder {
    Mock::given(method("GET"))
        .and(path(ME))
        .and(header("x-arca-device", token))
}

fn next_owner() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "linked": true, "deviceId": NEXT_DEVICE, "userId": "other-user",
        "organizationId": "other-org", "email": "other@example.test"
    }))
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
            name: None,
            plan: Some("free".into()),
            stats: Some(AccountStats {
                session_count: 2,
                audio_hours: 1.5,
            }),
        },
    }
}

fn expected_stored_owner() -> StoredOwner {
    StoredOwner {
        user_id: "fixture-user".into(),
        organization_id: "fixture-org".into(),
    }
}

fn origin(server: &MockServer) -> String {
    format!("http://localhost:{}", server.address().port())
}

fn with_client(server: &MockServer) -> Arc<ArcaClient> {
    Arc::new(ArcaClient::new(&origin(server)).unwrap())
}

fn sign_in(server: &MockServer) -> SignIn {
    SignIn::new(
        PROFILE,
        with_client(server),
        Arc::new(MemorySecretStore::default()),
    )
}

#[tokio::test]
async fn browser_uses_device_flow_and_status_supplies_the_account() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(3)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let secrets = Arc::new(MemorySecretStore::default());
    let flow = SignIn::new(PROFILE, client.clone(), secrets.clone());

    assert_eq!(flow.restore().await.unwrap(), SignInState::Idle);
    let url = flow.start().await.unwrap().unwrap();
    let url = url.as_url();
    assert_eq!(url.origin().ascii_serialization(), origin(&server));
    assert_eq!(url.path(), "/api/arca/auth/google");
    let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(query.get("flow").unwrap(), "device");
    assert_eq!(query.get("device").unwrap(), TOKEN);
    assert_eq!(flow.state(), SignInState::Waiting);
    assert_eq!(flow.poll().await.unwrap(), expected_linked());
    // A new runtime trusts only the server's current answer, not cached identity.
    let reopened = SignIn::new(PROFILE, client, secrets);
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
    let flow = SignIn::new(PROFILE, client.clone(), secrets.clone());

    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.cancel(), SignInState::Cancelled);
    assert_eq!(flow.poll().await.unwrap(), SignInState::Cancelled);
    assert_eq!(flow.check_again().await.unwrap(), SignInState::Cancelled);
    let reopened = SignIn::new(PROFILE, client, secrets);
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
        PROFILE,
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
            &origin(&server),
            RewriteProof(header_value, ReqwestTransport::new().unwrap()),
        )
        .unwrap();
        let flow = SignIn::new(
            PROFILE,
            Arc::new(client),
            Arc::new(MemorySecretStore::default()),
        );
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

struct DelayOnce {
    transport: ReqwestTransport,
    path: &'static str,
    enabled: Arc<AtomicBool>,
    received: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

#[async_trait::async_trait]
impl HttpTransport for DelayOnce {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let hold = request.url.path() == self.path && self.enabled.swap(false, Ordering::SeqCst);
        let response = self.transport.send(request).await?;
        if hold {
            self.received.notify_one();
            self.release.notified().await;
        }
        Ok(response)
    }
}

struct Delay {
    enabled: Arc<AtomicBool>,
    received: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl Delay {
    fn client(server: &MockServer, path: &'static str, enabled: bool) -> (Self, Arc<ArcaClient>) {
        let gate = Self {
            enabled: Arc::new(AtomicBool::new(enabled)),
            received: Arc::default(),
            release: Arc::default(),
        };
        let client = ArcaClient::with_transport(
            &origin(server),
            DelayOnce {
                transport: ReqwestTransport::new().unwrap(),
                path,
                enabled: gate.enabled.clone(),
                received: gate.received.clone(),
                release: gate.release.clone(),
            },
        )
        .unwrap();
        (gate, Arc::new(client))
    }

    async fn reach(&self) {
        tokio::time::timeout(Duration::from_secs(5), self.received.notified())
            .await
            .unwrap();
    }
}

fn browser_token(url: &arca_core::arca::BrowserSignInUrl) -> String {
    url.as_url()
        .query_pairs()
        .find(|(key, _)| key == "device")
        .unwrap()
        .1
        .into_owned()
}

#[tokio::test]
async fn cancel_abandons_the_proof_even_if_the_old_browser_claims_it() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"linked": false, "deviceId": NEXT_DEVICE})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let (gate, client) = Delay::client(&server, ME, true);
    let secrets = Arc::new(MemorySecretStore::default());
    let flow = Arc::new(SignIn::new(PROFILE, client.clone(), secrets.clone()));

    assert_eq!(browser_token(&flow.start().await.unwrap().unwrap()), TOKEN);
    let stale = tokio::spawn({
        let flow = flow.clone();
        async move { flow.poll().await }
    });
    gate.reach().await;
    assert_eq!(flow.cancel(), SignInState::Cancelled);
    assert_eq!(
        browser_token(&flow.start().await.unwrap().unwrap()),
        NEXT_TOKEN
    );
    gate.release.notify_one();
    assert_eq!(stale.await.unwrap().unwrap(), SignInState::Waiting);
    assert_eq!(flow.poll().await.unwrap(), SignInState::Waiting);
    assert_eq!(
        SignIn::new(PROFILE, client, secrets)
            .restore()
            .await
            .unwrap(),
        SignInState::Idle
    );
    server.verify().await;
}

#[tokio::test]
async fn profile_switch_discards_reordered_completion_and_never_overwrites_another_profile() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(next_owner())
        .expect(2)
        .mount(&server)
        .await;
    let (gate, client) = Delay::client(&server, ME, true);
    let secrets = Arc::new(MemorySecretStore::default());
    let a = Arc::new(SignIn::new("local-a", client.clone(), secrets.clone()));
    let b = SignIn::new("local-b", client.clone(), secrets.clone());
    a.start().await.unwrap().unwrap();
    let late = tokio::spawn({
        let a = a.clone();
        async move { a.poll().await }
    });
    gate.reach().await;
    a.deactivate();
    assert_eq!(
        browser_token(&b.start().await.unwrap().unwrap()),
        NEXT_TOKEN
    );
    let linked_b = b.poll().await.unwrap();
    assert!(
        matches!(&linked_b, SignInState::Linked { identity } if identity.user_id == "other-user")
    );
    gate.release.notify_one();
    assert_eq!(late.await.unwrap().unwrap(), SignInState::Cancelled);
    assert!(a.start().await.unwrap().is_none());
    assert_eq!(
        SignIn::new("local-a", client.clone(), secrets.clone())
            .restore()
            .await
            .unwrap(),
        SignInState::Idle
    );
    assert_eq!(
        SignIn::new("local-b", client, secrets)
            .restore()
            .await
            .unwrap(),
        linked_b
    );
    server.verify().await;
}

#[tokio::test]
async fn same_runtime_restore_clears_relinked_unlinked_unauthorized_and_unavailable_identity() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    let answers = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from([
        linked_response(),
        ResponseTemplate::new(200).set_body_json(json!({
            "linked": true, "deviceId": DEVICE, "userId": "different-user",
            "organizationId": "different-org", "email": "different@example.test"
        })),
        linked_response(),
        ResponseTemplate::new(200).set_body_json(json!({"linked": false, "deviceId": DEVICE})),
        linked_response(),
        ResponseTemplate::new(401),
        linked_response(),
    ])));
    whoami()
        .respond_with(move |_: &wiremock::Request| answers.lock().unwrap().pop_front().unwrap())
        .expect(7)
        .mount(&server)
        .await;
    let offline = Arc::new(AtomicBool::new(false));
    let client = ArcaClient::with_transport(
        &origin(&server),
        OfflineTransport {
            offline: offline.clone(),
            transport: ReqwestTransport::new().unwrap(),
        },
    )
    .unwrap();
    let flow = SignIn::new(
        PROFILE,
        Arc::new(client),
        Arc::new(MemorySecretStore::default()),
    );
    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.poll().await.unwrap(), expected_linked());

    assert_eq!(flow.restore().await.unwrap_err(), ArcaError::AccountChanged);
    assert_eq!(flow.state(), SignInState::Idle);
    assert_eq!(
        flow.stored_owner().await.unwrap(),
        Some(expected_stored_owner())
    );
    assert_eq!(flow.restore().await.unwrap(), expected_linked());
    assert_eq!(flow.restore().await.unwrap(), SignInState::Idle);
    assert_eq!(flow.restore().await.unwrap(), expected_linked());
    assert_eq!(
        flow.restore().await.unwrap_err(),
        ArcaError::Server {
            endpoint: ArcaEndpoint::Me,
            status: 401
        }
    );
    assert_eq!(flow.state(), SignInState::Idle);
    assert_eq!(flow.restore().await.unwrap(), expected_linked());
    offline.store(true, Ordering::SeqCst);
    assert_eq!(
        flow.restore().await.unwrap_err(),
        ArcaError::from(HttpError::RequestFailed)
    );
    assert_eq!(flow.state(), SignInState::Idle);
    server.verify().await;
}

struct OfflineTransport {
    offline: Arc<AtomicBool>,
    transport: ReqwestTransport,
}

#[async_trait::async_trait]
impl HttpTransport for OfflineTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(HttpError::RequestFailed);
        }
        self.transport.send(request).await
    }
}

#[tokio::test]
async fn restarting_a_bound_profile_cannot_accept_a_new_account() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    whoami()
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(next_owner())
        .expect(1)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let secrets = Arc::new(MemorySecretStore::default());
    let a = SignIn::new(PROFILE, client.clone(), secrets.clone());
    a.start().await.unwrap().unwrap();
    assert_eq!(a.poll().await.unwrap(), expected_linked());
    let reopened = SignIn::new(PROFILE, client, secrets);
    assert!(reopened.restore().await.is_err());
    reopened.start().await.unwrap().unwrap();
    assert_eq!(
        reopened.poll().await.unwrap_err(),
        ArcaError::AccountChanged
    );
    assert_eq!(reopened.state(), SignInState::Idle);
    server.verify().await;
}

#[tokio::test]
async fn dropping_mint_allows_immediate_restart() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    let (gate, client) = Delay::client(&server, MINT, true);
    let flow = Arc::new(SignIn::new(
        PROFILE,
        client,
        Arc::new(MemorySecretStore::default()),
    ));
    let mint = tokio::spawn({
        let flow = flow.clone();
        async move { flow.start().await }
    });
    gate.reach().await;
    mint.abort();
    assert!(mint.await.unwrap_err().is_cancelled());
    assert_eq!(flow.state(), SignInState::Idle);
    assert_eq!(
        browser_token(&flow.start().await.unwrap().unwrap()),
        NEXT_TOKEN
    );
    server.verify().await;
}

#[tokio::test]
async fn dropping_poll_and_restore_releases_each_operation() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(4)
        .mount(&server)
        .await;
    let (gate, client) = Delay::client(&server, ME, true);
    let flow = Arc::new(SignIn::new(
        PROFILE,
        client,
        Arc::new(MemorySecretStore::default()),
    ));
    flow.start().await.unwrap().unwrap();
    let poll = tokio::spawn({
        let flow = flow.clone();
        async move { flow.poll().await }
    });
    gate.reach().await;
    poll.abort();
    assert!(poll.await.unwrap_err().is_cancelled());
    assert_eq!(flow.poll().await.unwrap(), expected_linked());

    gate.enabled.store(true, Ordering::SeqCst);
    let restore = tokio::spawn({
        let flow = flow.clone();
        async move { flow.restore().await }
    });
    gate.reach().await;
    assert_eq!(flow.state(), SignInState::Starting);
    restore.abort();
    assert!(restore.await.unwrap_err().is_cancelled());
    assert_eq!(flow.state(), SignInState::Idle);
    assert_eq!(flow.restore().await.unwrap(), expected_linked());
    server.verify().await;
}

#[derive(Default)]
struct BlockingStore {
    store: MemorySecretStore,
    read_gate: std::sync::Mutex<Option<std::sync::mpsc::Receiver<bool>>>,
    write_gate: std::sync::Mutex<Option<std::sync::mpsc::Receiver<bool>>>,
    delete_fails: AtomicBool,
    entered: tokio::sync::Notify,
}

impl BlockingStore {
    fn gate(&self, writing: bool) -> std::sync::mpsc::Sender<bool> {
        let (send, recv) = std::sync::mpsc::channel();
        let slot = if writing {
            &self.write_gate
        } else {
            &self.read_gate
        };
        *slot.lock().unwrap() = Some(recv);
        send
    }

    fn wait_for_release(&self, writing: bool) -> Result<(), arca_core::secrets::SecretStoreError> {
        let slot = if writing {
            &self.write_gate
        } else {
            &self.read_gate
        };
        let gate = slot.lock().unwrap().take();
        if let Some(gate) = gate {
            self.entered.notify_one();
            if gate.recv_timeout(Duration::from_secs(5)) != Ok(true) {
                return Err(arca_core::secrets::SecretStoreError::Unavailable);
            }
        }
        Ok(())
    }

    async fn reach(&self) {
        tokio::time::timeout(Duration::from_secs(5), self.entered.notified())
            .await
            .unwrap();
    }
}

impl arca_core::secrets::SecretStore for BlockingStore {
    fn get(&self, account: &str) -> Result<Option<String>, arca_core::secrets::SecretStoreError> {
        self.wait_for_release(false)?;
        self.store.get(account)
    }

    fn set(&self, account: &str, value: &str) -> Result<(), arca_core::secrets::SecretStoreError> {
        self.wait_for_release(true)?;
        self.store.set(account, value)
    }

    fn delete(&self, account: &str) -> Result<(), arca_core::secrets::SecretStoreError> {
        self.wait_for_release(true)?;
        if self.delete_fails.load(Ordering::SeqCst) {
            return Err(arca_core::secrets::SecretStoreError::Unavailable);
        }
        self.store.delete(account)
    }
}

#[tokio::test]
async fn dropping_a_blocked_secret_read_does_not_latch_restore() {
    let server = MockServer::start().await;
    let store = Arc::new(BlockingStore::default());
    let read = store.gate(false);
    let flow = Arc::new(SignIn::new(PROFILE, with_client(&server), store.clone()));
    let pending = tokio::spawn({
        let flow = flow.clone();
        async move { flow.restore().await }
    });
    store.reach().await;
    assert_eq!(flow.state(), SignInState::Starting);
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    assert_eq!(flow.restore().await.unwrap(), SignInState::Idle);
    read.send(true).unwrap();
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn blocked_persistence_keeps_state_responsive_and_has_an_explicit_commit_point() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(3)
        .mount(&server)
        .await;
    let store = Arc::new(BlockingStore::default());
    let client = with_client(&server);
    let flow = Arc::new(SignIn::new(PROFILE, client.clone(), store.clone()));
    flow.start().await.unwrap().unwrap();

    let write = store.gate(true);
    let pending = tokio::spawn({
        let flow = flow.clone();
        async move { flow.check_again().await }
    });
    store.reach().await;
    assert_eq!(flow.state(), SignInState::Saving);
    assert_eq!(flow.cancel(), SignInState::Saving);
    assert!(flow.start().await.unwrap().is_none());
    write.send(false).unwrap();
    assert_eq!(
        pending.await.unwrap().unwrap_err(),
        arca_core::secrets::SecretStoreError::Unavailable.into()
    );
    assert_eq!(flow.state(), SignInState::Waiting);

    let write = store.gate(true);
    let pending = tokio::spawn({
        let flow = flow.clone();
        async move { flow.check_again().await }
    });
    store.reach().await;
    pending.abort();
    assert!(pending.await.unwrap_err().is_cancelled());
    write.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while flow.state() == SignInState::Saving {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(flow.state(), expected_linked());
    assert_eq!(
        SignIn::new(PROFILE, client, store).restore().await.unwrap(),
        expected_linked()
    );
    server.verify().await;
}

#[tokio::test]
async fn reordered_saves_preserve_both_profiles_and_do_not_publish_the_departing_identity() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .expect(2)
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(next_owner())
        .expect(2)
        .mount(&server)
        .await;
    let store = Arc::new(BlockingStore::default());
    let client = with_client(&server);
    let a = Arc::new(SignIn::new("local-a", client.clone(), store.clone()));
    let b = SignIn::new("local-b", client.clone(), store.clone());
    a.start().await.unwrap().unwrap();
    let write_a = store.gate(true);
    let pending_a = tokio::spawn({
        let a = a.clone();
        async move { a.check_again().await }
    });
    store.reach().await;
    a.deactivate();
    b.start().await.unwrap().unwrap();
    let linked_b = b.poll().await.unwrap();
    assert!(
        matches!(&linked_b, SignInState::Linked { identity } if identity.user_id == "other-user")
    );
    write_a.send(true).unwrap();
    assert_eq!(pending_a.await.unwrap().unwrap(), SignInState::Cancelled);
    assert_eq!(
        SignIn::new("local-a", client.clone(), store.clone())
            .restore()
            .await
            .unwrap(),
        expected_linked()
    );
    assert_eq!(
        SignIn::new("local-b", client, store)
            .restore()
            .await
            .unwrap(),
        linked_b
    );
    server.verify().await;
}

#[tokio::test]
async fn reentering_a_profile_drains_its_retired_save_before_starting() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .expect(2)
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(next_owner())
        .expect(1)
        .mount(&server)
        .await;

    let client = with_client(&server);
    let store = Arc::new(BlockingStore::default());
    let original = Arc::new(SignIn::new("local-p", client.clone(), store.clone()));
    original.start().await.unwrap().unwrap();
    let blocked_write = store.gate(true);
    let save = tokio::spawn({
        let original = original.clone();
        async move { original.check_again().await }
    });
    store.reach().await;
    original.deactivate();
    let other = SignIn::new("local-q", client.clone(), store.clone());
    assert_eq!(other.restore().await.unwrap(), SignInState::Idle);
    other.deactivate();

    let reopened = SignIn::new("local-p", client, store);
    let mut start = std::pin::pin!(reopened.start());
    assert!(
        tokio::time::timeout(Duration::from_millis(100), start.as_mut())
            .await
            .is_err(),
        "Reopened profile started before its previous save finished"
    );
    blocked_write.send(true).unwrap();
    assert_eq!(save.await.unwrap().unwrap(), SignInState::Cancelled);
    assert_eq!(browser_token(&start.await.unwrap().unwrap()), NEXT_TOKEN);
    assert_eq!(
        reopened.poll().await.unwrap_err(),
        ArcaError::AccountChanged
    );
    assert_eq!(reopened.restore().await.unwrap(), expected_linked());
    server.verify().await;
}

#[tokio::test]
async fn sign_out_refuses_an_in_progress_verified_save() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let store = Arc::new(BlockingStore::default());
    let flow = Arc::new(SignIn::new(PROFILE, client.clone(), store.clone()));
    flow.start().await.unwrap().unwrap();

    let write = store.gate(true);
    let save = tokio::spawn({
        let flow = flow.clone();
        async move { flow.check_again().await }
    });
    store.reach().await;
    assert_eq!(
        flow.sign_out().await.unwrap_err(),
        ArcaError::SignOutWhileSaving
    );
    assert_eq!(flow.state(), SignInState::Saving);
    write.send(true).unwrap();
    assert_eq!(save.await.unwrap().unwrap(), expected_linked());
    flow.sign_out().await.unwrap();
    assert_eq!(flow.stored_owner().await.unwrap(), None);
    assert_eq!(
        SignIn::new(PROFILE, client, store).restore().await.unwrap(),
        SignInState::Idle
    );
    server.verify().await;
}

#[tokio::test]
async fn sign_out_deletes_the_saved_proof_and_discards_a_late_link() {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .up_to_n_times(1)
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    whoami()
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "linked": true, "deviceId": NEXT_DEVICE, "userId": "fixture-user",
            "organizationId": "fixture-org", "email": "fixture@example.test"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let (gate, client) = Delay::client(&server, ME, false);
    let store = Arc::new(MemorySecretStore::default());
    let flow = Arc::new(SignIn::new(PROFILE, client.clone(), store.clone()));
    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.poll().await.unwrap(), expected_linked());
    assert!(flow.restore().await.is_err());
    flow.start().await.unwrap().unwrap();

    gate.enabled.store(true, Ordering::SeqCst);
    let late = tokio::spawn({
        let flow = flow.clone();
        async move { flow.poll().await }
    });
    gate.reach().await;
    flow.sign_out().await.unwrap();
    gate.release.notify_one();
    assert_eq!(late.await.unwrap().unwrap(), SignInState::Cancelled);
    assert!(flow.start().await.unwrap().is_none());
    assert_eq!(
        SignIn::new(PROFILE, client, store).restore().await.unwrap(),
        SignInState::Idle
    );
    server.verify().await;
}

#[tokio::test]
async fn sign_out_surfaces_store_failure_and_remains_retired() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let store = Arc::new(BlockingStore::default());
    let client = with_client(&server);
    let flow = SignIn::new(PROFILE, client.clone(), store.clone());
    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.poll().await.unwrap(), expected_linked());

    store.delete_fails.store(true, Ordering::SeqCst);
    assert_eq!(
        flow.sign_out().await.unwrap_err(),
        arca_core::secrets::SecretStoreError::Unavailable.into()
    );
    assert_eq!(flow.state(), SignInState::Cancelled);
    assert!(flow.start().await.unwrap().is_none());
    store.delete_fails.store(false, Ordering::SeqCst);
    flow.sign_out().await.unwrap();
    assert_eq!(
        SignIn::new(PROFILE, client, store).restore().await.unwrap(),
        SignInState::Idle
    );
    server.verify().await;
}

async fn check_replacement_survives_old_sign_out_retry(failed_first: bool) {
    let server = MockServer::start().await;
    mock_two_devices(&server).await;
    whoami()
        .respond_with(linked_response())
        .expect(if failed_first { 2 } else { 1 })
        .mount(&server)
        .await;
    whoami_with(NEXT_TOKEN)
        .respond_with(next_owner())
        .expect(2)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let store = Arc::new(BlockingStore::default());
    let old = SignIn::new(PROFILE, client.clone(), store.clone());
    old.start().await.unwrap().unwrap();
    assert_eq!(old.poll().await.unwrap(), expected_linked());

    if failed_first {
        store.delete_fails.store(true, Ordering::SeqCst);
        assert!(old.sign_out().await.is_err());
        store.delete_fails.store(false, Ordering::SeqCst);
        let recovery = SignIn::new(PROFILE, client.clone(), store.clone());
        assert_eq!(recovery.restore().await.unwrap(), expected_linked());
        recovery.sign_out().await.unwrap();
    } else {
        old.sign_out().await.unwrap();
    }

    let replacement = SignIn::new(PROFILE, client, store);
    replacement.start().await.unwrap().unwrap();
    let linked = replacement.poll().await.unwrap();
    assert!(
        matches!(&linked, SignInState::Linked { identity } if identity.user_id == "other-user")
    );
    old.sign_out().await.unwrap();
    assert_eq!(old.stored_owner().await.unwrap(), None);
    assert_eq!(replacement.restore().await.unwrap(), linked);
    server.verify().await;
}

#[tokio::test]
async fn replacement_links_between_successful_sign_out_and_duplicate() {
    check_replacement_survives_old_sign_out_retry(false).await;
}

#[tokio::test]
async fn replacement_links_between_failed_sign_out_and_retry() {
    check_replacement_survives_old_sign_out_retry(true).await;
}

#[tokio::test]
async fn deactivated_controller_cannot_sign_out_the_profile() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(2)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let store = Arc::new(MemorySecretStore::default());
    let retired = SignIn::new(PROFILE, client.clone(), store.clone());
    retired.start().await.unwrap().unwrap();
    assert_eq!(retired.poll().await.unwrap(), expected_linked());
    retired.deactivate();
    retired.sign_out().await.unwrap();
    assert_eq!(
        SignIn::new(PROFILE, client, store).restore().await.unwrap(),
        expected_linked()
    );
    server.verify().await;
}

#[tokio::test]
async fn replacement_read_waits_for_a_registered_deletion() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let client = with_client(&server);
    let store = Arc::new(BlockingStore::default());
    let old = Arc::new(SignIn::new(PROFILE, client.clone(), store.clone()));
    old.start().await.unwrap().unwrap();
    assert_eq!(old.poll().await.unwrap(), expected_linked());

    let delete = store.gate(true);
    let signing_out = tokio::spawn({
        let old = old.clone();
        async move { old.sign_out().await }
    });
    store.reach().await;
    assert_eq!(old.state(), SignInState::Cancelled);
    let replacement = SignIn::new(PROFILE, client, store);
    let mut restore = std::pin::pin!(replacement.restore());
    assert!(
        tokio::time::timeout(Duration::from_millis(100), restore.as_mut())
            .await
            .is_err()
    );
    delete.send(true).unwrap();
    signing_out.await.unwrap().unwrap();
    assert_eq!(restore.await.unwrap(), SignInState::Idle);
    server.verify().await;
}

#[tokio::test]
async fn stored_owner_waits_for_the_registered_save() {
    let server = MockServer::start().await;
    mock_mint(&server, 1).await;
    whoami()
        .respond_with(linked_response())
        .expect(1)
        .mount(&server)
        .await;
    let store = Arc::new(BlockingStore::default());
    let flow = Arc::new(SignIn::new(PROFILE, with_client(&server), store.clone()));
    flow.start().await.unwrap().unwrap();
    assert_eq!(flow.stored_owner().await.unwrap(), None);

    let write = store.gate(true);
    let pending = tokio::spawn({
        let flow = flow.clone();
        async move { flow.poll().await }
    });
    store.reach().await;
    let mut owner = std::pin::pin!(flow.stored_owner());
    assert!(
        tokio::time::timeout(Duration::from_millis(100), owner.as_mut())
            .await
            .is_err()
    );
    write.send(true).unwrap();
    assert_eq!(pending.await.unwrap().unwrap(), expected_linked());
    assert_eq!(owner.await.unwrap(), Some(expected_stored_owner()));
    server.verify().await;
}
