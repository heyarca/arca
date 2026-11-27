use std::net::SocketAddr;
use std::time::Duration;

use arca_core::harness::{HarnessClient, HarnessClientError, SecretToken, StreamItem};
use arca_core::transport::Url;
use arca_harness_api::{
    ApprovalAction, ApprovalDecision, ApprovalId, ApprovalRespondRequest, ApprovalState,
    ApprovalSummary, CreateRunRequest, EventsPage, IdempotencyKey, PostMessageRequest, ProjectId,
    RunEvent, RunEventKind, RunId, RunList, RunListItem, RunState, RunSummary, ServiceIdentity,
    StopRunRequest, ThreadId, UserId,
};
use futures_util::Stream;
use futures_util::StreamExt;
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, header, method, path},
};

const TOKEN: &str = "tok-harness-test-0000000000000000";
const RUN_ID: &str = "run-1";
const ITEM_TIMEOUT: Duration = Duration::from_secs(10);
const SSE_HEADERS: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n";

fn client_at(base: Url) -> HarnessClient {
    HarnessClient::new(base, SecretToken::new(TOKEN)).unwrap()
}

fn client_at_addr(addr: SocketAddr) -> HarnessClient {
    client_at(Url::parse(&format!("http://{addr}/")).unwrap())
}

fn run_summary(state: RunState, last_event_sequence: u64) -> RunSummary {
    RunSummary {
        run_id: RunId(RUN_ID.into()),
        project_id: ProjectId("proj-1".into()),
        thread_id: Some(ThreadId("thread-1".into())),
        state,
        last_event_sequence,
        created_at: "2026-11-26T00:00:00Z".into(),
        updated_at: "2026-11-26T00:00:00Z".into(),
    }
}

fn run_event(sequence: u64, kind: RunEventKind) -> RunEvent {
    RunEvent {
        sequence,
        run_id: RunId(RUN_ID.into()),
        at: "2026-11-26T00:00:01Z".into(),
        kind,
    }
}

fn run_event_value(sequence: u64, kind: RunEventKind) -> serde_json::Value {
    serde_json::to_value(run_event(sequence, kind)).unwrap()
}

fn snapshot_page(run: RunSummary, events: Vec<RunEvent>) -> serde_json::Value {
    serde_json::to_value(EventsPage::Snapshot { run, events }).unwrap()
}

fn sse_frame(event_name: &str, payload: &serde_json::Value, id: u64) -> Vec<u8> {
    format!("id: {id}\nevent: {event_name}\ndata: {payload}\n\n").into_bytes()
}

async fn read_request_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        let read = stream.read(&mut byte).await.unwrap();
        assert!(read > 0, "the connection closed before the request head");
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

fn request_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then_some(value.trim())
    })
}

async fn next_item<S>(stream: &mut S) -> StreamItem
where
    S: Stream<Item = Result<StreamItem, HarnessClientError>> + Unpin,
{
    tokio::time::timeout(ITEM_TIMEOUT, stream.next())
        .await
        .expect("timed out waiting for a stream item")
        .expect("the stream ended early")
        .expect("the stream errored")
}

async fn assert_stream_ends<S>(stream: &mut S)
where
    S: Stream<Item = Result<StreamItem, HarnessClientError>> + Unpin,
{
    let ended = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("timed out waiting for the stream to end");
    assert!(ended.is_none(), "the stream kept yielding past its end");
}

fn end_frame(last_event_sequence: u64) -> Vec<u8> {
    format!("event: end\ndata: {{\"lastEventSequence\":{last_event_sequence}}}\n\n").into_bytes()
}

async fn await_client_close(stream: &mut TcpStream) {
    let mut byte = [0u8; 1];
    let read = tokio::time::timeout(ITEM_TIMEOUT, stream.read(&mut byte))
        .await
        .expect("timed out waiting for the client to drop the connection")
        .unwrap();
    assert_eq!(read, 0, "the client kept the desynced connection open");
}

#[cfg(unix)]
mod local_socket {
    use super::*;
    use bytes::Bytes;
    use http_body_util::BodyExt as _;
    use hyper_util::rt::TokioIo;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type BoxBody = http_body_util::combinators::BoxBody<Bytes, std::convert::Infallible>;
    type Recorded = std::sync::Arc<Mutex<Vec<RecordedRequest>>>;

    struct RecordedRequest {
        path: String,
        headers: Vec<(String, String)>,
    }

    fn local_identity(user: &str) -> ServiceIdentity {
        ServiceIdentity {
            issuer: "https://arca.example.com".into(),
            user_id: UserId(user.into()),
        }
    }

