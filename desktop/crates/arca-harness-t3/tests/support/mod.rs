//! An in-process fake T3 Orchestrator V2 WebSocket server for the adapter
#![allow(dead_code)] // shared by every integration test crate, used unevenly
//! tests. Frames follow the pinned Effect RPC JSON codec; every payload is
//! synthetic. Connections are handed to the test in accept order so a
//! reconnect can be observed as a second `FakeConnection`.

use std::sync::Arc;
use std::time::Duration;

use std::collections::HashMap;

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
use tokio_tungstenite::tungstenite::http::StatusCode;

/// The thread and run ids of the one synthetic run most tests drive.
pub const SYNTHETIC_THREAD: &str = "thread-synthetic-1";
pub const SYNTHETIC_RUN: &str = "run-synthetic-1";
/// The worktree path the synthetic launch projection pins.
pub const SYNTHETIC_WORKTREE: &str = "/repos/demo/.worktrees/run-1";

/// One accepted WebSocket connection. `abort` kills the socket the way a
/// crashed T3 process would: without an orderly close handshake.
pub struct FakeConnection {
    incoming: Mutex<mpsc::Receiver<String>>,
    outgoing: mpsc::Sender<String>,
    control: mpsc::Sender<()>,
}

impl FakeConnection {
    /// Sends one JSON frame to the client.
    pub async fn send(&self, frame: Value) {
        let text = serde_json::to_string(&frame).expect("frame serializes");
        self.send_text(&text).await;
    }

    /// Sends raw text, for malformed frames.
    pub async fn send_text(&self, text: &str) {
        let _ = self.outgoing.send(text.to_owned()).await;
    }

    /// The next client `Request` envelope, skipping Ack, Interrupt and
    /// heartbeat frames. Panics when the client connection dies first.
    pub async fn next_request(&self) -> Value {
        let mut incoming = self.incoming.lock().await;
        loop {
            let text = incoming
                .recv()
                .await
                .expect("client connection stayed open");
            let value: Value = serde_json::from_str(&text).expect("client sends JSON");
            if value.get("_tag").and_then(Value::as_str) == Some("Request") {
                return value;
            }
        }
    }

    /// The next client `Request` envelope with a timeout, for asserting that
    /// nothing arrives.
    pub async fn next_request_within(&self, limit: Duration) -> Option<Value> {
        tokio::time::timeout(limit, self.next_request()).await.ok()
    }

    pub async fn send_exit(&self, request_id: &str, value: Value) {
        self.send(exit_success(request_id, value)).await;
    }

    /// Completes a request with a server-side rejection (an Exit::Failure),
    /// which is a refused RPC, not a transport failure.
    pub async fn send_failed(&self, request_id: &str, message: &str) {
        let frame = serde_json::json!({
            "_tag": "Exit",
            "requestId": request_id,
            "exit": {
                "_tag": "Failure",
                "cause": [
                    {
                        "_tag": "Fail",
                        "error": {"_tag": "Rejected", "message": message}
                    }
                ]
            }
        });
        self.send(frame).await;
    }

    pub async fn send_chunk(&self, request_id: &str, values: Vec<Value>) {
        self.send(chunk(request_id, values)).await;
    }

    /// Tears the connection down without a close handshake.
    pub async fn abort(&self) {
        let _ = self.control.send(()).await;
    }
}

