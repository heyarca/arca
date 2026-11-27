//! Desktop client for the Harness v3 HTTP API (PR #82 section 1): run intake, run reads,
//! messages, stops, approval responses, and the server sent events stream with
//! `Last-Event-ID` resume. The bearer transport reaches the loopback HTTPS or HTTP service;
//! the local transport reaches the per-user Unix socket with same-uid checks and no bearer.

use std::fmt;
#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use arca_harness_api::{
    ApprovalId, ApprovalRespondRequest, ApprovalSummary, CreateRunRequest, ErrorBody, EventsPage,
    PostMessageRequest, RunEvent, RunId, RunList, RunSummary, ServiceIdentity, StopRunRequest,
};
#[cfg(unix)]
use bytes::Bytes;
use futures_util::Stream;
use futures_util::StreamExt;
use futures_util::stream::{self, unfold};
#[cfg(unix)]
use http_body_util::BodyExt as _;
#[cfg(unix)]
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
#[cfg(unix)]
use tokio::net::UnixStream;
use url::Url;

use crate::transport::{DEFAULT_RESPONSE_BODY_LIMIT, HeaderValue, Method, StatusCode};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const RECONNECT_BACKOFF_START: Duration = Duration::from_millis(500);
const RECONNECT_BACKOFF_MAX: Duration = Duration::from_secs(10);

/// The bearer token for the Harness API. It never appears in errors or debug output.
#[derive(Clone)]
pub struct SecretToken(String);

impl SecretToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretToken([redacted])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HarnessClientError {
    #[error("The run or approval was not found.")]
    NotFound,
    #[error("The run is not accessible for this user.")]
    Forbidden,
    #[error("Authentication is required.")]
    Unauthorized,
    #[error("The idempotency key was already used with a different body.")]
    IdempotencyConflict,
    #[error("The run state does not allow this action.")]
    InvalidTransition,
    #[error("The approval expired.")]
    ApprovalExpired,
    #[error("The approval was already used.")]
    ApprovalConsumed,
    #[error("The harness is unavailable.")]
    Unavailable,
    #[error("The harness returned an internal error.")]
    Internal,
    #[error("The request payload was too large.")]
    PayloadTooLarge,
    #[error("The request was invalid.")]
    BadRequest,
    #[error("The harness base URL must be HTTPS, or HTTP on localhost or 127.0.0.1.")]
    InvalidBaseUrl,
    #[error("The harness token is not a valid authorization header value.")]
    InvalidToken,
    #[error("The harness socket is not safe to use.")]
    UnsafeSocket,
    #[error("The harness serves a different account.")]
    IdentityMismatch,
    #[error("The HTTP request to the harness failed.")]
    Transport,
    #[error("The harness response could not be decoded.")]
    Decode,
    #[error("The harness returned an unexpected HTTP status {status}.")]
    UnexpectedStatus { status: u16 },
}

/// Maps a non-2xx response with an `ErrorBody` to the typed error. A body without a known
/// code, or without a body at all, is an unexpected status.
fn error_from_body(status: StatusCode, body: &[u8]) -> HarnessClientError {
    let unexpected = || HarnessClientError::UnexpectedStatus {
        status: status.as_u16(),
    };
    let Ok(error) = serde_json::from_slice::<ErrorBody>(body) else {
        return unexpected();
    };
    match error.code.as_str() {
        "notFound" => HarnessClientError::NotFound,
        "forbidden" => HarnessClientError::Forbidden,
        "unauthorized" => HarnessClientError::Unauthorized,
        "idempotencyConflict" => HarnessClientError::IdempotencyConflict,
        "invalidTransition" => HarnessClientError::InvalidTransition,
        "approvalExpired" => HarnessClientError::ApprovalExpired,
        "approvalConsumed" => HarnessClientError::ApprovalConsumed,
        "unavailable" => HarnessClientError::Unavailable,
        "internal" => HarnessClientError::Internal,
        "payloadTooLarge" => HarnessClientError::PayloadTooLarge,
        "badRequest" => HarnessClientError::BadRequest,
        _ => unexpected(),
    }
}