    fn temp_harness_dir(tag: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        // The default temporary directory sits behind a symlink on macOS; the client
        // refuses symlinked components, so the directory must be created at the real path.
        let base = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let dir = base.join(format!(
            "arca-h-{}-{}-{tag}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    fn json_response(status: u16, body: &serde_json::Value) -> http::Response<BoxBody> {
        http::Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .body(http_body_util::Full::new(Bytes::from(body.to_string())).boxed())
            .unwrap()
    }

    fn sse_response(chunks: Vec<Vec<u8>>) -> http::Response<BoxBody> {
        let stream = futures_util::stream::iter(chunks.into_iter().map(|chunk| {
            Ok::<_, std::convert::Infallible>(hyper::body::Frame::data(Bytes::from(chunk)))
        }));
        http::Response::builder()
            .status(200)
            .header("content-type", "text/event-stream")
            .body(http_body_util::BodyExt::boxed(
                http_body_util::StreamBody::new(stream),
            ))
            .unwrap()
    }

    async fn handle_local(
        request: http::Request<hyper::body::Incoming>,
        recorded: Recorded,
        identity: ServiceIdentity,
        events_connections: std::sync::Arc<AtomicUsize>,
    ) -> http::Response<BoxBody> {
        let headers = request
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let path = request.uri().path().to_owned();
        recorded.lock().unwrap().push(RecordedRequest {
            path: path.clone(),
            headers,
        });
        let identity_of_run = run_summary(RunState::Queued, 0);
        match (request.method().as_str(), path.as_str()) {
            ("GET", "/v3/identity") => json_response(200, &serde_json::to_value(identity).unwrap()),
            ("GET", "/v3/runs") => {
                let list = RunList {
                    runs: vec![RunListItem {
                        run: identity_of_run,
                        title: Some("local run".into()),
                    }],
                };
                json_response(200, &serde_json::to_value(list).unwrap())
            }
            ("POST", "/v3/runs") => {
                json_response(201, &serde_json::to_value(identity_of_run).unwrap())
            }
            ("GET", "/v3/runs/run-1") => {
                json_response(200, &serde_json::to_value(identity_of_run).unwrap())
            }
            ("GET", "/v3/runs/run-1/events") => {
                let connection = events_connections.fetch_add(1, Ordering::Relaxed);
                if connection == 0 {
                    // Events 1 and 2, then the connection closes without `end`.
                    sse_response(vec![
                        sse_frame(
                            "run-event",
                            &run_event_value(
                                1,
                                RunEventKind::UserMessage {
                                    text: "first".into(),
                                },
                            ),
                            1,
                        ),
                        sse_frame(
                            "run-event",
                            &run_event_value(
                                2,
                                RunEventKind::UserMessage {
                                    text: "on it".into(),
                                },
                            ),
                            2,
                        ),
                    ])
                } else {
                    sse_response(vec![
                        sse_frame(
                            "run-event",
                            &run_event_value(
                                2,
                                RunEventKind::UserMessage {
                                    text: "on it".into(),
                                },
                            ),
                            2,
                        ),
                        sse_frame(
                            "run-event",
                            &run_event_value(
                                3,
                                RunEventKind::UserMessage {
                                    text: "again".into(),
                                },
                            ),
                            3,
                        ),
                        sse_frame(
                            "run-event",
                            &run_event_value(
                                4,
                                RunEventKind::StateChanged {
                                    from: RunState::Running,
                                    to: RunState::Stopped,
                                },
                            ),
                            4,
                        ),
                        end_frame(4),
                    ])
                }
            }
            _ => json_response(404, &json!({ "code": "notFound", "message": "no detail" })),
        }
    }

    async fn spawn_local_harness(
        socket_path: &std::path::Path,
        identity: ServiceIdentity,
    ) -> (Recorded, Arc<AtomicUsize>) {
        let listener = tokio::net::UnixListener::bind(socket_path).unwrap();
        let recorded: Recorded = Arc::default();
        let events_connections = Arc::new(AtomicUsize::new(0));
        let connections = Arc::new(AtomicUsize::new(0));
        let recorded_task = recorded.clone();
        let connections_task = connections.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                connections_task.fetch_add(1, Ordering::Relaxed);
                let recorded = recorded_task.clone();
                let identity = identity.clone();
                let events_connections = events_connections.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request| {
                        let recorded = recorded.clone();
                        let identity = identity.clone();
                        let events_connections = events_connections.clone();
                        async move {
                            Ok::<_, std::convert::Infallible>(
                                handle_local(request, recorded, identity, events_connections).await,
                            )
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        (recorded, connections)
    }

    fn delivered_sequences(items: Vec<StreamItem>) -> Vec<u64> {
        items
            .iter()
            .filter_map(|item| match item {
                StreamItem::Event(event) => Some(event.sequence),
                StreamItem::Snapshot { .. } => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn operations_never_reach_a_replaced_daemon() {
        let dir = temp_harness_dir("replace");
        let socket = dir.join("harness.sock");
        let (recorded_a, _connections_a) =
            spawn_local_harness(&socket, local_identity("user-1")).await;
        let client = local_client(&socket);

        // The first operation verifies daemon A and warms nothing.
        client.list_runs().await.unwrap();

        // Daemon A is replaced at the same path by a same-uid daemon provisioned for
        // another account.
        std::fs::remove_file(&socket).unwrap();
        let (recorded_b, _connections_b) =
            spawn_local_harness(&socket, local_identity("someone-else")).await;

        let error = client.list_runs().await.unwrap_err();
        assert_eq!(error, HarnessClientError::IdentityMismatch);

        let b = recorded_b.lock().unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].path, "/v3/identity");
        let a = recorded_a.lock().unwrap();
        assert_eq!(a.len(), 2);
    }

    #[tokio::test]
    async fn sse_reconnect_after_replacement_verifies_again() {
        let dir = temp_harness_dir("reconnect");
        let socket = dir.join("harness.sock");
        let (recorded_a, _connections_a) =
            spawn_local_harness(&socket, local_identity("user-1")).await;
        let client = local_client(&socket);

        let mut stream = client.events(RunId(RUN_ID.into()), None);
        assert!(matches!(
            next_item(&mut stream).await,
            StreamItem::Event(event) if event.sequence == 1
        ));
        next_item(&mut stream).await;

        // Daemon A closes the stream and is replaced before the client reconnects.
        std::fs::remove_file(&socket).unwrap();
        let (recorded_b, _connections_b) =
            spawn_local_harness(&socket, local_identity("someone-else")).await;

        match tokio::time::timeout(ITEM_TIMEOUT, stream.next())
            .await
            .expect("timed out waiting for the reconnect")
        {
            None => panic!("the stream must end with the refusal, not silently"),
            Some(Err(HarnessClientError::IdentityMismatch)) => {}
            Some(other) => panic!("the replaced daemon must not be subscribed to: {other:?}"),
        }
        let b = recorded_b.lock().unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].path, "/v3/identity");
        let _ = recorded_a;
    }

    fn local_client(socket: &std::path::Path) -> HarnessClient {
        HarnessClient::local(socket.to_path_buf(), local_identity("user-1")).unwrap()
    }

    fn assert_no_authorization(requests: &[RecordedRequest]) {
        for request in requests {
            assert!(
                !request
                    .headers
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("authorization")),
                "no Authorization header may be sent over the socket"
            );
        }
    }

    #[tokio::test]
    async fn local_transport_never_sends_an_authorization_header() {
        let dir = temp_harness_dir("auth");
        let socket = dir.join("harness.sock");
        let identity = local_identity("user-1");
        let (recorded, _connections) = spawn_local_harness(&socket, identity.clone()).await;
        let client = local_client(&socket);

        client.list_runs().await.unwrap();
        client
            .create_run(CreateRunRequest {
                project_id: ProjectId("proj-1".into()),
                text: "fix the build".into(),
                idempotency_key: IdempotencyKey("key-a".into()),
            })
            .await
            .unwrap();

        let requests = recorded.lock().unwrap();
        assert_no_authorization(&requests);
        // Every operation opens a verified connection: identity, list, identity, create.
        assert_eq!(
            requests
                .iter()
                .map(|request| request.path.as_str())
                .collect::<Vec<_>>(),
            vec!["/v3/identity", "/v3/runs", "/v3/identity", "/v3/runs"]
        );
    }

    #[tokio::test]
    async fn local_identity_mismatch_is_refused_before_any_api_call() {
        let dir = temp_harness_dir("mismatch");
        let socket = dir.join("harness.sock");
        let (recorded, _connections) =
            spawn_local_harness(&socket, local_identity("someone-else")).await;
        let client = local_client(&socket);

        let error = client.list_runs().await.unwrap_err();
        assert_eq!(error, HarnessClientError::IdentityMismatch);

        let requests = recorded.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/v3/identity");
    }

    #[tokio::test]
    async fn session_operations_share_one_verified_connection() {
        let dir = temp_harness_dir("session");
        let socket = dir.join("harness.sock");
        let (recorded_a, connections_a) =
            spawn_local_harness(&socket, local_identity("user-1")).await;
        let client = local_client(&socket);

        {
            let session = client.connect().await.unwrap();
            session.list_runs().await.unwrap();
            session.get_run(&RunId(RUN_ID.into())).await.unwrap();
        }

        // Identity, list and get ran over one keep-alive connection to daemon A.
        assert_eq!(connections_a.load(Ordering::Relaxed), 1);
        {
            let a = recorded_a.lock().unwrap();
            assert_eq!(
                a.iter()
                    .map(|request| request.path.as_str())
                    .collect::<Vec<_>>(),
                vec!["/v3/identity", "/v3/runs", "/v3/runs/run-1"]
            );
        }

        // A session opened after the replacement refuses the new daemon.
        std::fs::remove_file(&socket).unwrap();
        let (recorded_b, _) = spawn_local_harness(&socket, local_identity("someone-else")).await;
        let error = client.connect().await.unwrap_err();
        assert_eq!(error, HarnessClientError::IdentityMismatch);
        let b = recorded_b.lock().unwrap();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].path, "/v3/identity");
    }

