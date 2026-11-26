use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use arca_core::transport::{
    HeaderMap, HeaderValue, HttpError, HttpRequest, HttpResponse, HttpTransport, Method,
    StatusCode, Url,
};
use arca_store::{DevicePoll, GitHubEndpoints, RelayStore};
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::advance};

pub const UID: &str = "C002BA38-6D90-4E4C-B12E-DBF47B9EC26F";
pub const LEGACY_UID: &str = "watch-fixture_1";
pub const PRIVATE_REPO: &str = "fixture/relay";
pub const LOGIN: &str = "fixture-user";
pub const TOKEN: &str = "opaque-test-token";
pub const CURRENT_REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_REVISION: &str = "1123456789abcdef0123456789abcdef01234567";
const API: &str = "https://api.github.test";
const WEB: &str = "https://github.test";

#[derive(Default)]
pub struct GitHubFixture {
    pub other_account: AtomicBool,
    pub repo_now_public: AtomicBool,
    pub token_revoked: AtomicBool,
    pub offline: AtomicBool,
    pub no_sessions: AtomicBool,
    pub move_branch_after_listing: AtomicBool,
    pub alternate_polls: AtomicBool,
    pub paged_installations: AtomicBool,
    pub off_origin_page: AtomicBool,
    pub file_reads: AtomicUsize,
    pub content_reads: AtomicUsize,
    pub branch_reads: AtomicUsize,
    pub token_polls: AtomicUsize,
    pub pause_file: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl GitHubFixture {
    pub fn store(self: &Arc<Self>, client_id: Option<&str>) -> RelayStore {
        RelayStore::with_transport(
            client_id,
            MockTransport(self.clone()),
            GitHubEndpoints {
                api: Url::parse(API).unwrap(),
                web: Url::parse(WEB).unwrap(),
            },
        )
        .unwrap()
    }
}

pub async fn authorize(store: &RelayStore) {
    store.set_profile(Some("fixture-profile".into()));
    let start = store.start_device_flow().await.unwrap();
    advance(Duration::from_secs(start.value.interval_seconds.into())).await;
    let result = store.poll_device_flow().await.unwrap();
    assert_eq!(result.generation, start.generation);
    let DevicePoll::Authorized { account } = result.value else {
        panic!("expected authorized")
    };
    assert_eq!(account.login, LOGIN);
}

pub async fn attach(store: &RelayStore) {
    authorize(store).await;
    let connection = store.confirm_repository(LOGIN, PRIVATE_REPO).await.unwrap();
    assert_eq!(connection.value.account.login, LOGIN);
    assert_eq!(connection.value.repository.full_name, PRIVATE_REPO);
}

struct MockTransport(Arc<GitHubFixture>);

#[async_trait]
impl HttpTransport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let github = &self.0;
        let url = request.url.as_str();
        let device_code_url = format!("{WEB}/login/device/code");
        let token_url = format!("{WEB}/login/oauth/access_token");
        assert!(
            matches!(request.method, Method::GET | Method::HEAD)
                || (request.method == Method::POST
                    && [device_code_url.as_str(), token_url.as_str()].contains(&url)),
            "unexpected HTTP method or endpoint: {} {}",
            request.method,
            request.url
        );
        if github.offline.load(SeqCst) {
            return Err(HttpError::RequestFailed);
        }
        if request.method == Method::POST {
            assert!(!request.headers.contains_key("authorization"));
            let fields: std::collections::BTreeMap<_, _> =
                url::form_urlencoded::parse(&request.body).collect();
            assert_eq!(fields["client_id"], "fixture-client");
            if url == device_code_url {
                return Ok(json_response(
                    StatusCode::OK,
                    json!({
                        "device_code": "fixture-device-code", "user_code": "DEMO-CODE", "verification_uri": format!("{WEB}/login/device"),
                        "interval": 5, "expires_in": 120
                    }),
                ));
            }
            assert_eq!(fields["device_code"], "fixture-device-code");
            assert_eq!(
                fields["grant_type"],
                "urn:ietf:params:oauth:grant-type:device_code"
            );
            let poll = github.token_polls.fetch_add(1, SeqCst);
            if github.alternate_polls.load(SeqCst) {
                match poll {
                    0 => {
                        return Ok(json_response(
                            StatusCode::OK,
                            json!({"error": "authorization_pending"}),
                        ));
                    }
                    1 => {
                        return Ok(json_response(
                            StatusCode::OK,
                            json!({"error": "slow_down", "interval": 12}),
                        ));
                    }
                    _ => (),
                }
            }
            return Ok(json_response(
                StatusCode::OK,
                json!({"access_token": TOKEN}),
            ));
        }