fn validate_base(base: &Url) -> Result<(), HarnessClientError> {
    let loopback = match base.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if base.host().is_none()
        || !(base.scheme() == "https" || (base.scheme() == "http" && loopback))
        || !base.username().is_empty()
        || base.password().is_some()
        || base.path() != "/"
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err(HarnessClientError::InvalidBaseUrl);
    }
    Ok(())
}

fn route_url(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    url.set_path(path);
    url
}

/// One Harness API call: method, route path, and an optional JSON body.
struct ApiCall {
    method: Method,
    path: String,
    body: Option<Vec<u8>>,
}

impl ApiCall {
    fn get(path: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            path: path.into(),
            body: None,
        }
    }

    fn post<T: serde::Serialize>(
        path: impl Into<String>,
        body: &T,
    ) -> Result<Self, HarnessClientError> {
        Ok(Self {
            method: Method::POST,
            path: path.into(),
            body: Some(serde_json::to_vec(body).map_err(|_| HarnessClientError::Decode)?),
        })
    }
}

/// The byte stream of an open events connection. `Err(())` marks a read failure and means
/// the connection must be resumed from the cursor.
type ByteStream = Pin<Box<dyn Stream<Item = Result<Vec<u8>, ()>> + Send>>;

enum ConnectFailure {
    Transient,
    Fatal(HarnessClientError),
}

/// Which transport a client or session uses.
#[derive(Clone)]
enum ClientTransport {
    Loopback(LoopbackTransport),
    #[cfg(unix)]
    Local(Arc<LocalTransport>),
}

impl ClientTransport {
    fn describe(&self) -> String {
        match self {
            Self::Loopback(transport) => transport.describe(),
            #[cfg(unix)]
            Self::Local(transport) => transport.describe(),
        }
    }

    async fn call(&self, call: ApiCall) -> Result<(StatusCode, Vec<u8>), HarnessClientError> {
        match self {
            Self::Loopback(transport) => transport.call(call).await,
            #[cfg(unix)]
            Self::Local(transport) => transport.call(call).await,
        }
    }

    /// Opens the events connection. For the local transport every connection, including
    /// every reconnect, verifies the peer uid and the service identity first.
    async fn open_events(
        &self,
        run_id: &RunId,
        cursor: Option<u64>,
    ) -> Result<ByteStream, ConnectFailure> {
        match self {
            Self::Loopback(transport) => transport.open_events(run_id, cursor).await,
            #[cfg(unix)]
            Self::Local(transport) => transport.open_events(run_id, cursor).await,
        }
    }
}

/// The loopback HTTPS or HTTP transport: a bearer token authenticates every request.
#[derive(Clone)]
struct LoopbackTransport {
    base: Url,
    auth: HeaderValue,
    http: reqwest::Client,
}

impl LoopbackTransport {
    fn describe(&self) -> String {
        format!("loopback {} bearer [redacted]", self.base)
    }

    async fn call(&self, call: ApiCall) -> Result<(StatusCode, Vec<u8>), HarnessClientError> {
        let mut request = self
            .http
            .request(call.method, route_url(&self.base, &call.path))
            .header(reqwest::header::AUTHORIZATION, self.auth.clone())
            .header(reqwest::header::CONTENT_TYPE, "application/json");
        if let Some(body) = call.body {
            request = request.body(body);
        }
        let response = request
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| HarnessClientError::Transport)?;
        let status = response.status();
        Ok((status, read_bounded(response).await?))
    }

    async fn open_events(
        &self,
        run_id: &RunId,
        cursor: Option<u64>,
    ) -> Result<ByteStream, ConnectFailure> {
        let url = route_url(&self.base, &format!("/v3/runs/{}/events", run_id.0));
        let mut request = self
            .http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, self.auth.clone())
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if let Some(cursor) = cursor {
            request = request.header("last-event-id", cursor.to_string());
        }
        match request.send().await {
            Ok(response) if response.status() == StatusCode::OK => Ok(reqwest_events(response)),
            Ok(response) => {
                let status = response.status();
                let body = read_bounded(response).await.unwrap_or_default();
                Err(ConnectFailure::Fatal(error_from_body(status, &body)))
            }
            Err(_) => Err(ConnectFailure::Transient),
        }
    }
}

