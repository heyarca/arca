use std::path::PathBuf;
use std::sync::Arc;

use futures_util::SinkExt;
use futures_util::StreamExt;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::ErrorResponse;
use tokio_tungstenite::tungstenite::handshake::server::Request;
use tokio_tungstenite::tungstenite::handshake::server::Response;

use arca_t3::Actor;
use arca_t3::ApprovalDecision;
use arca_t3::CommandId;
use arca_t3::CreationSource;
use arca_t3::DispatchCommand;
use arca_t3::DispatchMode;
use arca_t3::MessageDispatch;
use arca_t3::MessageId;
use arca_t3::ProviderInstanceId;
use arca_t3::RuntimeRequestRespond;
use arca_t3::T3Auth;
use arca_t3::T3Client;
use arca_t3::T3Error;
use arca_t3::ThreadId;

fn fixture(name: &str) -> String {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("../../fixtures/harness/t3");
    path.push(name);
    std::fs::read_to_string(path).expect("fixture exists")
}

fn fixture_value(name: &str) -> Value {
    serde_json::from_str(&fixture(name)).expect("fixture is valid JSON")
}

/// Captures the WebSocket upgrade request so tests can assert the path, the
/// protocol query parameter and the authorization header.
#[derive(Clone, Default)]
struct CapturedUpgrade {
    path_and_query: Arc<std::sync::Mutex<Option<String>>>,
    authorization: Arc<std::sync::Mutex<Option<String>>>,
}

#[allow(clippy::result_large_err)]
async fn start_fake_server() -> (FakeT3Server, CapturedUpgrade) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let captured = CapturedUpgrade::default();
    let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<String>(64);
    let (incoming_tx, incoming_rx) = mpsc::channel::<String>(64);
    let captured_task = captured.clone();
    tokio::spawn(async move {
        let (socket, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(_) => return,
        };
        let capture = captured_task.clone();
        let mut websocket =
            match accept_hdr_async(socket, move |request: &Request, response: Response| {
                let path = request
                    .uri()
                    .path_and_query()
                    .map(|value| value.as_str().to_string());
                if let Some(path) = path {
                    *capture.path_and_query.lock().expect("capture lock") = Some(path);
                }
                if let Some(value) = request.headers().get("authorization") {
                    *capture.authorization.lock().expect("capture lock") =
                        Some(value.to_str().unwrap_or_default().to_string());
                }
                Ok::<Response, ErrorResponse>(response)
            })
            .await
            {
                Ok(websocket) => websocket,
                Err(_) => return,
            };
        loop {
            tokio::select! {
                outgoing = outgoing_rx.recv() => match outgoing {
                    Some(text) => {
                        if websocket.send(Message::Text(text.into())).await.is_err() {
                            return;
                        }
                    }
                    None => return,
                },
                incoming = websocket.next() => match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if incoming_tx.send(text.to_string()).await.is_err() {
                            return;
                        }
                    }
                    Some(Ok(_)) => continue,
                    _ => return,
                },
            }
        }
    });
    (
        FakeT3Server {
            url: format!("ws://{addr}"),
            incoming: Mutex::new(incoming_rx),
            outgoing: outgoing_tx,
        },
        captured,
    )
}

struct FakeT3Server {
    url: String,
    incoming: Mutex<mpsc::Receiver<String>>,
    outgoing: mpsc::Sender<String>,
}

impl FakeT3Server {
    async fn connect(&self) -> T3Client {
        T3Client::connect(
            self.url.parse().expect("url"),
            T3Auth::Bearer("synthetic-token".to_string()),
        )
        .await
        .expect("connect")
    }

    /// Sends a fixture frame with its `requestId` rewritten to `request_id`.
    async fn send_frame(&self, fixture_name: &str, request_id: Option<&str>) {
        let mut frame = fixture_value(fixture_name);
        if let Some(request_id) = request_id {
            frame["requestId"] = Value::String(request_id.to_string());
        }
        self.outgoing
            .send(serde_json::to_string(&frame).expect("frame serializes"))
            .await
            .expect("fake server is running");
    }