    #[tokio::test]
    async fn unsafe_local_socket_paths_are_refused() {
        let shared = temp_harness_dir("shared");
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        let socket = shared.join("harness.sock");
        let error = HarnessClient::local(socket.clone(), local_identity("user-1")).unwrap_err();
        assert_eq!(error, HarnessClientError::UnsafeSocket);

        let safe = temp_harness_dir("symlinked");
        std::fs::create_dir(safe.join("real")).unwrap();
        std::os::unix::fs::symlink(safe.join("real"), safe.join("link")).unwrap();
        let socket = safe.join("link").join("harness.sock");
        let error = HarnessClient::local(socket, local_identity("user-1")).unwrap_err();
        assert_eq!(error, HarnessClientError::UnsafeSocket);

        let safe_socket = temp_harness_dir("socketlink");
        std::fs::write(safe_socket.join("elsewhere"), b"not a socket").unwrap();
        std::os::unix::fs::symlink(
            safe_socket.join("elsewhere"),
            safe_socket.join("harness.sock"),
        )
        .unwrap();
        let error =
            HarnessClient::local(safe_socket.join("harness.sock"), local_identity("user-1"))
                .unwrap_err();
        assert_eq!(error, HarnessClientError::UnsafeSocket);
    }

    #[tokio::test]
    async fn local_socket_stream_resumes_and_ends() {
        let dir = temp_harness_dir("stream");
        let socket = dir.join("harness.sock");
        let (recorded, _connections) = spawn_local_harness(&socket, local_identity("user-1")).await;
        let client = local_client(&socket);

        let mut stream = client.events(RunId(RUN_ID.into()), None);
        let mut delivered = Vec::new();
        while let Some(item) = tokio::time::timeout(ITEM_TIMEOUT, stream.next())
            .await
            .expect("timed out waiting for a stream item")
        {
            delivered.push(item.unwrap());
        }
        assert_eq!(delivered_sequences(delivered), vec![1, 2, 3, 4]);

        let requests = recorded.lock().unwrap();
        assert_no_authorization(&requests);
        let events: Vec<&RecordedRequest> = requests
            .iter()
            .filter(|request| request.path.ends_with("/events"))
            .collect();
        assert_eq!(events.len(), 2);
        assert!(
            !events[0]
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("last-event-id"))
        );
        assert_eq!(
            events[1]
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("last-event-id"))
                .map(|(_, value)| value.as_str()),
            Some("2")
        );
    }
}