fn reqwest_events(response: reqwest::Response) -> ByteStream {
    Box::pin(stream::unfold(response, |mut response| async move {
        match response.chunk().await {
            Ok(Some(bytes)) => Some((Ok(bytes.to_vec()), response)),
            Ok(None) => None,
            Err(_) => Some((Err(()), response)),
        }
    }))
}

async fn read_bounded(mut response: reqwest::Response) -> Result<Vec<u8>, HarnessClientError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| HarnessClientError::Transport)?
    {
        if body.len() + chunk.len() > DEFAULT_RESPONSE_BODY_LIMIT {
            return Err(HarnessClientError::Decode);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Refuses a socket path whose parent directory is not a private directory of the current
/// user, or where any path component is a symlink.
#[cfg(unix)]
/// The effective user id. `geteuid` is a query without preconditions.
#[cfg(unix)]
fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn validate_socket_path(path: &Path) -> Result<(), HarnessClientError> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or(HarnessClientError::UnsafeSocket)?;
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component.as_os_str());
        match std::fs::symlink_metadata(&prefix) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(HarnessClientError::UnsafeSocket);
                }
            }
            // The parent directory must exist so its ownership can be verified.
            Err(_) if prefix == parent => return Err(HarnessClientError::UnsafeSocket),
            Err(_) => {}
        }
    }
    let meta = std::fs::metadata(parent).map_err(|_| HarnessClientError::UnsafeSocket)?;
    if !meta.is_dir() || meta.uid() != current_uid() || meta.permissions().mode() & 0o777 != 0o700 {
        return Err(HarnessClientError::UnsafeSocket);
    }
    Ok(())
}

/// Local transport over the per-user Unix socket: no bearer, a same-uid peer check on every
/// connection, and the service identity verified before the first API call.
/// Local transport over the per-user Unix socket: no bearer, a same-uid peer check on
/// every connection, and the service identity verified on that connection before any
/// operation is issued on it. Nothing is cached across connections.
#[cfg(unix)]
struct LocalTransport {
    socket_path: PathBuf,
    expected: ServiceIdentity,
}

#[cfg(unix)]
impl LocalTransport {
    fn describe(&self) -> String {
        format!(
            "local socket {} expected {:?}",
            self.socket_path.display(),
            self.expected
        )
    }

    async fn connect_socket(&self) -> Result<TokioIo<UnixStream>, HarnessClientError> {
        let stream = UnixStream::connect(&self.socket_path)
            .await
            .map_err(|_| HarnessClientError::Transport)?;
        let peer = stream
            .peer_cred()
            .map_err(|_| HarnessClientError::Transport)?;
        if peer.uid() != current_uid() {
            return Err(HarnessClientError::UnsafeSocket);
        }
        Ok(TokioIo::new(stream))
    }

    /// Opens one connection: a uid-checked socket, the HTTP/1.1 handshake, and the service
    /// identity verified on that same connection. The caller issues its operations on the
    /// returned connection.
    async fn open_verified_connection(
        &self,
    ) -> Result<
        hyper::client::conn::http1::SendRequest<http_body_util::Full<Bytes>>,
        HarnessClientError,
    > {
        let io = self.connect_socket().await?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|_| HarnessClientError::Transport)?;
        tokio::spawn(connection);
        let identity_call = ApiCall {
            method: Method::GET,
            path: "/v3/identity".to_owned(),
            body: None,
        };
        let (status, body) = call_over_connection(&mut sender, &identity_call).await?;
        if status != StatusCode::OK {
            return Err(error_from_body(status, &body));
        }
        let identity: ServiceIdentity =
            serde_json::from_slice(&body).map_err(|_| HarnessClientError::Decode)?;
        if identity != self.expected {
            return Err(HarnessClientError::IdentityMismatch);
        }
        Ok(sender)
    }

    async fn call(&self, call: ApiCall) -> Result<(StatusCode, Vec<u8>), HarnessClientError> {
        let mut sender = self.open_verified_connection().await?;
        call_over_connection(&mut sender, &call).await
    }

    async fn open_events(
        &self,
        run_id: &RunId,
        cursor: Option<u64>,
    ) -> Result<ByteStream, ConnectFailure> {
        let mut sender = match self.open_verified_connection().await {
            Ok(sender) => sender,
            Err(HarnessClientError::Transport) => return Err(ConnectFailure::Transient),
            Err(error) => return Err(ConnectFailure::Fatal(error)),
        };
        let events_call = ApiCall {
            method: Method::GET,
            path: format!("/v3/runs/{}/events", run_id.0),
            body: None,
        };
        let mut request = hyper_request(&events_call).map_err(ConnectFailure::Fatal)?;
        request.headers_mut().insert(
            reqwest::header::ACCEPT,
            HeaderValue::from_static("text/event-stream"),
        );
        if let Some(cursor) = cursor {
            let value = HeaderValue::from_str(&cursor.to_string())
                .map_err(|_| ConnectFailure::Fatal(HarnessClientError::Transport))?;
            request.headers_mut().insert(
                http::header::HeaderName::from_static("last-event-id"),
                value,
            );
        }
        let response = match sender.send_request(request).await {
            Ok(response) => response,
            Err(_) => return Err(ConnectFailure::Transient),
        };
        if response.status() != StatusCode::OK {
            let status = response.status();
            let body = read_incoming_bounded(response.into_body())
                .await
                .unwrap_or_default();
            return Err(ConnectFailure::Fatal(error_from_body(status, &body)));
        }
        Ok(incoming_events(response.into_body()))
    }
}