    async fn send_raw_text(&self, text: &str) {
        self.outgoing
            .send(text.to_string())
            .await
            .expect("fake server is running");
    }

    async fn next_frame(&self) -> Value {
        let mut incoming = self.incoming.lock().await;
        let text = incoming
            .recv()
            .await
            .expect("client connection stayed open");
        serde_json::from_str(&text).expect("client sends JSON")
    }

    /// Returns the next received `Request` envelope, skipping control frames.
    async fn next_request(&self) -> Value {
        loop {
            let value = self.next_frame().await;
            if value["_tag"] == "Request" {
                return value;
            }
        }
    }
}

fn synthetic_dispatch() -> DispatchCommand {
    DispatchCommand::MessageDispatch(MessageDispatch {
        command_id: CommandId::new("cmd-synthetic-1"),
        thread_id: ThreadId::new("thread-synthetic-1"),
        message_id: MessageId::new("msg-synthetic-1"),
        text: "Summarise the failing test output.".to_string(),
        attachments: Vec::new(),
        dispatch_mode: DispatchMode::QueueAfterActive,
        created_by: Actor::User,
        creation_source: CreationSource::Web,
    })
}

#[tokio::test]
async fn dispatch_returns_its_receipt_and_sends_the_contract_envelope() {
    let (server, captured) = start_fake_server().await;
    let client = server.connect().await;
    let dispatch = tokio::spawn({
        let client = client.clone();
        async move { client.dispatch_command(synthetic_dispatch()).await }
    });

    let request = server.next_request().await;
    assert_eq!(request["id"], "1");
    assert_eq!(request["tag"], "orchestration.dispatchCommand");
    assert_eq!(request["headers"], serde_json::json!([]));
    assert_eq!(
        request["payload"],
        fixture_value("request-dispatch.json")["payload"]
    );

    server
        .send_frame("exit-dispatch-receipt.json", Some("1"))
        .await;
    let receipt = dispatch
        .await
        .expect("task joins")
        .expect("dispatch succeeds");
    assert_eq!(receipt.sequence, 42);

    let authorization = captured.authorization.lock().expect("capture lock").clone();
    assert_eq!(authorization.as_deref(), Some("Bearer synthetic-token"));
    let path = captured
        .path_and_query
        .lock()
        .expect("capture lock")
        .clone()
        .expect("upgrade captured");
    assert!(path.starts_with("/ws"), "path was {path}");
    assert!(path.contains("orchestrationProtocol=2"), "path was {path}");
    assert!(
        !path.contains("wsTicket"),
        "bearer auth must not add a ticket: {path}"
    );
}

