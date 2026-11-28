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
pub const TOKEN_TWO: &str = "opaque-second-token";
pub const OTHER_REPO: &str = "fixture/relay-next";
const ROOT_TREE: &str = "2123456789abcdef0123456789abcdef01234567";
const SESSIONS_TREE: &str = "3123456789abcdef0123456789abcdef01234567";
const BLOB: &str = "4123456789abcdef0123456789abcdef01234567";
pub const CURRENT_REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_REVISION: &str = "1123456789abcdef0123456789abcdef01234567";
const API: &str = "https://api.github.test";
const WEB: &str = "https://github.test";

#[derive(Default)]
pub struct GitHubFixture {
    pub other_account: AtomicBool,
    pub repo_now_public: AtomicBool,
    pub unknown_repo_visibility: AtomicBool,
    pub token_revoked: AtomicBool,
    pub discovery_revoked: AtomicBool,
    pub issue_second_token: AtomicBool,
    pub non_tree_sessions: AtomicBool,
    pub truncate_tree: AtomicBool,
    pub malformed_note: AtomicBool,
    pub branch_missing: AtomicBool,
    pub branch_renamed: AtomicBool,
    pub branch_redirect: AtomicBool,
    pub ambiguous_commit_conflict: AtomicBool,
    pub commits_denied: AtomicBool,
    pub commit_probes: AtomicUsize,
    pub forbidden_user: Mutex<Option<ForbiddenResponse>>,
    pub empty_repository: AtomicBool,
    pub directory_entry_count: AtomicUsize,
    pub tree_reads: AtomicUsize,
    pub offline: AtomicBool,
    pub no_sessions: AtomicBool,
    pub move_branch_after_listing: AtomicBool,
    pub alternate_polls: AtomicBool,
    pub paged_installations: AtomicBool,
    pub off_origin_page: AtomicBool,
    pub requests: AtomicUsize,
    pub file_reads: AtomicUsize,
    pub content_reads: AtomicUsize,
    pub branch_reads: AtomicUsize,
    pub token_polls: AtomicUsize,
    pub pause_file: Mutex<Option<Pause>>,
    pub pause_branch: Mutex<Option<Pause>>,
    pub pause_user: Mutex<Option<Pause>>,
}

#[derive(Clone, Copy)]
pub enum ForbiddenResponse {
    RetryAfter,
    Exhausted,
    Secondary,
    Permission,
}

type Pause = (oneshot::Sender<()>, oneshot::Receiver<()>);

async fn pause(barrier: &Mutex<Option<Pause>>) {
    let wait = barrier.lock().unwrap().take();
    if let Some((started, resume)) = wait {
        started.send(()).unwrap();
        resume.await.unwrap();
    }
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
    authorize_current(store).await;
}

pub async fn authorize_current(store: &RelayStore) {
    let start = store.start_device_flow(store.generation()).await.unwrap();
    advance(Duration::from_secs(start.value.interval_seconds.into())).await;
    let result = store.poll_device_flow(start.generation).await.unwrap();
    assert_eq!(result.generation, start.generation);
    let DevicePoll::Authorized { account } = result.value else {
        panic!("expected authorized")
    };
    assert_eq!(account.login, LOGIN);
}

pub async fn attach(store: &RelayStore) {
    authorize(store).await;
    let connection = store
        .confirm_repository(store.generation(), LOGIN, PRIVATE_REPO)
        .await
        .unwrap();
    assert_eq!(connection.value.account.login, LOGIN);
    assert_eq!(connection.value.repository.full_name, PRIVATE_REPO);
}

struct MockTransport(Arc<GitHubFixture>);