#[tokio::test]
async fn create_run_accepts_created_and_replayed_runs() {
    let server = MockServer::start().await;
    let summary = run_summary(RunState::Queued, 0);
    for (key, status) in [("key-a", 201), ("key-b", 200)] {
        Mock::given(method("POST"))
            .and(path("/v3/runs"))
            .and(body_partial_json(json!({ "idempotencyKey": key })))
            .and(header("authorization", format!("Bearer {TOKEN}")))
            .respond_with(ResponseTemplate::new(status).set_body_json(&summary))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = client_at(Url::parse(&server.uri()).unwrap());
    let make_request = |key: &str| CreateRunRequest {
        project_id: ProjectId("proj-1".into()),
        text: "fix the build".into(),
        idempotency_key: IdempotencyKey(key.into()),
    };
    for key in ["key-a", "key-b"] {
        let run = client.create_run(make_request(key)).await.unwrap();
        assert_eq!(run, summary);
    }
    server.verify().await;
}

#[tokio::test]
async fn message_stop_and_approval_routes_post_json_bodies() {
    let server = MockServer::start().await;
    let running = run_summary(RunState::Running, 7);
    Mock::given(method("POST"))
        .and(path("/v3/runs/run-1/messages"))
        .and(body_partial_json(
            json!({ "text": "continue", "idempotencyKey": "m-1" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&running))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v3/runs/run-1/stop"))
        .and(body_partial_json(json!({ "idempotencyKey": "s-1" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(run_summary(RunState::Stopped, 8)))
        .expect(1)
        .mount(&server)
        .await;
    let approval = ApprovalSummary {
        approval_id: ApprovalId("ap-1".into()),
        run_id: RunId(RUN_ID.into()),
        state: ApprovalState::Approved,
        action: ApprovalAction::GitPush {
            remote: "origin".into(),
            branch: "feature".into(),
            commit: "0123456789abcdef".into(),
        },
        expires_at: "2026-11-26T01:00:00Z".into(),
    };
    Mock::given(method("POST"))
        .and(path("/v3/approvals/ap-1/respond"))
        .and(body_partial_json(
            json!({ "decision": "approve", "idempotencyKey": "a-1" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&approval))
        .expect(1)
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    let message = client
        .post_message(
            &RunId(RUN_ID.into()),
            PostMessageRequest {
                text: "continue".into(),
                idempotency_key: IdempotencyKey("m-1".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(message, running);
    let stopped = client
        .stop_run(
            &RunId(RUN_ID.into()),
            StopRunRequest {
                idempotency_key: IdempotencyKey("s-1".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(stopped.state, RunState::Stopped);
    let responded = client
        .respond_approval(
            &ApprovalId("ap-1".into()),
            ApprovalRespondRequest {
                decision: ApprovalDecision::Approve,
                idempotency_key: IdempotencyKey("a-1".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(responded, approval);
    server.verify().await;
}

#[tokio::test]
async fn list_runs_decodes_the_200_body_and_maps_errors() {
    let server = MockServer::start().await;
    let list = RunList {
        runs: vec![
            RunListItem {
                run: run_summary(RunState::Running, 12),
                title: Some("fix the build".into()),
            },
            RunListItem {
                run: run_summary(RunState::Stopped, 3),
                title: None,
            },
        ],
    };
    Mock::given(method("GET"))
        .and(path("/v3/runs"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(&list))
        .expect(1)
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    assert_eq!(client.list_runs().await.unwrap(), list);
    server.verify().await;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/runs"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({ "code": "unauthorized", "message": "no detail" })),
        )
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    assert_eq!(
        client.list_runs().await.unwrap_err(),
        HarnessClientError::Unauthorized
    );
}

#[tokio::test]
async fn error_codes_map_to_typed_variants() {
    let cases: &[(&str, u16, HarnessClientError)] = &[
        ("notFound", 404, HarnessClientError::NotFound),
        ("forbidden", 403, HarnessClientError::Forbidden),
        ("unauthorized", 401, HarnessClientError::Unauthorized),
        (
            "idempotencyConflict",
            409,
            HarnessClientError::IdempotencyConflict,
        ),
        (
            "invalidTransition",
            409,
            HarnessClientError::InvalidTransition,
        ),
        ("approvalExpired", 410, HarnessClientError::ApprovalExpired),
        (
            "approvalConsumed",
            409,
            HarnessClientError::ApprovalConsumed,
        ),
        ("unavailable", 503, HarnessClientError::Unavailable),
        ("internal", 500, HarnessClientError::Internal),
        ("payloadTooLarge", 413, HarnessClientError::PayloadTooLarge),
        ("badRequest", 400, HarnessClientError::BadRequest),
    ];
    for (code, status, expected) in cases {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/runs/run-1"))
            .respond_with(
                ResponseTemplate::new(*status)
                    .set_body_json(json!({ "code": code, "message": "no detail" })),
            )
            .mount(&server)
            .await;
        let client = client_at(Url::parse(&server.uri()).unwrap());
        let error = client.get_run(&RunId(RUN_ID.into())).await.unwrap_err();
        assert_eq!(&error, expected, "the {code} body must map to {expected:?}");
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/runs/run-1"))
        .respond_with(
            ResponseTemplate::new(418)
                .set_body_json(json!({ "code": "teapot", "message": "no detail" })),
        )
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    assert_eq!(
        client.get_run(&RunId(RUN_ID.into())).await.unwrap_err(),
        HarnessClientError::UnexpectedStatus { status: 418 }
    );

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/runs/run-1"))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>bad gateway</html>"))
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    assert_eq!(
        client.get_run(&RunId(RUN_ID.into())).await.unwrap_err(),
        HarnessClientError::UnexpectedStatus { status: 502 }
    );
}

#[tokio::test]
async fn token_is_sent_but_never_in_debug_output() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/runs/run-1"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(run_summary(RunState::Running, 0)))
        .expect(1)
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    client.get_run(&RunId(RUN_ID.into())).await.unwrap();
    server.verify().await;

    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let unreachable = client_at_addr(listener.local_addr().unwrap());
    drop(listener);
    let transport_error = unreachable
        .get_run(&RunId(RUN_ID.into()))
        .await
        .unwrap_err();

    let rendered = [
        format!("{client:?}"),
        format!("{:?}", SecretToken::new(TOKEN)),
        format!("{transport_error:?}"),
    ];
    for text in rendered {
        assert!(!text.contains(TOKEN));
    }
    assert!(format!("{client:?}").contains("[redacted]"));
}

#[tokio::test]
async fn oversized_response_bodies_are_refused() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/runs/run-1"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'a'; 17 * 1024 * 1024]))
        .mount(&server)
        .await;
    let client = client_at(Url::parse(&server.uri()).unwrap());
    assert_eq!(
        client.get_run(&RunId(RUN_ID.into())).await.unwrap_err(),
        HarnessClientError::Decode
    );
}

#[tokio::test]
async fn non_loopback_http_bases_are_refused() {
    for base in [
        "http://10.0.0.5:8080/",
        "http://example.com/",
        "http://192.168.1.20/",
    ] {
        let error =
            HarnessClient::new(Url::parse(base).unwrap(), SecretToken::new(TOKEN)).expect_err(base);
        assert_eq!(error, HarnessClientError::InvalidBaseUrl, "{base}");
    }
    for base in [
        "https://harness.example.com/",
        "http://localhost:9999/",
        "http://127.0.0.1:9999/",
    ] {
        assert!(
            HarnessClient::new(Url::parse(base).unwrap(), SecretToken::new(TOKEN)).is_ok(),
            "{base}"
        );
    }
}

#[tokio::test]
async fn snapshot_stream_ignores_keepalives_and_ends_on_end() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (release, held_open) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        stream.write_all(b": keepalive\n\n").await.unwrap();
        stream
            .write_all(b"event: keepalive\ndata: {}\n\n")
            .await
            .unwrap();
        let run = run_summary(RunState::Running, 2);
        stream
            .write_all(&sse_frame(
                "snapshot",
                &snapshot_page(
                    run,
                    vec![
                        run_event(
                            1,
                            RunEventKind::UserMessage {
                                text: "first".into(),
                            },
                        ),
                        run_event(
                            2,
                            RunEventKind::AgentMessage {
                                text: "on it".into(),
                            },
                        ),
                    ],
                ),
                2,
            ))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    3,
                    RunEventKind::UserMessage {
                        text: "again".into(),
                    },
                ),
                3,
            ))
            .await
            .unwrap();
        stream.write_all(&end_frame(3)).await.unwrap();
        let _ = held_open.await;
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    let StreamItem::Snapshot { run, events } = next_item(&mut stream).await else {
        panic!("the first item must be the snapshot");
    };
    assert_eq!(run.state, RunState::Running);
    assert_eq!(run.last_event_sequence, 2);
    assert_eq!(events.len(), 2);
    assert!(matches!(
        next_item(&mut stream).await,
        StreamItem::Event(event) if event.sequence == 3
    ));
    // The stream ends on `end` while the server socket stays open.
    assert_stream_ends(&mut stream).await;
    drop(release);
    server.await.unwrap();
}

#[tokio::test]
async fn diagnostics_after_the_terminal_event_are_delivered_before_end() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        for (sequence, kind) in [
            (
                1,
                RunEventKind::UserMessage {
                    text: "first".into(),
                },
            ),
            (
                2,
                RunEventKind::StateChanged {
                    from: RunState::Running,
                    to: RunState::Stopped,
                },
            ),
            (
                3,
                RunEventKind::Error {
                    code: "cleanup".into(),
                    message: "worktree archived".into(),
                },
            ),
        ] {
            stream
                .write_all(&sse_frame(
                    "run-event",
                    &run_event_value(sequence, kind),
                    sequence,
                ))
                .await
                .unwrap();
        }
        stream.write_all(&end_frame(3)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    for sequence in [1, 2, 3] {
        assert!(
            matches!(
                next_item(&mut stream).await,
                StreamItem::Event(event) if event.sequence == sequence
            ),
            "the diagnostic event {sequence} must be delivered"
        );
    }
    assert_stream_ends(&mut stream).await;
    server.await.unwrap();
}

#[tokio::test]
async fn dropped_stream_resumes_with_last_event_id_without_duplicates() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        for (sequence, text) in [(1, "first"), (2, "on it")] {
            stream
                .write_all(&sse_frame(
                    "run-event",
                    &run_event_value(sequence, RunEventKind::UserMessage { text: text.into() }),
                    sequence,
                ))
                .await
                .unwrap();
        }
        drop(stream);

        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), Some("2"));
        stream.write_all(SSE_HEADERS).await.unwrap();
        // The server replays the boundary event; the client must not deliver it twice.
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    2,
                    RunEventKind::UserMessage {
                        text: "on it".into(),
                    },
                ),
                2,
            ))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    3,
                    RunEventKind::UserMessage {
                        text: "again".into(),
                    },
                ),
                3,
            ))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    4,
                    RunEventKind::StateChanged {
                        from: RunState::Running,
                        to: RunState::Stopped,
                    },
                ),
                4,
            ))
            .await
            .unwrap();
        // The server closes without `end`: a dropped connection, not the end of the stream.
        drop(stream);

        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), Some("4"));
        stream.write_all(SSE_HEADERS).await.unwrap();
        stream.write_all(&end_frame(4)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    let mut delivered = Vec::new();
    while let Some(item) = tokio::time::timeout(ITEM_TIMEOUT, stream.next())
        .await
        .expect("timed out waiting for a stream item")
    {
        delivered.push(item.unwrap());
    }
    let sequences: Vec<u64> = delivered
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(event) => Some(event.sequence),
            StreamItem::Snapshot { .. } => None,
        })
        .collect();
    assert_eq!(sequences, vec![1, 2, 3, 4]);
    tokio::time::timeout(ITEM_TIMEOUT, server)
        .await
        .expect("the server task must see the client reconnect for `end`")
        .unwrap();
}