#[tokio::test]
async fn subscribe_with_a_cursor_replays_only_later_events() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), Some(10), false)
        .await
        .expect("subscribe");

    let request = server.next_request().await;
    assert_eq!(request["id"], "1");
    assert_eq!(request["tag"], "orchestration.subscribeThread");
    assert_eq!(request["payload"]["threadId"], "thread-synthetic-1");
    assert_eq!(request["payload"]["afterSequence"], 10);
    assert!(
        request["payload"].get("requestCompletionMarker").is_none(),
        "marker was not requested: {}",
        request["payload"]
    );

    server
        .send_frame("chunk-replay-events.json", Some("1"))
        .await;
    server.send_frame("frame-pong.json", None).await;
    server.send_frame("exit-stream-end.json", Some("1")).await;

    let first = stream
        .next()
        .await
        .expect("first replay item")
        .expect("item decodes");
    let second = stream
        .next()
        .await
        .expect("second replay item")
        .expect("item decodes");
    assert_eq!(first.cursor(), Some(12));
    assert_eq!(second.cursor(), Some(13));
    assert_eq!(stream.last_sequence(), Some(13));
    assert!(stream.next().await.is_none(), "stream ends after exit");
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn invalid_cursor_falls_back_to_snapshot_then_events_after_snapshot_sequence() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), Some(1_000), false)
        .await
        .expect("subscribe");
    let request = server.next_request().await;
    assert_eq!(request["payload"]["afterSequence"], 1_000);

    server.send_frame("chunk-snapshot.json", Some("1")).await;
    server.send_frame("chunk-live-events.json", Some("1")).await;
    server.send_frame("exit-stream-end.json", Some("1")).await;

    let snapshot = stream
        .next()
        .await
        .expect("snapshot")
        .expect("snapshot decodes");
    assert_eq!(snapshot.cursor(), Some(90));
    assert!(matches!(snapshot, arca_t3::ThreadItem::Snapshot { .. }));
    let event_a = stream
        .next()
        .await
        .expect("event a")
        .expect("event a decodes");
    let event_b = stream
        .next()
        .await
        .expect("event b")
        .expect("event b decodes");
    assert_eq!(event_a.cursor(), Some(91));
    assert_eq!(event_b.cursor(), Some(92));
    assert_eq!(stream.last_sequence(), Some(92));
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn oversize_replay_answers_snapshot_instead_of_events() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    // A cursor with a valid but oversized replay; the pinned server answers
    // with a snapshot (ThreadStream.ts caps: 128 events, 1 MiB raw or encoded).
    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), Some(3), false)
        .await
        .expect("subscribe");
    let request = server.next_request().await;
    assert_eq!(request["payload"]["afterSequence"], 3);

    server.send_frame("chunk-snapshot.json", Some("1")).await;
    server.send_frame("exit-stream-end.json", Some("1")).await;

    let item = stream
        .next()
        .await
        .expect("snapshot")
        .expect("snapshot decodes");
    assert!(matches!(
        item,
        arca_t3::ThreadItem::Snapshot {
            snapshot_sequence: 90,
            ..
        }
    ));
    assert_eq!(stream.last_sequence(), Some(90));
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn synchronized_arrives_only_when_requested() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;

    let mut plain = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await
        .expect("subscribe");
    let plain_request = server.next_request().await;
    assert!(
        plain_request["payload"]
            .get("requestCompletionMarker")
            .is_none()
    );
    server.send_frame("chunk-snapshot.json", Some("1")).await;
    server.send_frame("exit-stream-end.json", Some("1")).await;
    assert!(matches!(
        plain.next().await.expect("snapshot").expect("decodes"),
        arca_t3::ThreadItem::Snapshot { .. }
    ));
    assert!(plain.next().await.is_none());

    let mut marked = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, true)
        .await
        .expect("subscribe");
    let marked_request = server.next_request().await;
    assert_eq!(marked_request["id"], "2");
    assert_eq!(marked_request["payload"]["requestCompletionMarker"], true);
    assert!(
        marked_request["payload"].get("afterSequence").is_none(),
        "no cursor means no afterSequence key: {}",
        marked_request["payload"]
    );
    server
        .send_frame("chunk-synchronized.json", Some("2"))
        .await;
    server.send_frame("exit-stream-end.json", Some("2")).await;
    let item = marked.next().await.expect("marker item").expect("decodes");
    assert_eq!(item, arca_t3::ThreadItem::Synchronized);
    assert!(marked.next().await.is_none());
}

