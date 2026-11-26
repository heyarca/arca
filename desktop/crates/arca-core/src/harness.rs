//! Desktop client for the Harness v3 HTTP API (PR #82 section 1): run intake, run reads,
//! messages, stops, approval responses, and the server sent events stream with
//! `Last-Event-ID` resume.

use std::fmt;
use std::time::Duration;

use arca_harness_api::{
    ApprovalId, ApprovalRespondRequest, ApprovalSummary, CreateRunRequest, ErrorBody, EventsPage,
    PostMessageRequest, RunEvent, RunId, RunList, RunSummary, StopRunRequest,
};
use futures_util::Stream;
use futures_util::stream::unfold;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
use url::Url;

use crate::transport::{DEFAULT_RESPONSE_BODY_LIMIT, HeaderValue, StatusCode};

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

/// The client for the Harness v3 HTTP API on one base URL.
#[derive(Clone)]
pub struct HarnessClient {
    base: Url,
    auth: HeaderValue,
    http: reqwest::Client,
}

impl fmt::Debug for HarnessClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HarnessClient")
            .field("base", &self.base)
            .field("token", &"[redacted]")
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
        Ok(Self { base, auth, http })
    }

    fn request(&self, method: reqwest::Method, url: Url) -> reqwest::RequestBuilder {
        self.http
            .request(method, url)
            .header(reqwest::header::AUTHORIZATION, self.auth.clone())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
    }

    async fn execute<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<(StatusCode, T), HarnessClientError> {
        let response = request
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|_| HarnessClientError::Transport)?;
        let status = response.status();
        let body = read_bounded(response).await?;
        if !status.is_success() {
            return Err(error_from_body(status, &body));
        }
        let parsed = serde_json::from_slice(&body).map_err(|_| HarnessClientError::Decode)?;
        Ok((status, parsed))
    }

    /// Starts a run. The server answers 201 for a new run and 200 for the same run replayed
    /// with the same user and idempotency key.
    pub async fn create_run(
        &self,
        request: CreateRunRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let request = json_body(
            self.request(reqwest::Method::POST, route_url(&self.base, "/v3/runs")),
            &request,
        )?;
        let (status, run) = self.execute(request).await?;
        expect_status(status, &[StatusCode::OK, StatusCode::CREATED])?;
        Ok(run)
    }

    /// Lists the runs of the caller, newest first (`GET /v3/runs`).
    pub async fn list_runs(&self) -> Result<RunList, HarnessClientError> {
        let request = self.request(reqwest::Method::GET, route_url(&self.base, "/v3/runs"));
        let (status, list) = self.execute(request).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(list)
    }

    pub async fn get_run(&self, run_id: &RunId) -> Result<RunSummary, HarnessClientError> {
        let url = route_url(&self.base, &format!("/v3/runs/{}", run_id.0));
        let (status, run) = self
            .execute(self.request(reqwest::Method::GET, url))
            .await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn post_message(
        &self,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let url = route_url(&self.base, &format!("/v3/runs/{}/messages", run_id.0));
        let request = json_body(self.request(reqwest::Method::POST, url), &request)?;
        let (status, run) = self.execute(request).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn stop_run(
        &self,
        run_id: &RunId,
        request: StopRunRequest,
    ) -> Result<RunSummary, HarnessClientError> {
        let url = route_url(&self.base, &format!("/v3/runs/{}/stop", run_id.0));
        let request = json_body(self.request(reqwest::Method::POST, url), &request)?;
        let (status, run) = self.execute(request).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(run)
    }

    pub async fn respond_approval(
        &self,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessClientError> {
        let url = route_url(
            &self.base,
            &format!("/v3/approvals/{}/respond", approval_id.0),
        );
        let request = json_body(self.request(reqwest::Method::POST, url), &request)?;
        let (status, approval) = self.execute(request).await?;
        expect_status(status, &[StatusCode::OK])?;
        Ok(approval)
    }
}

fn json_body<T: serde::Serialize>(
    builder: reqwest::RequestBuilder,
    body: &T,
) -> Result<reqwest::RequestBuilder, HarnessClientError> {
    let body = serde_json::to_vec(body).map_err(|_| HarnessClientError::Decode)?;
    Ok(builder.body(body))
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

/// The data of the final `end` event the server sends after flushing every event up to the
/// terminal summary's last event sequence, right before closing the stream.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EndOfStream {
    last_event_sequence: u64,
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
    client: HarnessClient,
    run_id: RunId,
    cursor: Option<u64>,
    backoff: Duration,
    finished: bool,
    connection: Option<(reqwest::Response, SseParser)>,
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

enum ConnectFailure {
    Transient,
    Fatal(HarnessClientError),
}

impl EventStreamState {
    async fn connect(&self) -> Result<reqwest::Response, ConnectFailure> {
        let url = route_url(
            &self.client.base,
            &format!("/v3/runs/{}/events", self.run_id.0),
        );
        let mut request = self
            .client
            .http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, self.client.auth.clone())
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if let Some(cursor) = self.cursor {
            request = request.header("last-event-id", cursor.to_string());
        }
        match request.send().await {
            Ok(response) if response.status() == StatusCode::OK => Ok(response),
            Ok(response) => {
                let status = response.status();
                let body = read_bounded(response).await.unwrap_or_default();
                Err(ConnectFailure::Fatal(error_from_body(status, &body)))
            }
            Err(_) => Err(ConnectFailure::Transient),
        }
    }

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

impl HarnessClient {
    /// Streams the events of a run in order. A dropped connection reconnects after a backoff
    /// with `Last-Event-ID` set to the last delivered sequence, a pruned cursor recovers
    /// through a snapshot item, a forward gap drops the connection and buffered frames and
    /// resumes from the last contiguous sequence, and the stream ends only on the final
    /// `end` event whose `lastEventSequence` the delivered cursor has reached; a close
    /// without `end`, or an `end` ahead of the delivered cursor, is a gap.
    pub fn events(
        &self,
        run_id: RunId,
        last_event_id: Option<u64>,
    ) -> impl Stream<Item = Result<StreamItem, HarnessClientError>> + use<> {
        Box::pin(unfold(
            EventStreamState {
                client: self.clone(),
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
                    let (mut response, mut parser) = match state.connection.take() {
                        Some(connection) => connection,
                        None => match state.connect().await {
                            Ok(response) => (response, SseParser::default()),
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
                    'read: while let Ok(Some(bytes)) = response.chunk().await {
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
                                    state.connection = Some((response, parser));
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