/// Sends one API call over an open HTTP/1.1 connection and reads the bounded body.
#[cfg(unix)]
async fn call_over_connection(
    sender: &mut hyper::client::conn::http1::SendRequest<http_body_util::Full<Bytes>>,
    call: &ApiCall,
) -> Result<(StatusCode, Vec<u8>), HarnessClientError> {
    let request = hyper_request(call)?;
    tokio::time::timeout(REQUEST_TIMEOUT, async {
        sender
            .ready()
            .await
            .map_err(|_| HarnessClientError::Transport)?;
        let response = sender
            .send_request(request)
            .await
            .map_err(|_| HarnessClientError::Transport)?;
        let status = response.status();
        let body = read_incoming_bounded(response.into_body()).await?;
        Ok::<_, HarnessClientError>((status, body))
    })
    .await
    .map_err(|_| HarnessClientError::Transport)?
}
#[cfg(unix)]
fn hyper_request(
    call: &ApiCall,
) -> Result<http::Request<http_body_util::Full<Bytes>>, HarnessClientError> {
    let mut builder = http::Request::builder()
        .method(call.method.clone())
        .uri(call.path.as_str());
    if call.body.is_some() {
        builder = builder.header(reqwest::header::CONTENT_TYPE, "application/json");
    }
    builder
        .body(http_body_util::Full::new(Bytes::from(
            call.body.clone().unwrap_or_default(),
        )))
        .map_err(|_| HarnessClientError::Transport)
}

#[cfg(unix)]
async fn read_incoming_bounded(body: hyper::body::Incoming) -> Result<Vec<u8>, HarnessClientError> {
    let mut body = body;
    let mut out = Vec::new();
    loop {
        match body.frame().await {
            Some(frame) => {
                let frame = frame.map_err(|_| HarnessClientError::Transport)?;
                if let Ok(data) = frame.into_data() {
                    if out.len() + data.len() > DEFAULT_RESPONSE_BODY_LIMIT {
                        return Err(HarnessClientError::Decode);
                    }
                    out.extend_from_slice(&data);
                }
            }
            None => return Ok(out),
        }
    }
}

#[cfg(unix)]
fn incoming_events(body: hyper::body::Incoming) -> ByteStream {
    Box::pin(stream::unfold(body, |mut body| async move {
        loop {
            match body.frame().await {
                Some(Ok(frame)) => {
                    if let Ok(data) = frame.into_data() {
                        return Some((Ok(data.to_vec()), body));
                    }
                }
                Some(Err(_)) => return Some((Err(()), body)),
                None => return None,
            }
        }
    }))
}

/// The client for the Harness v3 API. `new` reaches the loopback HTTPS or HTTP service with
/// a bearer token; `local` reaches the per-user Unix socket without one.
#[derive(Clone)]
pub struct HarnessClient {
    transport: ClientTransport,
}