#[tokio::test]
async fn reconnect_resumes_with_the_exclusive_cursor_and_no_duplicates() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let first = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, true)
        .await
        .expect("subscribe");
    let first_request = server.next_request().await;
    assert_eq!(first_request["id"], "1");
    assert!(first_request["payload"].get("afterSequence").is_none());

    server.send_frame("chunk-snapshot.json", Some("1")).await;
    server.send_frame("chunk-live-events.json", Some("1")).await;
    let mut first = first;
    let snapshot = first.next().await.expect("snapshot").expect("decodes");
    assert_eq!(snapshot.cursor(), Some(90));
    let _ = first.next().await.expect("event 91").expect("decodes");
    let _ = first.next().await.expect("event 92").expect("decodes");
    assert_eq!(first.last_sequence(), Some(92));

    let mut resumed = client.reconnect(&first).await.expect("reconnect");
    let resumed_request = server.next_request().await;
    assert_eq!(resumed_request["id"], "2");
    assert_eq!(resumed_request["payload"]["threadId"], "thread-synthetic-1");
    assert_eq!(resumed_request["payload"]["afterSequence"], 92);
    assert_eq!(resumed_request["payload"]["requestCompletionMarker"], true);

    server
        .send_frame("chunk-resume-after-7.json", Some("2"))
        .await;
    server.send_frame("exit-stream-end.json", Some("2")).await;
    let mut seen = Vec::new();
    while let Some(item) = resumed.next().await {
        seen.push(item.expect("resumed item decodes").cursor());
    }
    assert_eq!(
        seen,
        vec![Some(8)],
        "the cursor is exclusive, so sequence 92 must not repeat"
    );
    assert_eq!(resumed.last_sequence(), Some(8));
}

#[tokio::test]
async fn dropping_a_stream_interrupts_its_subscription() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await
        .expect("subscribe");
    let request = server.next_request().await;
    let request_id = request["id"]
        .as_str()
        .expect("string request id")
        .to_string();
    drop(stream);

    let mut incoming = server.incoming.lock().await;
    let mut saw_interrupt = false;
    while let Some(text) = incoming.recv().await {
        let value: Value = serde_json::from_str(&text).expect("client sends JSON");
        if value["_tag"] == "Interrupt" && value["requestId"] == Value::String(request_id.clone()) {
            saw_interrupt = true;
            break;
        }
    }
    assert!(saw_interrupt, "the stream must send an Interrupt on drop");
}

#[tokio::test]
async fn late_chunk_for_dropped_subscription_does_not_fail_other_requests() {
    tokio::time::timeout(std::time::Duration::from_secs(5), late_chunk_scenario())
        .await
        .expect("late chunk scenario did not finish");
}

async fn late_chunk_scenario() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let dropped = client
        .subscribe_thread(ThreadId::new("thread-dropped"), None, true)
        .await
        .expect("subscribe");
    let dropped_request = server.next_request().await;
    let dropped_id = dropped_request["id"].as_str().expect("request id");
    let mut live = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), Some(7), false)
        .await
        .expect("subscribe");
    let live_request = server.next_request().await;
    let live_id = live_request["id"].as_str().expect("request id");
    let unary = tokio::spawn({
        let client = client.clone();
        async move { client.dispatch_command(synthetic_dispatch()).await }
    });
    let unary_request = server.next_request().await;
    let unary_id = unary_request["id"].as_str().expect("request id");

    drop(dropped);
    assert_eq!(
        server.next_frame().await,
        serde_json::json!({"_tag": "Interrupt", "requestId": dropped_id})
    );
    // Simulate a frame already in flight when the client interrupted the request.
    server
        .send_frame("chunk-synchronized.json", Some(dropped_id))
        .await;
    assert_eq!(
        server.next_frame().await,
        serde_json::json!({"_tag": "Ack", "requestId": dropped_id})
    );
    server
        .send_frame("exit-stream-end.json", Some(dropped_id))
        .await;
    server
        .send_frame("chunk-resume-after-7.json", Some(live_id))
        .await;
    server
        .send_frame("exit-stream-end.json", Some(live_id))
        .await;
    server
        .send_frame("exit-dispatch-receipt.json", Some(unary_id))
        .await;

    let item = live.next().await.expect("subscription event");
    let receipt = unary.await.expect("unary task joins");
    assert!(
        item.is_ok() && receipt.is_ok(),
        "unrelated subscription and unary must succeed: {item:?}; {receipt:?}"
    );
    assert_eq!(item.expect("event decodes").cursor(), Some(8));
    assert_eq!(receipt.expect("dispatch succeeds").sequence, 42);
    assert!(
        live.next().await.is_none(),
        "the live subscription received its exit"
    );
}

