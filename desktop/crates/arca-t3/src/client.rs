use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use futures_util::SinkExt;
use futures_util::StreamExt;
use futures_util::stream::SplitSink;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::http::Request;
use url::Url;

use crate::command::CommandReceipt;
use crate::command::DispatchCommand;
use crate::command::LaunchThreadInput;
use crate::command::LaunchThreadResult;
use crate::command::SubscribeThreadInput;
use crate::error::T3Error;
use crate::frame::ClientFrame;
use crate::frame::RpcExit;
use crate::frame::ServerFrame;
use crate::frame::decode_server_frame_value;
use crate::ids::ThreadId;
use crate::stream::ThreadStream;

/// The writer half of the single connection the client task owns.
type WsSink = SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    Message,
>;
type PendingRequests = Arc<Mutex<HashMap<String, mpsc::Sender<ServerEvent>>>>;

pub const ORCHESTRATION_WS_PATH: &str = "/ws";
pub const ORCHESTRATION_PROTOCOL_QUERY_PARAM: &str = "orchestrationProtocol";
pub const ORCHESTRATION_PROTOCOL_VERSION: u32 = 2;
pub const DISPATCH_COMMAND_RPC_TAG: &str = "orchestration.dispatchCommand";
pub const LAUNCH_THREAD_RPC_TAG: &str = "orchestration.launchThread";
pub const SUBSCRIBE_THREAD_RPC_TAG: &str = "orchestration.subscribeThread";

/// How the client authenticates the `GET /ws` upgrade
/// (docs/rust-rewrite/t3.md, "Transport and authorization"): the `wsTicket`
/// query parameter, or a bearer token request header. DPoP-bound tickets are
/// not supported by this client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum T3Auth {
    Bearer(String),
    WsTicket(String),
}