#[tokio::test]
async fn pruned_cursor_resumes_from_a_snapshot() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), Some("9"));
        stream.write_all(SSE_HEADERS).await.unwrap();
        let run = run_summary(RunState::Running, 3);
        stream
            .write_all(&sse_frame(
                "snapshot",
                &snapshot_page(
                    run,
                    vec![
                        run_event(
                            1,
                            RunEventKind::UserMessage {
                                text: "first".into(),
                            },
                        ),
                        run_event(
                            2,
                            RunEventKind::AgentMessage {
                                text: "on it".into(),
                            },
                        ),
                        run_event(
                            3,
                            RunEventKind::UserMessage {
                                text: "again".into(),
                            },
                        ),
                    ],
                ),
                3,
            ))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    4,
                    RunEventKind::UserMessage {
                        text: "next".into(),
                    },
                ),
                4,
            ))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    5,
                    RunEventKind::StateChanged {
                        from: RunState::Running,
                        to: RunState::Failed,
                    },
                ),
                5,
            ))
            .await
            .unwrap();
        stream.write_all(&end_frame(5)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), Some(9));
    let StreamItem::Snapshot { run, events } = next_item(&mut stream).await else {
        panic!("a pruned cursor must recover through a snapshot");
    };
    assert_eq!(events.len(), 3);
    assert_eq!(run.last_event_sequence, 3);
    assert!(matches!(
        next_item(&mut stream).await,
        StreamItem::Event(event) if event.sequence == 4
    ));
    next_item(&mut stream).await;
    assert_stream_ends(&mut stream).await;
    server.await.unwrap();
}

