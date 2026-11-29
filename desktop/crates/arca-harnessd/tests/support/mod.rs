//! An in-process fake T3 Orchestrator V2 WebSocket server for the daemon
//! end-to-end test. Frame shapes follow the pinned Effect RPC JSON codec,
//! reusing the shapes of crates/arca-harness-t3/tests/support. Every payload
//! is synthetic.

use std::sync::Arc;
use std::time::Duration;

/// The bound of every test signal wait. A wedged scenario must fail the test with a
/// message naming the signal instead of hanging the whole suite.
pub const SIGNAL_BOUND: Duration = Duration::from_secs(300);

/// Waits for a test signal inside `bound`; a wait that outlives it panics with the
/// signal name, so a slow machine fails one test instead of hanging the suite.
pub async fn wait_for_signal<T>(
    signal: impl std::future::Future<Output = T>,
    bound: Duration,
    what: &str,
) -> T {
    match tokio::time::timeout(bound, signal).await {
        Ok(value) => value,
        Err(_) => panic!("the test never saw {what} within {bound:?}"),
    }
}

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

/// One accepted WebSocket connection.
pub struct FakeConnection {
    outgoing: mpsc::Sender<String>,
    incoming: Mutex<mpsc::Receiver<String>>,
}

impl FakeConnection {
    /// Sends one JSON frame to the client.
    pub async fn send(&self, frame: Value) {
        let text = serde_json::to_string(&frame).expect("frame serializes");
        let _ = self.outgoing.send(text).await;
    }

    /// The next client `Request` envelope, skipping Ack, Interrupt and
    /// heartbeat frames.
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

    /// Like `next_request`, but `None` when the connection dies or no request arrives
    /// within the limit. Queued connections from adapters whose open failed are stale
    /// and read as `None`.
    pub async fn next_request_within(&self, limit: Duration) -> Option<Value> {
        let mut incoming = self.incoming.lock().await;
        loop {
            let text = match tokio::time::timeout(limit, incoming.recv()).await.ok()? {
                Some(text) => text,
                None => return None,
            };
            let value: Value = serde_json::from_str(&text).ok()?;
            if value.get("_tag").and_then(Value::as_str) == Some("Request") {
                return Some(value);
            }
        }
    }

    pub async fn send_exit(&self, request_id: &str, value: Value) {
        self.send(exit_success(request_id, value)).await;
    }

    pub async fn send_chunk(&self, request_id: &str, values: Vec<Value>) {
        self.send(chunk(request_id, values)).await;
    }
}

/// Starts the fake server on a loopback port; the daemon connects to `url`.
/// The handshake callback returns the tungstenite `Response` by value, which
/// clippy sizes as a large error.
#[allow(clippy::result_large_err)]
pub async fn start_fake_server() -> FakeT3Server {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let (connections_tx, connections_rx) = mpsc::channel::<FakeConnection>(8);
    let connections_tx = Arc::new(connections_tx);
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (incoming_tx, incoming_rx) = mpsc::channel::<String>(64);
            let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<String>(64);
            let queued_tx = Arc::clone(&connections_tx);
            tokio::spawn(async move {
                let Ok(websocket) =
                    accept_hdr_async(socket, move |_request: &Request, response: Response| {
                        Ok::<Response, ErrorResponse>(response)
                    })
                    .await
                else {
                    return;
                };
                let (mut sink, mut source) = websocket.split();
                let connection = FakeConnection {
                    outgoing: outgoing_tx,
                    incoming: Mutex::new(incoming_rx),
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
    /// The next accepted connection, in accept order.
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

/// The `OrchestrationV2ThreadLaunchResult` of a synthetic launch. The worktree path must
/// be distinct from the repository root: the adapter treats a launch that names the root
/// as unpinned and keeps the approval policy unbound.
pub fn launch_result(thread_id: &str, worktree_path: &std::path::Path) -> Value {
    serde_json::json!({
        "threadId": thread_id,
        "projection": {
            "thread": {
                "id": thread_id,
                "projectId": "t3-project-1",
                "worktreePath": worktree_path,
            },
            "runs": []
        },
        "resumed": false,
        "sequence": 5
    })
}

/// An `event` stream item with an explicit synthetic thread and run in the
/// header, as the pinned `OrchestrationV2EventBase` defines it.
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

/// An `event` stream item with the synthetic thread and run in the header,
/// as the pinned `OrchestrationV2EventBase` defines it.
pub fn stream_event(sequence: u64, event_type: &str, payload: Value) -> Value {
    stream_event_on(sequence, "thread-t3-1", "run-t3-1", event_type, payload)
}