#[async_trait]
impl HttpTransport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let github = &self.0;
        github.requests.fetch_add(1, SeqCst);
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
                json!({"access_token": if github.issue_second_token.load(SeqCst) { TOKEN_TWO } else { TOKEN }}),
            ));
        }

        assert_eq!(request.method, Method::GET);
        assert_eq!(request.url.origin().ascii_serialization(), API);
        let token = request.headers["authorization"]
            .to_str()
            .unwrap()
            .strip_prefix("Bearer ")
            .unwrap();
        assert!([TOKEN, TOKEN_TWO].contains(&token));
        assert_eq!(request.headers["cache-control"], "no-cache");
        let real_path = request.url.path();
        let (name, id, suffix) =
            if let Some(suffix) = real_path.strip_prefix("/repos/fixture/relay-next") {
                (OTHER_REPO, 2000, Some(suffix))
            } else {
                (
                    PRIVATE_REPO,
                    1000,
                    real_path.strip_prefix("/repos/fixture/relay"),
                )
            };
        let path = suffix.unwrap_or(real_path);
        if path.starts_with("/contents/") || path.starts_with("/git/blobs/") {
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
            "/user" => {
                pause(&github.pause_user).await;
                let forbidden = *github.forbidden_user.lock().unwrap();
                Ok(if let Some(forbidden) = forbidden {
                    forbidden_response(forbidden)
                } else {
                    json_response(StatusCode::OK, json!({"id": 100, "login": LOGIN}))
                })
            }
            "/user/installations" if github.discovery_revoked.load(SeqCst) => {
                Ok(empty(StatusCode::UNAUTHORIZED))
            }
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
                json!({"repositories": [
                    repo(PRIVATE_REPO, 1000, false, "main"), repo("fixture/public", 1001, true, "main"),
                    {"full_name": "fixture/unverified", "private": true}, {"private": true, "visibility": "private"},
                {"full_name": "fixture/invalid", "private": true, "visibility": 1}
                ]}),
            )),
            "" => {
                let mut details = repo(
                    name,
                    id,
                    github.repo_now_public.load(SeqCst),
                    if github.branch_renamed.load(SeqCst) {
                        "renamed"
                    } else {
                        "main"
                    },
                );
                if github.unknown_repo_visibility.load(SeqCst) {
                    details.as_object_mut().unwrap().remove("visibility");
                }
                Ok(json_response(StatusCode::OK, details))
            }
            "/branches/main" | "/branches/renamed" => {
                github.branch_reads.fetch_add(1, SeqCst);
                pause(&github.pause_branch).await;
                if path.ends_with("/main") && github.branch_renamed.load(SeqCst) {
                    if github.branch_redirect.load(SeqCst) {
                        let mut response = empty(StatusCode::MOVED_PERMANENTLY);
                        response.headers.insert(
                            "location",
                            HeaderValue::from_static("https://redirect.invalid/branch"),
                        );
                        return Ok(response);
                    }
                    return Ok(empty(StatusCode::NOT_FOUND));
                }
                if github.empty_repository.load(SeqCst) || github.branch_missing.load(SeqCst) {
                    return Ok(empty(StatusCode::NOT_FOUND));
                }
                let revision = if github.move_branch_after_listing.load(SeqCst)
                    && github.tree_reads.load(SeqCst) > 0
                {
                    OTHER_REVISION
                } else {
                    CURRENT_REVISION
                };
                Ok(json_response(
                    StatusCode::OK,
                    json!({"commit": {"sha": revision, "commit": {"tree": {"sha": ROOT_TREE}}}}),
                ))
            }
            "/commits" => {
                assert!(
                    request
                        .url
                        .query_pairs()
                        .eq([("per_page".into(), "1".into())])
                );
                github.commit_probes.fetch_add(1, SeqCst);
                Ok(if github.commits_denied.load(SeqCst) {
                    empty(StatusCode::FORBIDDEN)
                } else if github.ambiguous_commit_conflict.load(SeqCst) {
                    json_response(StatusCode::CONFLICT, json!({"message": "Conflict"}))
                } else if github.empty_repository.load(SeqCst) {
                    json_response(
                        StatusCode::CONFLICT,
                        json!({"message": "Git Repository is empty."}),
                    )
                } else {
                    json_response(StatusCode::OK, json!([{"sha": CURRENT_REVISION}]))
                })
            }
            tree if tree == format!("/git/trees/{ROOT_TREE}") => {
                github.tree_reads.fetch_add(1, SeqCst);
                assert!(request.url.query().is_none());
                let mut entries = vec![entry("tasks.json", "100644", "blob", BLOB)];
                if !github.no_sessions.load(SeqCst) {
                    if github.non_tree_sessions.load(SeqCst) {
                        entries.push(entry("sessions", "120000", "blob", BLOB));
                    } else {
                        entries.push(entry("sessions", "040000", "tree", SESSIONS_TREE));
                    }
                }
                Ok(tree_response(
                    ROOT_TREE,
                    github.truncate_tree.load(SeqCst),
                    entries,
                ))
            }
            tree if tree == format!("/git/trees/{SESSIONS_TREE}") => {
                github.tree_reads.fetch_add(1, SeqCst);
                assert!(request.url.query().is_none());
                let mut entries = vec![
                    entry(&format!("{UID}.json"), "100644", "blob", BLOB),
                    entry(&format!("{LEGACY_UID}.json"), "100755", "blob", BLOB),
                    entry("linked.json", "120000", "blob", BLOB),
                    entry("outside.json", "160000", "commit", BLOB),
                    entry("../nested.json", "100644", "blob", BLOB),
                ];
                let count = github.directory_entry_count.load(SeqCst);
                for i in entries.len()..count {
                    entries.push(entry(
                        &format!("directory-{i}"),
                        "040000",
                        "tree",
                        SESSIONS_TREE,
                    ));
                }
                Ok(tree_response(SESSIONS_TREE, false, entries))
            }
            file if file == format!("/contents/sessions/{UID}.json") => {
                github.file_reads.fetch_add(1, SeqCst);
                assert_eq!(request.headers["accept"], "application/vnd.github.raw+json");
                pause(&github.pause_file).await;
                let fixture = include_bytes!("../fixtures/session.json");
                if github.malformed_note.load(SeqCst) {
                    let mut body: Value = serde_json::from_slice(fixture).unwrap();
                    body["actionItemsJSON"] = json!("e30="); // An encoded object instead of an array.
                    Ok(json_response(StatusCode::OK, body))
                } else {
                    Ok(raw(fixture))
                }
            }
            file if file == format!("/contents/sessions/{LEGACY_UID}.json") => {
                github.file_reads.fetch_add(1, SeqCst);
                Ok(raw(include_bytes!(
                    "../fixtures/session_without_optional_fields.json"
                )))
            }
            _ => panic!("unexpected GitHub endpoint: {}", request.url),
        }
    }
}