#[tokio::test]
async fn missing_middle_reconnects_from_the_last_contiguous_event() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        for (sequence, text) in [(1, "first"), (2, "on it")] {
            stream
                .write_all(&sse_frame(
                    "run-event",
                    &run_event_value(sequence, RunEventKind::UserMessage { text: text.into() }),
                    sequence,
                ))
                .await
                .unwrap();
        }
        // Event 3 is missing: a forward gap must never be discarded and skipped.
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    4,
                    RunEventKind::UserMessage {
                        text: "skipped".into(),
                    },
                ),
                4,
            ))
            .await
            .unwrap();
        stream.write_all(b": keepalive\n\n").await.unwrap();
        await_client_close(&mut stream).await;

        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), Some("2"));
        stream.write_all(SSE_HEADERS).await.unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    3,
                    RunEventKind::UserMessage {
                        text: "again".into(),
                    },
                ),
                3,
            ))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    4,
                    RunEventKind::StateChanged {
                        from: RunState::Running,
                        to: RunState::Stopped,
                    },
                ),
                4,
            ))
            .await
            .unwrap();
        stream.write_all(&end_frame(4)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    let mut delivered = Vec::new();
    while let Some(item) = tokio::time::timeout(ITEM_TIMEOUT, stream.next())
        .await
        .expect("timed out waiting for a stream item")
    {
        delivered.push(item.unwrap());
    }
    let sequences: Vec<u64> = delivered
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(event) => Some(event.sequence),
            StreamItem::Snapshot { .. } => None,
        })
        .collect();
    assert_eq!(sequences, vec![1, 2, 3, 4]);
    server.await.unwrap();
}