/// Starts the fake server. Every accepted connection becomes one
/// `FakeConnection`, taken in accept order. The handshake callback returns
/// the tungstenite `Response` by value, which clippy sizes as a large error.
#[allow(clippy::result_large_err)]
pub async fn start_fake_server() -> FakeT3Server {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let (connections_tx, connections_rx) = mpsc::channel::<FakeConnection>(8);
    let connections_tx = Arc::new(connections_tx);
    #[allow(clippy::result_large_err)]
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (incoming_tx, incoming_rx) = mpsc::channel::<String>(64);
            let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<String>(64);
            let (control_tx, mut control_rx) = mpsc::channel::<()>(4);
            let queued_tx = Arc::clone(&connections_tx);
            tokio::spawn(async move {
                let Ok(websocket) =
                    accept_hdr_async(socket, move |_request: &Request, response: Response| {
                        Ok::<Response, ErrorResponse>(response) as Result<Response, ErrorResponse>
                    })
                    .await
                else {
                    return;
                };
                let (mut sink, mut source) = websocket.split();
                let connection = FakeConnection {
                    incoming: Mutex::new(incoming_rx),
                    outgoing: outgoing_tx,
                    control: control_tx,
                };
                if queued_tx.send(connection).await.is_err() {
                    return;
                }
                loop {
                    tokio::select! {
                        outgoing = outgoing_rx.recv() => match outgoing {
                            Some(text) => {
                                if sink.send(Message::Text(text.into())).await.is_err() {
                                    return;
                                }
                            }
                            None => return,
                        },
                        _control = control_rx.recv() => return,
                        incoming = source.next() => match incoming {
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
        }
    });
    FakeT3Server {
        url: format!("ws://{address}"),
        connections: Mutex::new(connections_rx),
    }
}

pub struct FakeT3Server {
    pub url: String,
    connections: Mutex<mpsc::Receiver<FakeConnection>>,
}

impl FakeT3Server {
    /// The next accepted connection. The adapter reconnects with a new
    /// client after a transport failure; tests take connections in order.
    pub async fn next_connection(&self) -> FakeConnection {
        self.connections
            .lock()
            .await
            .recv()
            .await
            .expect("fake server accepts connections")
    }
}

/// The terminal `Exit` `Success` of a unary RPC with `value` as payload.
pub fn exit_success(request_id: &str, value: Value) -> Value {
    serde_json::json!({
        "_tag": "Exit",
        "requestId": request_id,
        "exit": {"_tag": "Success", "value": value}
    })
}

pub fn chunk(request_id: &str, values: Vec<Value>) -> Value {
    serde_json::json!({"_tag": "Chunk", "requestId": request_id, "values": values})
}

/// The `synchronized` marker the server appends to a replay when the
/// subscription requested a completion marker.
pub fn synchronized(request_id: &str) -> Value {
    chunk(
        request_id,
        vec![serde_json::json!({"kind": "synchronized"})],
    )
}

/// The `synchronized` marker as one stream ITEM value, to place inside a
/// `Chunk` the test builds itself.
pub fn synchronized_item() -> Value {
    serde_json::json!({"kind": "synchronized"})
}

/// The `OrchestrationV2ThreadLaunchResult` of a synthetic launch.
pub fn launch_result(thread_id: &str) -> Value {
    serde_json::json!({
        "threadId": thread_id,
        "projection": {
            "thread": {"id": thread_id, "projectId": "t3-project-1", "worktreePath": SYNTHETIC_WORKTREE},
            "runs": []
        },
        "resumed": false,
        "sequence": 5
    })
}

/// The pinned intake run's `userMessageId`: the launch message id the
/// adapter derives from the intake dispatch command id of the run keyed by
/// `key`.
pub fn intake_user_message_id(key: &str) -> String {
    format!(
        "{}-message",
        arca_harness::orchestrator::command_id("dispatch", &["user-a", key])
    )
}

/// An `event` stream item with the synthetic thread and run in the header,
/// as the pinned `OrchestrationV2EventBase` defines it.
pub fn stream_event(sequence: u64, event_type: &str, payload: Value) -> Value {
    stream_event_on(
        sequence,
        SYNTHETIC_THREAD,
        SYNTHETIC_RUN,
        event_type,
        payload,
    )
}

pub fn stream_event_on(
    sequence: u64,
    thread_id: &str,
    run_id: &str,
    event_type: &str,
    payload: Value,
) -> Value {
    serde_json::json!({
        "kind": "event",
        "sequence": sequence,
        "event": {
            "id": format!("evt-{sequence}"),
            "threadId": thread_id,
            "runId": run_id,
            "occurredAt": "2026-11-27T09:00:00.000Z",
            "type": event_type,
            "payload": payload
        }
    })
}

/// A pending `runtime-request.updated` payload with the detail fields the
/// approval policy reads.
pub fn runtime_request_event(
    sequence: u64,
    request_id: &str,
    kind: &str,
    command: Option<&str>,
    paths: &[&str],
) -> Value {
    let mut payload = serde_json::json!({
        "id": request_id,
        "kind": kind,
        "status": "pending",
        "responseCapability": {"type": "live", "providerSessionId": "session-1"}
    });
    if let Some(command) = command {
        payload["command"] = Value::String(command.to_owned());
    }
    if !paths.is_empty() {
        payload["paths"] = serde_json::Value::Array(
            paths
                .iter()
                .map(|path| Value::String((*path).to_owned()))
                .collect(),
        );
    }
    stream_event(sequence, "runtime-request.updated", payload)
}

/// A raw `runtime-request.updated` frame built from an explicit payload, for
/// pinned-shape requests that carry no detail fields.
pub fn runtime_request_payload(sequence: u64, payload: Value) -> Value {
    stream_event(sequence, "runtime-request.updated", payload)
}

/// A `snapshot` stream item with an explicit projection.
pub fn snapshot_frame(sequence: u64, projection: Value) -> Value {
    serde_json::json!({
        "kind": "snapshot",
        "snapshotSequence": sequence,
        "projection": projection
    })
}

/// A server that upgrades the first connection and immediately closes every
/// later one, the way an expired-ticket endpoint refuses reconnections.
/// A server that upgrades the first connection and immediately closes every
/// later connection, the way an expired-ticket endpoint refuses reconnections.
#[allow(clippy::result_large_err)]
pub async fn start_ticketless_server() -> FakeT3Server {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let (connections_tx, connections_rx) = mpsc::channel::<FakeConnection>(8);
    let connections_tx = Arc::new(connections_tx);
    let first_connection = Arc::new(std::sync::atomic::AtomicBool::new(true));
    #[allow(clippy::result_large_err)]
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let authenticated = first_connection.swap(false, std::sync::atomic::Ordering::SeqCst);
            if authenticated {
                let queued_tx = Arc::clone(&connections_tx);
                tokio::spawn(async move {
                    let (incoming_tx, incoming_rx) = mpsc::channel::<String>(64);
                    let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<String>(64);
                    let (control_tx, mut control_rx) = mpsc::channel::<()>(4);
                    let upgraded =
                        accept_hdr_async(socket, move |_request: &Request, response: Response| {
                            Ok::<Response, ErrorResponse>(response)
                        })
                        .await;
                    let Ok(websocket) = upgraded else {
                        return;
                    };
                    let (mut sink, mut source) = websocket.split();
                    let connection = FakeConnection {
                        incoming: Mutex::new(incoming_rx),
                        outgoing: outgoing_tx,
                        control: control_tx,
                    };
                    if queued_tx.send(connection).await.is_err() {
                        return;
                    }
                    loop {
                        tokio::select! {
                            outgoing = outgoing_rx.recv() => match outgoing {
                                Some(text) => {
                                    if sink.send(Message::Text(text.into())).await.is_err() {
                                        return;
                                    }
                                }
                                None => return,
                            },
                            _control = control_rx.recv() => return,
                            incoming = source.next() => match incoming {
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
            } else {
                // Refuse the upgrade the way an expired ticket is refused:
                // an HTTP 401 response, then no socket.
                let _ = accept_hdr_async(
                    socket,
                    move |request: &Request,
                          _response: Response|
                          -> Result<
                        Response,
                        tokio_tungstenite::tungstenite::http::Response<Option<String>>,
                    > {
                        let _ = request;
                        let mut refused = tokio_tungstenite::tungstenite::http::Response::new(None);
                        *refused.status_mut() = StatusCode::UNAUTHORIZED;
                        Err(refused)
                    },
                )
                .await;
            }
        }
    });
    FakeT3Server {
        url: format!("ws://{address}"),
        connections: Mutex::new(connections_rx),
    }
}

/// Tracks stop command executions the way T3's receipt store does: a
/// repeated command id replays its stored receipt WITHOUT a second
/// execution.
#[derive(Default)]
pub struct StopReceipts {
    inner: Arc<Mutex<HashMap<String, u64>>>,
    executed: Arc<Mutex<Vec<String>>>,
}

impl StopReceipts {
    /// Answers one stop command. Returns the targeted run id, the receipt
    /// sequence and whether the command executed (false for a replayed
    /// receipt).
    pub async fn answer(
        &self,
        connection: &FakeConnection,
        request: &Value,
    ) -> (String, u64, bool) {
        let command_id = request["payload"]["commandId"]
            .as_str()
            .expect("stop command id")
            .to_owned();
        let run_id = request["payload"]["runId"]
            .as_str()
            .expect("run id")
            .to_owned();
        let request_id = request["id"].as_str().expect("request id").to_owned();
        let mut executed = self.executed.lock().await;
        if let Some(sequence) = self.inner.lock().await.get(&command_id) {
            let sequence = *sequence;
            connection
                .send_exit(&request_id, serde_json::json!({"sequence": sequence}))
                .await;
            return (run_id, sequence, false);
        }
        let sequence = 100 + executed.len() as u64;
        self.inner.lock().await.insert(command_id.clone(), sequence);
        executed.push(run_id.clone());
        connection
            .send_exit(&request_id, serde_json::json!({"sequence": sequence}))
            .await;
        (run_id, sequence, true)
    }

    /// The run ids of stop commands that actually executed, in order.
    pub async fn executed_runs(&self) -> Vec<String> {
        self.executed.lock().await.clone()
    }

    /// The command ids of stop commands that actually executed, in order.
    pub async fn executed_command_ids(&self) -> Vec<String> {
        self.inner.lock().await.keys().cloned().collect()
    }
}

/// A server that drops every connection mid-handshake without an HTTP
/// status, the shape of a transport failure rather than an auth refusal.
pub async fn start_handshake_drop_server() -> FakeT3Server {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let authenticated = Arc::new(std::sync::atomic::AtomicBool::new(true));
    #[allow(clippy::result_large_err)]
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let authenticated = Arc::clone(&authenticated);
            tokio::spawn(async move {
                if authenticated.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    let (connections_tx, _) = mpsc::channel::<FakeConnection>(1);
                    let _ = connections_tx;
                    let _ =
                        accept_hdr_async(socket, move |_request: &Request, response: Response| {
                            Ok::<Response, ErrorResponse>(response)
                        })
                        .await;
                    // The first upgrade succeeds but no frames follow: the
                    // session then dies like a stale ticket's socket.
                    return;
                }
                // Later handshakes fail mid-handshake WITHOUT an HTTP
                // status: a transport failure, not an auth refusal.
                drop(socket);
            });
        }
    });
    FakeT3Server {
        url: format!("ws://{address}"),
        connections: Mutex::new(mpsc::channel(1).1),
    }
}