#[tokio::test]
async fn malformed_frame_yields_protocol_error_with_the_frame_tag() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await
        .expect("subscribe");
    let _ = server.next_request().await;
    let mut other = client
        .subscribe_thread(ThreadId::new("thread-other"), None, false)
        .await
        .expect("subscribe");
    let _ = server.next_request().await;
    let unary = tokio::spawn({
        let client = client.clone();
        async move { client.dispatch_command(synthetic_dispatch()).await }
    });
    let _ = server.next_request().await;

    server
        .send_frame("frame-malformed-missing-values.json", Some("1"))
        .await;
    let error = stream
        .next()
        .await
        .expect("protocol error surfaces")
        .expect_err("must fail");
    match &error {
        T3Error::Protocol { tag, .. } => assert_eq!(tag, "Chunk"),
        other => panic!("expected Protocol, got {other:?}"),
    }
    assert!(
        stream.next().await.is_none(),
        "the stream ends after the error"
    );

    assert_eq!(other.next().await, Some(Err(error.clone())));
    assert_eq!(unary.await.expect("unary task joins").unwrap_err(), error);

    // The pinned JSON parser fails the whole connection on an undecodable
    // frame, so the client reports the pending subscriptions as failed and
    // refuses new requests.
    let follow_up = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await;
    assert!(
        matches!(follow_up, Err(T3Error::Closed(_))),
        "got {follow_up:?}"
    );
}

#[tokio::test]
async fn unknown_frame_tag_is_protocol_error() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await
        .expect("subscribe");
    let _ = server.next_request().await;
    server
        .send_frame("frame-malformed-unknown-tag.json", None)
        .await;
    let error = stream
        .next()
        .await
        .expect("protocol error surfaces")
        .expect_err("must fail");
    match &error {
        T3Error::Protocol { tag, .. } => assert_eq!(tag, "TransportGadget"),
        other => panic!("expected Protocol, got {other:?}"),
    }
}

#[tokio::test]
async fn invalid_json_frame_is_protocol_error() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await
        .expect("subscribe");
    let _ = server.next_request().await;
    server
        .send_raw_text(&fixture("frame-malformed-json.txt"))
        .await;
    let error = stream
        .next()
        .await
        .expect("protocol error surfaces")
        .expect_err("must fail");
    match &error {
        T3Error::Protocol { tag, .. } => assert_eq!(tag, "json"),
        other => panic!("expected Protocol, got {other:?}"),
    }
}