pub(crate) enum ConnectionCommand {
    Send(String),
    Request {
        frame: String,
        request_id: String,
        events: mpsc::Sender<ServerEvent>,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum ServerEvent {
    Value(Value),
    Exit(RpcExit),
    Failed(T3Error),
}

struct ConnectionShared {
    commands: mpsc::Sender<ConnectionCommand>,
    next_request_id: AtomicU64,
    pending: PendingRequests,
}

#[derive(Debug)]
pub(crate) struct RequestEvents {
    pub(crate) request_id: String,
    pending: PendingRequests,
    receiver: mpsc::Receiver<ServerEvent>,
}

impl RequestEvents {
    pub(crate) async fn recv(&mut self) -> Option<ServerEvent> {
        self.receiver.recv().await
    }
}

impl Drop for RequestEvents {
    fn drop(&mut self) {
        // Close before removing so the connection cannot register this request after the drop.
        self.receiver.close();
        self.pending
            .lock()
            .expect("pending request lock")
            .remove(&self.request_id);
    }
}

/// A client for the pinned T3 Orchestrator V2 Effect RPC WebSocket
/// (`GET /ws?orchestrationProtocol=2`). One client owns one connection;
/// dispatches and thread subscriptions multiplex over it by request id.
#[derive(Clone)]
pub struct T3Client {
    shared: Arc<ConnectionShared>,
}

impl std::fmt::Debug for T3Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("T3Client").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopbackOrigin {
    LoopbackIpv4,
    Localhost,
}

/// Only `ws://127.0.0.1`, `ws://localhost` and any `wss://` origin are
/// accepted (docs/rust-rewrite/t3.md).
fn validate_ws_origin(base: &Url) -> Result<(), T3Error> {
    let refused = |message: String| {
        T3Error::Connection(format!(
            "the T3 base URL {} is refused: {message}",
            base.as_str()
        ))
    };
    match base.scheme() {
        "wss" => Ok(()),
        "ws" => match base.host_str() {
            Some("127.0.0.1") => Ok(()),
            Some("localhost") => Ok(()),
            _ => Err(refused(
                "a ws:// base URL must target 127.0.0.1 or localhost".to_string(),
            )),
        },
        scheme => Err(refused(format!("unsupported scheme {scheme:?}"))),
    }
}

fn build_ws_url(base: &Url, auth: &T3Auth) -> Result<Url, T3Error> {
    validate_ws_origin(base)?;
    let mut url = base
        .join(ORCHESTRATION_WS_PATH)
        .map_err(|error| T3Error::Connection(format!("invalid T3 base URL: {error}")))?;
    url.query_pairs_mut().append_pair(
        ORCHESTRATION_PROTOCOL_QUERY_PARAM,
        &ORCHESTRATION_PROTOCOL_VERSION.to_string(),
    );
    if let T3Auth::WsTicket(ticket) = auth {
        url.query_pairs_mut().append_pair("wsTicket", ticket);
    }
    Ok(url)
}

impl T3Client {
    pub async fn connect(base: Url, auth: T3Auth) -> Result<Self, T3Error> {
        let url = build_ws_url(&base, &auth)?;
        let host = match (url.host_str(), url.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_string(),
            _ => {
                return Err(T3Error::Connection(
                    "the T3 base URL has no host".to_string(),
                ));
            }
        };
        let mut request = Request::builder()
            .uri(url.as_str())
            .header("host", &host)
            .header("connection", "Upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header(
                "sec-websocket-key",
                tokio_tungstenite::tungstenite::handshake::client::generate_key(),
            )
            .body(())
            .map_err(|error| T3Error::Connection(format!("invalid upgrade request: {error}")))?;
        if let T3Auth::Bearer(token) = &auth {
            let value = format!("Bearer {token}");
            request.headers_mut().insert(
                "authorization",
                value.parse().map_err(|_| {
                    T3Error::Connection("the bearer token is not a valid header value".to_string())
                })?,
            );
        }
        let (websocket, _response) = connect_async(request).await.map_err(|error| match error {
            tokio_tungstenite::tungstenite::Error::Http(response) => T3Error::UpgradeRefused {
                status: response.status().as_u16(),
            },
            other => T3Error::Connection(format!("the T3 WebSocket upgrade failed: {other}")),
        })?;
        let (commands_tx, commands_rx) = mpsc::channel(64);
        let shared = Arc::new(ConnectionShared {
            commands: commands_tx,
            next_request_id: AtomicU64::new(1),
            pending: PendingRequests::default(),
        });
        tokio::spawn(run_connection(websocket, shared.clone(), commands_rx));
        Ok(Self { shared })
    }

    /// Resumes a thread stream on this connection with the exclusive cursor
    /// the stream tracked (docs/rust-rewrite/t3.md, reconnect rule). A stream
    /// that has delivered nothing resumes from its initial cursor.
    pub async fn reconnect(&self, stream: &ThreadStream) -> Result<ThreadStream, T3Error> {
        let cursor = stream.last_sequence().or(stream.initial_after_sequence());
        self.subscribe_thread(
            stream.thread_id().clone(),
            cursor,
            stream.requested_completion_marker(),
        )
        .await
    }

    fn next_request_id(&self) -> String {
        self.shared
            .next_request_id
            .fetch_add(1, Ordering::Relaxed)
            .to_string()
    }

    async fn send_request(
        &self,
        tag: &str,
        payload: &impl Serialize,
    ) -> Result<RequestEvents, T3Error> {
        let request_id = self.next_request_id();
        let frame = ClientFrame::Request {
            id: request_id.clone(),
            tag: tag.to_string(),
            payload: serde_json::to_value(payload).map_err(|error| {
                T3Error::protocol(tag, format!("payload does not serialize: {error}"))
            })?,
            headers: [],
        };
        let text = serde_json::to_string(&frame).map_err(|error| {
            T3Error::protocol(tag, format!("frame does not serialize: {error}"))
        })?;
        let (events_tx, events_rx) = mpsc::channel(64);
        self.shared
            .commands
            .send(ConnectionCommand::Request {
                frame: text,
                request_id: request_id.clone(),
                events: events_tx,
            })
            .await
            .map_err(|_| T3Error::Closed("the connection task is not running".to_string()))?;
        Ok(RequestEvents {
            request_id,
            pending: self.shared.pending.clone(),
            receiver: events_rx,
        })
    }

    /// Sends the dispatch RPC and waits for its receipt sequence
    /// (`OrchestrationV2DispatchCommandResult`). The receipt proves the command
    /// committed, not that a provider turn finished.
    pub async fn dispatch_command(
        &self,
        command: DispatchCommand,
    ) -> Result<CommandReceipt, T3Error> {
        let mut events = self
            .send_request(DISPATCH_COMMAND_RPC_TAG, &command)
            .await?;
        match events.recv().await {
            Some(ServerEvent::Value(_)) => Err(T3Error::protocol(
                DISPATCH_COMMAND_RPC_TAG,
                "the unary dispatch received a stream chunk",
            )),
            Some(ServerEvent::Exit(exit)) => decode_dispatch_exit(exit),
            Some(ServerEvent::Failed(error)) => Err(error),
            None => Err(T3Error::Closed(
                "the dispatch ended without an exit".to_string(),
            )),
        }
    }

    /// Unary calls used by the desktop daemon. RPC tags and payloads remain server-side.
    pub async fn unary(&self, tag: &str, payload: &Value) -> Result<Value, T3Error> {
        let mut events = self.send_request(tag, payload).await?;
        match events.recv().await {
            Some(ServerEvent::Exit(exit)) => Ok(exit
                .into_outcome()
                .map_err(T3Error::rejected)?
                .unwrap_or(Value::Null)),
            Some(ServerEvent::Failed(error)) => Err(error),
            _ => Err(T3Error::protocol(tag, "missing unary exit")),
        }
    }

    /// Reads the initial snapshot of a setup subscription and releases the stream.
    pub async fn first_snapshot(&self, tag: &str, input: &Value) -> Result<Value, T3Error> {
        let mut events = self.send_request(tag, input).await?;
        let event = tokio::time::timeout(std::time::Duration::from_secs(10), events.recv()).await;
        let frame = serde_json::to_string(&ClientFrame::Interrupt {
            request_id: events.request_id.clone(),
        })
        .map_err(|_| T3Error::protocol(tag, "invalid interrupt"))?;
        let _ = self
            .shared
            .commands
            .send(ConnectionCommand::Send(frame))
            .await;
        match event {
            Ok(Some(ServerEvent::Value(value))) => Ok(value),
            Ok(Some(ServerEvent::Failed(error))) => Err(error),
            _ => Err(T3Error::protocol(tag, "missing setup snapshot")),
        }
    }

    /// Sends the launch RPC and returns the created or resumed thread.
    pub async fn launch_thread(
        &self,
        input: LaunchThreadInput,
    ) -> Result<LaunchThreadResult, T3Error> {
        let mut events = self.send_request(LAUNCH_THREAD_RPC_TAG, &input).await?;
        match events.recv().await {
            Some(ServerEvent::Value(_)) => Err(T3Error::protocol(
                LAUNCH_THREAD_RPC_TAG,
                "the unary launch received a stream chunk",
            )),
            Some(ServerEvent::Exit(exit)) => {
                let value = exit.into_outcome().map_err(T3Error::rejected)?;
                let value = value.ok_or_else(|| {
                    T3Error::protocol(LAUNCH_THREAD_RPC_TAG, "the exit carried no launch result")
                })?;
                serde_json::from_value(value).map_err(|error| {
                    T3Error::protocol(
                        LAUNCH_THREAD_RPC_TAG,
                        format!("undecodable launch result: {error}"),
                    )
                })
            }
            Some(ServerEvent::Failed(error)) => Err(error),
            None => Err(T3Error::Closed(
                "the launch ended without an exit".to_string(),
            )),
        }
    }

    /// Opens any streaming RPC and yields its raw chunks.
    pub async fn stream(
        &self,
        tag: &str,
        payload: &Value,
    ) -> Result<crate::stream::RpcStream, T3Error> {
        let events = self.send_request(tag, payload).await?;
        Ok(crate::stream::RpcStream::new(
            self.shared.commands.clone(),
            events,
        ))
    }

    /// Subscribes to one thread's event stream. `after_sequence` is exclusive;
    /// an invalid, pruned or oversized replay answers a snapshot instead, and
    /// `synchronized` arrives only when `request_completion_marker` is true.
    pub async fn subscribe_thread(
        &self,
        thread_id: ThreadId,
        after_sequence: Option<u64>,
        request_completion_marker: bool,
    ) -> Result<ThreadStream, T3Error> {
        let input = SubscribeThreadInput {
            thread_id: thread_id.clone(),
            after_sequence,
            request_completion_marker,
        };
        let events = self.send_request(SUBSCRIBE_THREAD_RPC_TAG, &input).await?;
        Ok(ThreadStream::new(
            self.shared.commands.clone(),
            thread_id,
            after_sequence,
            request_completion_marker,
            events,
        ))
    }
}

fn decode_dispatch_exit(exit: RpcExit) -> Result<CommandReceipt, T3Error> {
    let value = exit
        .into_outcome()
        .map_err(T3Error::rejected)?
        .ok_or_else(|| {
            T3Error::protocol(DISPATCH_COMMAND_RPC_TAG, "the exit carried no receipt")
        })?;
    serde_json::from_value(value).map_err(|error| {
        T3Error::protocol(
            DISPATCH_COMMAND_RPC_TAG,
            format!("undecodable receipt: {error}"),
        )
    })
}

async fn run_connection(
    websocket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    shared: Arc<ConnectionShared>,
    mut commands: mpsc::Receiver<ConnectionCommand>,
) {
    let (mut sink, mut source) = websocket.split();
    let mut open = true;
    while open {
        tokio::select! {
            command = commands.recv() => match command {
                None => {
                    let _ = sink.send(Message::Close(None)).await;
                    open = false;
                }
                Some(ConnectionCommand::Send(frame)) => {
                    if sink.send(Message::Text(frame.into())).await.is_err() {
                        fail_pending(&shared, T3Error::Closed("the socket write failed".to_string())).await;
                        open = false;
                    }
                }
                Some(ConnectionCommand::Request { frame, request_id, events }) => {
                    {
                        let mut pending = shared.pending.lock().expect("pending request lock");
                        if !events.is_closed() {
                            pending.insert(request_id, events);
                        }
                    }
                    if sink.send(Message::Text(frame.into())).await.is_err() {
                        fail_pending(&shared, T3Error::Closed("the socket write failed".to_string())).await;
                        open = false;
                    }
                }
            },
            message = source.next() => match message {
                None => {
                    fail_pending(&shared, T3Error::Closed("the server closed the socket".to_string())).await;
                    open = false;
                }
                Some(Err(error)) => {
                    fail_pending(&shared, T3Error::Connection(format!("socket error: {error}"))).await;
                    open = false;
                }
                Some(Ok(message)) => {
                    if handle_socket_message(&shared, &mut sink, message).await {
                        open = false;
                    }
                }
            },
        }
    }
    fail_pending(&shared, T3Error::Closed("the connection ended".to_string())).await;
}

/// Handles one socket message; returns true when the connection must stop.
async fn handle_socket_message(
    shared: &Arc<ConnectionShared>,
    sink: &mut WsSink,
    message: Message,
) -> bool {
    let frame = match message {
        Message::Text(text) => text,
        Message::Close(close) => {
            let reason = close
                .map(|frame| frame.reason.to_string())
                .unwrap_or_else(|| "close frame".to_string());
            fail_pending(shared, T3Error::Closed(reason)).await;
            return true;
        }
        Message::Binary(_) => {
            fail_pending(
                shared,
                T3Error::protocol("binary", "binary frames are not part of the JSON protocol"),
            )
            .await;
            return true;
        }
        Message::Ping(_) | Message::Pong(_) => return false,
        _ => return false,
    };
    let value = match serde_json::from_str::<Value>(&frame) {
        Ok(value) => value,
        Err(error) => {
            fail_pending(
                shared,
                T3Error::protocol("json", format!("invalid JSON frame: {error}")),
            )
            .await;
            return true;
        }
    };
    let frame = match decode_server_frame_value(value) {
        Ok(frame) => frame,
        Err((tag, message)) => {
            fail_pending(shared, T3Error::protocol(tag, message)).await;
            return true;
        }
    };
    match frame {
        ServerFrame::Chunk { request_id, values } => {
            forward_values(shared, &request_id, values).await;
            // A dropped request can still have a chunk in flight. Acknowledge it without
            // failing the unrelated requests that share this socket.
            let ack = serde_json::to_string(&ClientFrame::Ack { request_id }).unwrap_or_default();
            if sink.send(Message::Text(ack.into())).await.is_err() {
                fail_pending(
                    shared,
                    T3Error::Closed("the socket write failed".to_string()),
                )
                .await;
                return true;
            }
            false
        }
        ServerFrame::Exit { request_id, exit } => {
            deliver_terminal(shared, &request_id, ServerEvent::Exit(exit)).await;
            false
        }
        ServerFrame::Pong | ServerFrame::Ping => false,
        ServerFrame::Defect { defect } => {
            fail_pending(
                shared,
                T3Error::protocol("Defect", format!("server defect: {defect}")),
            )
            .await;
            true
        }
    }
}

async fn forward_values(shared: &Arc<ConnectionShared>, request_id: &str, values: Vec<Value>) {
    let sender = shared
        .pending
        .lock()
        .expect("pending request lock")
        .get(request_id)
        .cloned();
    if let Some(sender) = sender {
        for value in values {
            if sender.send(ServerEvent::Value(value)).await.is_err() {
                break;
            }
        }
    }
}

async fn deliver_terminal(shared: &Arc<ConnectionShared>, request_id: &str, event: ServerEvent) {
    let sender = shared
        .pending
        .lock()
        .expect("pending request lock")
        .remove(request_id);
    if let Some(sender) = sender {
        let _ = sender.send(event).await;
    }
}

async fn fail_pending(shared: &Arc<ConnectionShared>, error: T3Error) {
    let pending = std::mem::take(&mut *shared.pending.lock().expect("pending request lock"));
    for (_, sender) in pending {
        let _ = sender.send(ServerEvent::Failed(error.clone())).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_request_removes_pending_entry_without_a_server_frame() {
        let pending = PendingRequests::default();
        let request_id = "1".to_string();
        let (sender, receiver) = mpsc::channel(1);
        pending.lock().unwrap().insert(request_id.clone(), sender);
        let events = RequestEvents {
            request_id,
            pending: pending.clone(),
            receiver,
        };

        drop(events);
        assert!(pending.lock().unwrap().is_empty());
    }
}