#[tokio::test]
async fn missing_prefix_without_a_snapshot_is_never_accepted() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        // Events 1 and 2 are missing: a stream that starts mid-history without a snapshot
        // must not be accepted.
        for (sequence, text) in [(3, "late"), (4, "later")] {
            stream
                .write_all(&sse_frame(
                    "run-event",
                    &run_event_value(sequence, RunEventKind::UserMessage { text: text.into() }),
                    sequence,
                ))
                .await
                .unwrap();
        }
        stream.write_all(b": keepalive\n\n").await.unwrap();
        await_client_close(&mut stream).await;

        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), None);
        stream.write_all(SSE_HEADERS).await.unwrap();
        let run = run_summary(RunState::Stopped, 4);
        stream
            .write_all(&sse_frame(
                "snapshot",
                &snapshot_page(
                    run,
                    (1..=4)
                        .map(|sequence| {
                            run_event(
                                sequence,
                                RunEventKind::UserMessage {
                                    text: format!("event {sequence}"),
                                },
                            )
                        })
                        .collect(),
                ),
                4,
            ))
            .await
            .unwrap();
        stream.write_all(&end_frame(4)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    let StreamItem::Snapshot { run, events } = next_item(&mut stream).await else {
        panic!("a stream without a snapshot must start at sequence 1, not mid-history");
    };
    assert_eq!(events.len(), 4);
    assert_eq!(run.state, RunState::Stopped);
    assert_stream_ends(&mut stream).await;
    server.await.unwrap();
}