#[tokio::test]
async fn server_error_envelope_is_rejected() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let dispatch = tokio::spawn({
        let client = client.clone();
        async move { client.dispatch_command(synthetic_dispatch()).await }
    });
    let _ = server.next_request().await;
    server
        .send_frame("exit-dispatch-error.json", Some("1"))
        .await;
    let error = dispatch
        .await
        .expect("task joins")
        .expect_err("dispatch must fail");
    match &error {
        T3Error::Rejected { summary, .. } => {
            assert_eq!(summary, "Synthetic dispatch failure.");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    let payload = error.first_error_payload().expect("error payload");
    assert_eq!(payload["_tag"], "OrchestrationV2DispatchCommandError");
    assert_eq!(payload["commandType"], "message.dispatch");

    let mut stream = client
        .subscribe_thread(ThreadId::new("thread-synthetic-1"), None, false)
        .await
        .expect("subscribe");
    let _ = server.next_request().await;
    server
        .send_frame("exit-authorization-error.json", Some("2"))
        .await;
    let error = stream
        .next()
        .await
        .expect("failure surfaces")
        .expect_err("must fail");
    match &error {
        T3Error::Rejected { summary, .. } => {
            assert_eq!(summary, "Synthetic missing scope.");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
}

#[tokio::test]
async fn launch_thread_returns_the_created_thread_and_projection() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let launch = tokio::spawn({
        let client = client.clone();
        async move {
            client
                .launch_thread(arca_t3::LaunchThreadInput {
                    command_id: CommandId::new("cmd-synthetic-launch"),
                    project_id: arca_t3::ProjectId::new("project-synthetic-1"),
                    title: "Synthetic launch".to_string(),
                    model_selection: arca_t3::ModelSelection {
                        instance_id: ProviderInstanceId::new("codex-default"),
                        model: "gpt-6.2".to_string(),
                        options: None,
                    },
                    runtime_mode: arca_t3::RuntimeMode::ApprovalRequired,
                    interaction_mode: arca_t3::ProviderInteractionMode::Default,
                    workspace_strategy: arca_t3::WorkspaceStrategy::Worktree {
                        base_ref: "abc1234".to_string(),
                        branch: Some("arca/synthetic".to_string()),
                        start_from_origin: None,
                    },
                    initial_message: Some(arca_t3::LaunchInitialMessage {
                        message_id: Some(MessageId::new("msg-synthetic-1")),
                        text: "Summarise the failing test output.".to_string(),
                        attachments: Vec::new(),
                    }),
                    thread_id: None,
                    creation_source: Some(CreationSource::Web),
                })
                .await
        }
    });

    let request = server.next_request().await;
    assert_eq!(request["tag"], "orchestration.launchThread");
    let payload = &request["payload"];
    assert_eq!(payload["commandId"], "cmd-synthetic-launch");
    assert_eq!(payload["workspaceStrategy"]["type"], "worktree");
    assert_eq!(payload["workspaceStrategy"]["baseRef"], "abc1234");
    assert_eq!(payload["workspaceStrategy"]["branch"], "arca/synthetic");
    assert_eq!(payload["initialMessage"]["messageId"], "msg-synthetic-1");
    assert_eq!(payload["creationSource"], "web");
    assert!(payload.get("threadId").is_none());
    assert!(payload.get("reuseExistingThread").is_none());

    server
        .send_frame("exit-launch-thread.json", Some("1"))
        .await;
    let result = launch.await.expect("task joins").expect("launch succeeds");
    assert_eq!(result.thread_id.as_str(), "thread-synthetic-2");
    assert!(!result.resumed);
    assert_eq!(result.sequence, Some(7));
    assert_eq!(result.projection["title"], "Synthetic launch");
}

#[tokio::test]
async fn approval_response_sends_the_contract_envelope() {
    let (server, _captured) = start_fake_server().await;
    let client = server.connect().await;
    let respond = tokio::spawn({
        let client = client.clone();
        async move {
            client
                .dispatch_command(DispatchCommand::RuntimeRequestRespond(
                    RuntimeRequestRespond {
                        command_id: CommandId::new("cmd-synthetic-approve"),
                        thread_id: ThreadId::new("thread-synthetic-1"),
                        request_id: arca_t3::RuntimeRequestId::new("req-synthetic-1"),
                        decision: Some(ApprovalDecision::Accept),
                        feedback: None,
                        answers: None,
                        attachments_by_question_id: None,
                    },
                ))
                .await
        }
    });
    let request = server.next_request().await;
    assert_eq!(request["payload"]["type"], "runtime-request.respond");
    assert_eq!(request["payload"]["requestId"], "req-synthetic-1");
    assert_eq!(request["payload"]["decision"], "accept");
    assert!(request["payload"].get("feedback").is_none());
    assert!(request["payload"].get("answers").is_none());

    server
        .send_frame("exit-dispatch-receipt.json", Some("1"))
        .await;
    let receipt = respond
        .await
        .expect("task joins")
        .expect("respond succeeds");
    assert_eq!(receipt.sequence, 42);
}

#[tokio::test]
async fn non_loopback_ws_url_is_refused_without_a_connection_attempt() {
    for refused in [
        "ws://10.0.0.1:9235",
        "ws://example.invalid:9235",
        "http://127.0.0.1:9235",
    ] {
        let error = T3Client::connect(
            refused.parse().expect("url"),
            T3Auth::Bearer("t".to_string()),
        )
        .await
        .expect_err("must refuse");
        assert!(
            matches!(error, T3Error::Connection(_)),
            "got {error:?} for {refused}"
        );
    }
}