impl fmt::Debug for HarnessClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HarnessClient")
            .field("transport", &self.transport.describe())
            .finish()
    }
}

impl HarnessClient {
    /// The base must be `https://`, or `http://` on localhost or 127.0.0.1: the Harness is a
    /// per-user loopback service (PR #82).
    pub fn new(base: Url, token: SecretToken) -> Result<Self, HarnessClientError> {
        validate_base(&base)?;
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
            .map_err(|_| HarnessClientError::InvalidToken)?;
        auth.set_sensitive(true);
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| HarnessClientError::Transport)?;
        Ok(Self {
            transport: ClientTransport::Loopback(LoopbackTransport { base, auth, http }),
        })
    }

    /// Connects through the per-user Unix socket without a bearer token. The socket's
    /// parent directory must belong to the current user with mode 0700 and no path
    /// component may be a symlink; every connection verifies that the peer runs under the
    /// same user id, and nothing is cached across connections.
    #[cfg(unix)]
    pub fn local(
        socket_path: PathBuf,
        expected: ServiceIdentity,
    ) -> Result<Self, HarnessClientError> {
        validate_socket_path(&socket_path)?;
        Ok(Self {
            transport: ClientTransport::Local(Arc::new(LocalTransport {
                socket_path,
                expected,
            })),
        })
    }

    /// Opens one connection to the daemon: the local transport checks the peer uid and
    /// verifies `GET /v3/identity` on that connection, and every operation of the session
    /// then runs over it. Nothing is cached across connections, so a later `connect`
    /// verifies again and refuses a replaced daemon.
    pub async fn connect(&self) -> Result<HarnessSession, HarnessClientError> {
        match &self.transport {
            ClientTransport::Loopback(_) => Ok(HarnessSession {
                transport: self.transport.clone(),
                #[cfg(unix)]
                sender: None,
            }),
            #[cfg(unix)]
            ClientTransport::Local(transport) => {
                let sender = transport.open_verified_connection().await?;
                Ok(HarnessSession {
                    transport: self.transport.clone(),
                    #[cfg(unix)]
                    sender: Some(Arc::new(tokio::sync::Mutex::new(sender))),
                })
            }
        }
    }

    async fn execute<T: DeserializeOwned>(
        &self,
        call: ApiCall,
    ) -> Result<(StatusCode, T), HarnessClientError> {
        let session = self.connect().await?;
        session.execute(call).await
    }

    /// Starts a run. The server answers 201 for a new run and 200 for the same run replayed
    /// with the same user and idempotency key.
    pub async fn create_run(
        &self,
        request: CreateRunRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let (status, run) = self.execute(ApiCall::post("/v3/runs", &request)?).await?;
        expect_status(status, &[StatusCode::OK, StatusCode::CREATED])?;
        Ok(run)
    }

    /// Lists the runs of the caller, newest first (`GET /v3/runs`).
    pub async fn list_runs(&self) -> Result<RunList, HarnessClientError> {
        let (status, list) = self.execute(ApiCall::get("/v3/runs")).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(list)
    }

    pub async fn get_run(&self, run_id: &RunId) -> Result<RunSummary, HarnessClientError> {
        let (status, run) = self
            .execute(ApiCall::get(format!("/v3/runs/{}", run_id.0)))
            .await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn post_message(
        &self,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let call = ApiCall::post(format!("/v3/runs/{}/messages", run_id.0), &request)?;
        let (status, run) = self.execute(call).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn stop_run(
        &self,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let call = ApiCall::post(format!("/v3/runs/{}/stop", run_id.0), &request)?;
        let (status, run) = self.execute(call).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn respond_approval(
        &self,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessClientError> {
        let call = ApiCall::post(format!("/v3/approvals/{}/respond", approval_id.0), &request)?;
        let (status, approval) = self.execute(call).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(approval)
    }

    /// Streams the events of a run. Every connection the stream opens, including every
    /// reconnect, verifies the peer uid and the service identity first; nothing is cached.
    pub fn events(
        &self,
        run_id: RunId,
        last_event_id: Option<u64>,
    ) -> impl Stream<Item = Result<StreamItem, HarnessClientError>> + use<> {
        event_stream(self.transport.clone(), run_id, last_event_id)
    }
}

/// One verified connection to the Harness: every operation of the session runs over it.
/// For the local transport it is a single uid-checked Unix socket whose `/v3/identity`
/// answer was verified when the session was created. The events stream is the exception:
/// it opens its own connections and verifies each one, because a long stream would hold
/// the session connection open.
pub struct HarnessSession {
    transport: ClientTransport,
    #[cfg(unix)]
    sender: Option<
        std::sync::Arc<
            tokio::sync::Mutex<
                hyper::client::conn::http1::SendRequest<http_body_util::Full<Bytes>>,
            >,
        >,
    >,
}

impl fmt::Debug for HarnessSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HarnessSession")
            .field("transport", &self.transport.describe())
            .finish()
    }
}

impl HarnessSession {
    async fn execute<T: DeserializeOwned>(
        &self,
        call: ApiCall,
    ) -> Result<(StatusCode, T), HarnessClientError> {
        #[cfg(unix)]
        let (status, body) = match &self.sender {
            Some(sender) => {
                let mut connection = sender.lock().await;
                call_over_connection(&mut connection, &call).await?
            }
            None => self.transport.call(call).await?,
        };
        #[cfg(not(unix))]
        let (status, body) = self.transport.call(call).await?;
        if !status.is_success() {
            return Err(error_from_body(status, &body));
        }
        let parsed = serde_json::from_slice(&body).map_err(|_| HarnessClientError::Decode)?;
        Ok((status, parsed))
    }

    /// Starts a run over the session connection.
    pub async fn create_run(
        &self,
        request: CreateRunRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let (status, run) = self.execute(ApiCall::post("/v3/runs", &request)?).await?;
        expect_status(status, &[StatusCode::OK, StatusCode::CREATED])?;
        Ok(run)
    }

    /// Lists the runs of the caller over the session connection.
    pub async fn list_runs(&self) -> Result<RunList, HarnessClientError> {
        let (status, list) = self.execute(ApiCall::get("/v3/runs")).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(list)
    }

    pub async fn get_run(&self, run_id: &RunId) -> Result<RunSummary, HarnessClientError> {
        let (status, run) = self
            .execute(ApiCall::get(format!("/v3/runs/{}", run_id.0)))
            .await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn post_message(
        &self,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let call = ApiCall::post(format!("/v3/runs/{}/messages", run_id.0), &request)?;
        let (status, run) = self.execute(call).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn stop_run(
        &self,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let call = ApiCall::post(format!("/v3/runs/{}/stop", run_id.0), &request)?;
        let (status, run) = self.execute(call).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn respond_approval(
        &self,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessClientError> {
        let call = ApiCall::post(format!("/v3/approvals/{}/respond", approval_id.0), &request)?;
        let (status, approval) = self.execute(call).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(approval)
    }

    /// Streams the events of a run. Every connection the stream opens, including every
    /// reconnect, verifies the peer uid and the service identity first; nothing is cached.
    pub fn events(
        &self,
        run_id: RunId,
        last_event_id: Option<u64>,
    ) -> impl Stream<Item = Result<StreamItem, HarnessClientError>> + use<> {
        event_stream(self.transport.clone(), run_id, last_event_id)
    }
}

fn expect_status(status: StatusCode, allowed: &[StatusCode]) -> Result<(), HarnessClientError> {
    if allowed.contains(&status) {
        Ok(())
    } else {
        Err(HarnessClientError::UnexpectedStatus {
            status: status.as_u16(),
        })
    }
}

/// One delivered item of the events stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamItem {
    Event(RunEvent),
    Snapshot {
        run: RunSummary,
        events: Vec<RunEvent>,
    },
}

/// The data of the final `end` event the server sends after flushing every event up to the
/// terminal summary's last event sequence, right before closing the stream.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EndOfStream {
    last_event_sequence: u64,
}

struct SseFrame {
    event: String,
    data: String,
}

/// A minimal server sent events parser: `event:`, `data:`, `id:` and `retry:` fields,
/// comments, and multi-line data. The dispatch is a blank line. `Err(())` marks data past
/// the response body limit.
#[derive(Default)]
struct SseParser {
    buffer: Vec<u8>,
    event: Option<String>,
    data: String,
}

impl SseParser {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<SseFrame>, ()> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() > DEFAULT_RESPONSE_BODY_LIMIT {
            return Err(());
        }
        let mut frames = Vec::new();
        while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let mut line: Vec<u8> = self.buffer.drain(..=end).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.is_empty() {
                if let Some(frame) = self.dispatch() {
                    frames.push(frame);
                }
            } else {
                self.field(&line)?;
            }
        }
        Ok(frames)
    }

    fn field(&mut self, line: &[u8]) -> Result<(), ()> {
        if line.first() == Some(&b':') {
            return Ok(());
        }
        let (name, value) = match line.iter().position(|byte| *byte == b':') {
            Some(colon) => (&line[..colon], &line[colon + 1..]),
            None => (line, &line[line.len()..]),
        };
        let value = if value.first() == Some(&b' ') {
            &value[1..]
        } else {
            value
        };
        let value = String::from_utf8_lossy(value).into_owned();
        match name {
            b"event" => self.event = Some(value),
            b"data" => {
                self.data.push_str(&value);
                self.data.push('\n');
                if self.data.len() > DEFAULT_RESPONSE_BODY_LIMIT {
                    return Err(());
                }
            }
            // `id` and `retry` carry nothing the client needs: the payload sequence is the
            // cursor authority.
            _ => {}
        }
        Ok(())
    }

    fn dispatch(&mut self) -> Option<SseFrame> {
        let event = self.event.take().unwrap_or_else(|| "message".to_owned());
        let mut data = std::mem::take(&mut self.data);
        if data.is_empty() {
            return None;
        }
        while data.ends_with('\n') {
            data.pop();
        }
        Some(SseFrame { event, data })
    }
}

struct EventStreamState {
    transport: ClientTransport,
    run_id: RunId,
    cursor: Option<u64>,
    backoff: Duration,
    finished: bool,
    connection: Option<(ByteStream, SseParser)>,
    pending: std::collections::VecDeque<SseFrame>,
}

enum Step {
    Item(Box<StreamItem>),
    Ignored,
    /// The stream cannot continue in order: drop the connection and the buffered frames and
    /// reconnect from the last contiguous sequence.
    Desync,
    /// The final `end` event arrived: the stream is complete.
    Finished,
    Fatal(HarnessClientError),
}

impl EventStreamState {
    fn handle_frame(&mut self, frame: SseFrame) -> Step {
        match frame.event.as_str() {
            "run-event" => match serde_json::from_str::<RunEvent>(&frame.data) {
                Ok(event) => self.handle_run_event(event),
                Err(_) => Step::Fatal(HarnessClientError::Decode),
            },
            "snapshot" => match serde_json::from_str::<EventsPage>(&frame.data) {
                Ok(EventsPage::Snapshot { run, events }) => {
                    let last = run
                        .last_event_sequence
                        .max(events.last().map_or(0, |event| event.sequence));
                    self.cursor = Some(last);
                    self.backoff = RECONNECT_BACKOFF_START;
                    Step::Item(Box::new(StreamItem::Snapshot { run, events }))
                }
                Ok(EventsPage::Events { .. }) | Err(_) => Step::Fatal(HarnessClientError::Decode),
            },
            "end" => match serde_json::from_str::<EndOfStream>(&frame.data) {
                Ok(end) => {
                    // The stream is complete only when every event up to N was delivered.
                    // An `end` ahead of the delivered cursor is a gap in the tail.
                    let delivered = self.cursor.unwrap_or(0);
                    if end.last_event_sequence > delivered {
                        return Step::Desync;
                    }
                    Step::Finished
                }
                Err(_) => Step::Fatal(HarnessClientError::Decode),
            },
            _ => Step::Ignored,
        }
    }

    fn handle_run_event(&mut self, event: RunEvent) -> Step {
        let expected = self.cursor.map_or(1, |cursor| cursor + 1);
        if event.sequence < expected {
            return Step::Ignored;
        }
        if event.sequence > expected {
            return Step::Desync;
        }
        self.cursor = Some(event.sequence);
        self.backoff = RECONNECT_BACKOFF_START;
        Step::Item(Box::new(StreamItem::Event(event)))
    }
}

/// Streams the events of a run in order. A dropped connection reconnects after a backoff
/// with `Last-Event-ID` set to the last delivered sequence, a pruned cursor recovers
/// through a snapshot item, a forward gap drops the connection and buffered frames and
/// resumes from the last contiguous sequence, and the stream ends only on the final
/// `end` event whose `lastEventSequence` the delivered cursor has reached; a close
/// without `end`, or an `end` ahead of the delivered cursor, is a gap.
fn event_stream(
    transport: ClientTransport,
    run_id: RunId,
    last_event_id: Option<u64>,
) -> impl Stream<Item = Result<StreamItem, HarnessClientError>> + use<> {
    Box::pin(unfold(
        EventStreamState {
            transport,
            run_id,
            cursor: last_event_id,
            backoff: RECONNECT_BACKOFF_START,
            finished: false,
            connection: None,
            pending: std::collections::VecDeque::new(),
        },
        |mut state: EventStreamState| async move {
            if state.finished {
                return None;
            }
            loop {
                match step_from_pending(&mut state) {
                    Some(PendingStep::Yield(item)) => return Some((Ok(*item), state)),
                    Some(PendingStep::YieldError(error)) => {
                        state.finished = true;
                        return Some((Err(error), state));
                    }
                    Some(PendingStep::End) => return None,
                    Some(PendingStep::Resume) => {
                        tokio::time::sleep(state.backoff).await;
                        state.backoff = (state.backoff * 2).min(RECONNECT_BACKOFF_MAX);
                        continue;
                    }
                    None => {}
                }
                let (mut events, mut parser) = match state.connection.take() {
                    Some(connection) => connection,
                    None => match state
                        .transport
                        .open_events(&state.run_id, state.cursor)
                        .await
                    {
                        Ok(events) => (events, SseParser::default()),
                        Err(ConnectFailure::Transient) => {
                            tokio::time::sleep(state.backoff).await;
                            state.backoff = (state.backoff * 2).min(RECONNECT_BACKOFF_MAX);
                            continue;
                        }
                        Err(ConnectFailure::Fatal(error)) => {
                            state.finished = true;
                            return Some((Err(error), state));
                        }
                    },
                };
                // A desync, a clean end, and a read error all leave the loop with the
                // connection dropped; all three resume after a backoff.
                'read: while let Some(chunk) = events.next().await {
                    let bytes = match chunk {
                        Ok(bytes) => bytes,
                        Err(()) => break 'read,
                    };
                    match parser.feed(&bytes) {
                        Ok(frames) => state.pending.extend(frames),
                        Err(()) => {
                            state.finished = true;
                            return Some((Err(HarnessClientError::Decode), state));
                        }
                    }
                    while let Some(frame) = state.pending.pop_front() {
                        match state.handle_frame(frame) {
                            Step::Ignored => {}
                            Step::Desync => {
                                state.pending.clear();
                                break 'read;
                            }
                            Step::Fatal(error) => {
                                state.finished = true;
                                return Some((Err(error), state));
                            }
                            Step::Finished => return None,
                            Step::Item(item) => {
                                state.connection = Some((events, parser));
                                return Some((Ok(*item), state));
                            }
                        }
                    }
                }
                tokio::time::sleep(state.backoff).await;
                state.backoff = (state.backoff * 2).min(RECONNECT_BACKOFF_MAX);
            }
        },
    ))
}

enum PendingStep {
    Yield(Box<StreamItem>),
    YieldError(HarnessClientError),
    End,
    Resume,
}

/// Delivers the frames parsed from an earlier chunk before the connection is read again.
fn step_from_pending(state: &mut EventStreamState) -> Option<PendingStep> {
    while let Some(frame) = state.pending.pop_front() {
        match state.handle_frame(frame) {
            Step::Ignored => {}
            Step::Desync => {
                state.pending.clear();
                state.connection = None;
                return Some(PendingStep::Resume);
            }
            Step::Fatal(error) => return Some(PendingStep::YieldError(error)),
            Step::Finished => return Some(PendingStep::End),
            Step::Item(item) => return Some(PendingStep::Yield(item)),
        }
    }
    None
}