#[tokio::test]
async fn end_ahead_of_the_delivered_events_is_a_gap() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        for (sequence, text) in [(1, "first"), (2, "on it")] {
            stream
                .write_all(&sse_frame(
                    "run-event",
                    &run_event_value(sequence, RunEventKind::UserMessage { text: text.into() }),
                    sequence,
                ))
                .await
                .unwrap();
        }
        // The flushed tail stops short of N: `end` ahead of the delivered events must
        // reconnect, never jump the cursor.
        stream.write_all(&end_frame(5)).await.unwrap();
        await_client_close(&mut stream).await;

        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), Some("2"));
        stream.write_all(SSE_HEADERS).await.unwrap();
        for (sequence, text) in [(3, "again"), (4, "next")] {
            stream
                .write_all(&sse_frame(
                    "run-event",
                    &run_event_value(sequence, RunEventKind::UserMessage { text: text.into() }),
                    sequence,
                ))
                .await
                .unwrap();
        }
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    5,
                    RunEventKind::StateChanged {
                        from: RunState::Running,
                        to: RunState::Stopped,
                    },
                ),
                5,
            ))
            .await
            .unwrap();
        stream.write_all(&end_frame(5)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    let mut delivered = Vec::new();
    while let Some(item) = tokio::time::timeout(ITEM_TIMEOUT, stream.next())
        .await
        .expect("timed out waiting for a stream item")
    {
        delivered.push(item.unwrap());
    }
    let sequences: Vec<u64> = delivered
        .iter()
        .filter_map(|item| match item {
            StreamItem::Event(event) => Some(event.sequence),
            StreamItem::Snapshot { .. } => None,
        })
        .collect();
    assert_eq!(sequences, vec![1, 2, 3, 4, 5]);
    server.await.unwrap();
}

#[tokio::test]
async fn resume_at_the_tip_of_a_terminal_run_finishes_on_end() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (release, held_open) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert_eq!(request_header(&head, "last-event-id"), Some("4"));
        stream.write_all(SSE_HEADERS).await.unwrap();
        stream.write_all(&end_frame(4)).await.unwrap();
        let _ = held_open.await;
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), Some(4));
    assert_stream_ends(&mut stream).await;
    drop(release);
    server.await.unwrap();
}

#[tokio::test]
async fn snapshot_frame_is_the_tagged_shared_variant_with_an_id() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let head = read_request_head(&mut stream).await;
        assert!(request_header(&head, "last-event-id").is_none());
        stream.write_all(SSE_HEADERS).await.unwrap();
        // The fixed server serializes the shared EventsPage variant and sets the SSE id to
        // the run's last event sequence.
        let payload = snapshot_page(
            run_summary(RunState::Running, 2),
            vec![
                run_event(
                    1,
                    RunEventKind::UserMessage {
                        text: "first".into(),
                    },
                ),
                run_event(
                    2,
                    RunEventKind::AgentMessage {
                        text: "on it".into(),
                    },
                ),
            ],
        );
        assert_eq!(payload["type"], json!("snapshot"));
        stream
            .write_all(&sse_frame("snapshot", &payload, 2))
            .await
            .unwrap();
        stream
            .write_all(&sse_frame(
                "run-event",
                &run_event_value(
                    3,
                    RunEventKind::UserMessage {
                        text: "again".into(),
                    },
                ),
                3,
            ))
            .await
            .unwrap();
        stream.write_all(&end_frame(3)).await.unwrap();
    });

    let client = client_at_addr(addr);
    let mut stream = client.events(RunId(RUN_ID.into()), None);
    let StreamItem::Snapshot { run, events } = next_item(&mut stream).await else {
        panic!("the tagged snapshot must decode");
    };
    assert_eq!(run.last_event_sequence, 2);
    assert_eq!(events.len(), 2);
    assert!(matches!(
        next_item(&mut stream).await,
        StreamItem::Event(event) if event.sequence == 3
    ));
    assert_stream_ends(&mut stream).await;
    server.await.unwrap();
}