        assert_eq!(request.method, Method::GET);
        assert_eq!(request.url.origin().ascii_serialization(), API);
        assert_eq!(request.headers["authorization"], format!("Bearer {TOKEN}"));
        assert_eq!(request.headers["cache-control"], "no-cache");
        let path = request.url.path();
        if path.starts_with("/repos/fixture/relay/contents/") {
            github.content_reads.fetch_add(1, SeqCst);
            assert!(
                request
                    .url
                    .query_pairs()
                    .eq([("ref".into(), CURRENT_REVISION.into())]),
                "content must use a pinned revision"
            );
        }

        match path {
            "/user" if github.token_revoked.load(SeqCst) => Ok(empty(StatusCode::UNAUTHORIZED)),
            "/user" if github.other_account.load(SeqCst) => Ok(json_response(
                StatusCode::OK,
                json!({"id": 200, "login": LOGIN}),
            )),
            "/user" => Ok(json_response(
                StatusCode::OK,
                json!({"id": 100, "login": LOGIN}),
            )),
            "/user/installations" => {
                let mut response =
                    json_response(StatusCode::OK, json!({"installations": [{"id": 10}]}));
                let page2 = request
                    .url
                    .query_pairs()
                    .any(|(key, value)| key == "page" && value == "2");
                if github.paged_installations.load(SeqCst) && !page2 {
                    let origin = if github.off_origin_page.load(SeqCst) {
                        WEB
                    } else {
                        API
                    };
                    let link =
                        format!("<{origin}/user/installations?per_page=100&page=2>; rel=\"next\"");
                    response
                        .headers
                        .insert("link", HeaderValue::from_str(&link).unwrap());
                }
                Ok(response)
            }
            "/user/installations/10/repositories" => Ok(json_response(
                StatusCode::OK,
                json!({"repositories": [repo(false), repo(true)]}),
            )),
            "/repos/fixture/relay" => Ok(json_response(
                StatusCode::OK,
                repo(github.repo_now_public.load(SeqCst)),
            )),
            "/repos/fixture/relay/branches/main" => {
                github.branch_reads.fetch_add(1, SeqCst);
                let revision = if github.move_branch_after_listing.load(SeqCst)
                    && github.content_reads.load(SeqCst) > 0
                {
                    OTHER_REVISION
                } else {
                    CURRENT_REVISION
                };
                Ok(json_response(
                    StatusCode::OK,
                    json!({"commit": {"sha": revision}}),
                ))
            }
            "/repos/fixture/relay/contents/sessions" if github.no_sessions.load(SeqCst) => {
                Ok(empty(StatusCode::NOT_FOUND))
            }
            "/repos/fixture/relay/contents/sessions" => Ok(json_response(
                StatusCode::OK,
                json!([
                    {"name": format!("{UID}.json"), "path": format!("sessions/{UID}.json"), "type": "file"},
                    {"name": format!("{LEGACY_UID}.json"), "path": format!("sessions/{LEGACY_UID}.json"), "type": "file"},
                    {"name": "linked.json", "path": "sessions/linked.json", "type": "symlink"},
                    {"name": "outside.json", "path": "tasks.json", "type": "file"},
                    {"name": "../nested.json", "path": "sessions/../nested.json", "type": "file"}
                ]),
            )),
            file if file == format!("/repos/fixture/relay/contents/sessions/{UID}.json") => {
                github.file_reads.fetch_add(1, SeqCst);
                assert_eq!(request.headers["accept"], "application/vnd.github.raw+json");
                let pause = github.pause_file.lock().unwrap().take();
                if let Some((started, resume)) = pause {
                    started.send(()).unwrap();
                    resume.await.unwrap();
                }
                Ok(raw(include_bytes!("../fixtures/session.json")))
            }
            file if file == format!("/repos/fixture/relay/contents/sessions/{LEGACY_UID}.json") => {
                github.file_reads.fetch_add(1, SeqCst);
                Ok(raw(include_bytes!(
                    "../fixtures/session_without_optional_fields.json"
                )))
            }
            _ => panic!("unexpected GitHub endpoint: {}", request.url),
        }
    }
}

fn repo(public: bool) -> Value {
    json!({
        "id": 1000, "full_name": PRIVATE_REPO,
        "private": !public, "visibility": if public { "public" } else { "private" },
        "default_branch": "main"
    })
}

fn json_response(status: StatusCode, value: Value) -> HttpResponse {
    HttpResponse {
        status,
        headers: HeaderMap::new(),
        body: serde_json::to_vec(&value).unwrap(),
    }
}

fn empty(status: StatusCode) -> HttpResponse {
    HttpResponse {
        status,
        headers: HeaderMap::new(),
        body: Vec::new(),
    }
}

fn raw(bytes: &[u8]) -> HttpResponse {
    HttpResponse {
        status: StatusCode::OK,
        headers: HeaderMap::new(),
        body: bytes.to_vec(),
    }
}