/// A server that upgrades the first connection and refuses every later
/// upgrade with one explicit HTTP status, the way the pinned server rejects
/// a socket before accepting it. The status lets tests pin the typed
/// classification of an upgrade refusal (401/403 auth, others transient).
#[allow(clippy::result_large_err)]
pub async fn start_status_refusal_server(
    status: tokio_tungstenite::tungstenite::http::StatusCode,
) -> FakeT3Server {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let (connections_tx, connections_rx) = mpsc::channel::<FakeConnection>(8);
    let connections_tx = Arc::new(connections_tx);
    let first_connection = Arc::new(std::sync::atomic::AtomicBool::new(true));
    #[allow(clippy::result_large_err)]
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let authenticated = first_connection.swap(false, std::sync::atomic::Ordering::SeqCst);
            if authenticated {
                let queued_tx = Arc::clone(&connections_tx);
                tokio::spawn(async move {
                    let (incoming_tx, incoming_rx) = mpsc::channel::<String>(64);
                    let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<String>(64);
                    let (control_tx, mut control_rx) = mpsc::channel::<()>(4);
                    let upgraded =
                        accept_hdr_async(socket, move |_request: &Request, response: Response| {
                            Ok::<Response, ErrorResponse>(response)
                        })
                        .await;
                    let Ok(websocket) = upgraded else {
                        return;
                    };
                    let (mut sink, mut source) = websocket.split();
                    let connection = FakeConnection {
                        incoming: Mutex::new(incoming_rx),
                        outgoing: outgoing_tx,
                        control: control_tx,
                    };
                    if queued_tx.send(connection).await.is_err() {
                        return;
                    }
                    loop {
                        tokio::select! {
                            outgoing = outgoing_rx.recv() => match outgoing {
                                Some(text) => {
                                    if sink.send(Message::Text(text.into())).await.is_err() {
                                        return;
                                    }
                                }
                                None => return,
                            },
                            _control = control_rx.recv() => return,
                            incoming = source.next() => match incoming {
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
            } else {
                let _ = accept_hdr_async(
                    socket,
                    move |request: &Request,
                          _response: Response|
                          -> Result<
                        Response,
                        tokio_tungstenite::tungstenite::http::Response<Option<String>>,
                    > {
                        let _ = request;
                        let mut refused = tokio_tungstenite::tungstenite::http::Response::new(None);
                        *refused.status_mut() = status;
                        Err(refused)
                    },
                )
                .await;
            }
        }
    });
    FakeT3Server {
        url: format!("ws://{address}"),
        connections: Mutex::new(connections_rx),
    }
}