fn forbidden_response(kind: ForbiddenResponse) -> HttpResponse {
    let message = match kind {
        ForbiddenResponse::Secondary => {
            "You have exceeded a secondary rate limit. Please wait a few minutes before you try again."
        }
        ForbiddenResponse::Permission => "Resource not accessible by integration",
        _ => "Request delayed",
    };
    let mut response = json_response(StatusCode::FORBIDDEN, json!({"message": message}));
    match kind {
        ForbiddenResponse::RetryAfter => {
            response
                .headers
                .insert("retry-after", HeaderValue::from_static("30"));
        }
        ForbiddenResponse::Exhausted => {
            response
                .headers
                .insert("x-ratelimit-remaining", HeaderValue::from_static("0"));
        }
        _ => {}
    }
    response
}

fn repo(full_name: &str, id: u64, public: bool, branch: &str) -> Value {
    json!({
        "id": id, "full_name": full_name,
        "private": !public, "visibility": if public { "public" } else { "private" },
        "default_branch": branch
    })
}

fn entry(path: &str, mode: &str, kind: &str, sha: &str) -> Value {
    json!({"path": path, "mode": mode, "type": kind, "sha": sha})
}

fn tree_response(sha: &str, truncated: bool, entries: Vec<Value>) -> HttpResponse {
    json_response(
        StatusCode::OK,
        json!({"sha": sha, "truncated": truncated, "tree": entries}),
    )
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
