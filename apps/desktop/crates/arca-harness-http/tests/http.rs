use arca_harness_api::{
    ApprovalAction, ApprovalDecision, ApprovalId, ApprovalRespondRequest, ApprovalState,
    ApprovalSummary, Authenticator, CreateRunRequest, EventCommitted, EventsPage, HarnessError,
    HarnessService, IdempotencyKey, PostMessageRequest, ProjectId, RUN_LIST_LIMIT,
    RUN_TITLE_MAX_CHARS, RunEvent, RunEventKind, RunId, RunList, RunListItem, RunState, RunSummary,
    StopRunRequest, ThreadId, UserId,
};
use arca_harness_http::router;
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, watch};
use tower::ServiceExt;
use url::Url;

const NOW: &str = "2026-11-27T00:00:00Z";

#[derive(Clone)]
struct MockAuth;

#[async_trait]
impl Authenticator for MockAuth {
    async fn authenticate(&self, bearer_token: &str) -> Result<UserId, HarnessError> {
        if bearer_token == "good" {
            Ok(UserId("u1".into()))
        } else {
            Err(HarnessError::Unauthorized)
        }
    }
}

struct RunRecord {
    summary: RunSummary,
    events: Vec<RunEvent>,
    created_seq: u64,
}

#[derive(Default)]
struct State {
    runs: HashMap<RunId, RunRecord>,
    approvals: HashMap<ApprovalId, ApprovalSummary>,
    idempotency: HashMap<(UserId, IdempotencyKey), (String, RunId)>,
    get_run_error: Option<HarnessError>,
    next_run: u64,
}

struct MockService {
    state: Mutex<State>,
    tx: broadcast::Sender<EventCommitted>,
    gate_tx: watch::Sender<bool>,
    gate_rx: watch::Receiver<bool>,
    gate_enabled: AtomicBool,
    park_gate: AtomicBool,
    get_run_count: watch::Sender<usize>,
    get_run_rx: watch::Receiver<usize>,
    hold_on_call: Mutex<Option<usize>>,
    replay_cap: Mutex<Option<u64>>,
    hold_armed_tx: watch::Sender<bool>,
    hold_armed_rx: watch::Receiver<bool>,
    hold_release_tx: watch::Sender<bool>,
    hold_release_rx: watch::Receiver<bool>,
    after_calls: Mutex<Vec<Option<u64>>>,
}

impl MockService {
    fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity);
        let (gate_tx, gate_rx) = watch::channel(false);
        let (get_run_count, get_run_rx) = watch::channel(0usize);
        let (hold_armed_tx, hold_armed_rx) = watch::channel(false);
        let (hold_release_tx, hold_release_rx) = watch::channel(false);
        Self {
            state: Mutex::new(State::default()),
            tx,
            gate_tx,
            gate_rx,
            gate_enabled: AtomicBool::new(false),
            park_gate: AtomicBool::new(false),
            get_run_count,
            get_run_rx,
            hold_on_call: Mutex::new(None),
            replay_cap: Mutex::new(None),
            hold_armed_tx,
            hold_armed_rx,
            hold_release_tx,
            hold_release_rx,
            after_calls: Mutex::new(Vec::new()),
        }
    }

    /// Commits wait until the stream under test has read its initial page.
    fn with_gate(self) -> Self {
        self.gate_enabled.store(true, Ordering::SeqCst);
        self
    }

    /// Commits wait until the stream under task has parked after its first terminal check.
    fn with_park_gate(self) -> Self {
        self.park_gate.store(true, Ordering::SeqCst);
        self
    }

    /// The first events_after call builds its page, then blocks until release_hold. A commit
    /// made while it is blocked lands in the subscribe-to-read window of the stream.
    fn with_hold(self) -> Self {
        *self.hold_on_call.lock().unwrap() = Some(0);
        self
    }

    /// Holds the second events_after call instead, which is the first flush of a running
    /// stream, so commits can land between a flush and the terminal check.
    fn hold_second_read(self) -> Self {
        *self.hold_on_call.lock().unwrap() = Some(1);
        self
    }

    /// Commits to the store without ever broadcasting a notification.
    async fn silent_commit(&self, run_id: &str, kind: RunEventKind) {
        let mut state = self.state.lock().unwrap();
        let record = state.runs.get_mut(&RunId(run_id.to_string())).unwrap();
        push_event(record, kind);
    }

    async fn wait_hold_armed(&self) {
        let mut armed = self.hold_armed_rx.clone();
        armed.wait_for(|armed| *armed).await.unwrap();
    }

    fn release_hold(&self) {
        self.hold_release_tx.send_replace(true);
    }

    fn seed_run(&self, run_id: &str, event_count: u64) {
        let mut state = self.state.lock().unwrap();
        state.next_run += 1;
        let created_seq = state.next_run;
        let run_id = RunId(run_id.to_string());
        let summary = RunSummary {
            run_id: run_id.clone(),
            project_id: ProjectId("p1".into()),
            thread_id: Some(ThreadId("t1".into())),
            state: RunState::Accepted,
            last_event_sequence: 0,
            created_at: NOW.into(),
            updated_at: NOW.into(),
        };
        let mut record = RunRecord {
            summary,
            events: Vec::new(),
            created_seq,
        };
        for _ in 0..event_count {
            push_event(
                &mut record,
                RunEventKind::UserMessage {
                    text: "seed".into(),
                },
            );
        }
        state.runs.insert(run_id, record);
    }

    fn seed_terminal_run(&self, run_id: &str, event_count: u64) {
        self.seed_run(run_id, event_count);
        let mut state = self.state.lock().unwrap();
        let record = state.runs.get_mut(&RunId(run_id.to_string())).unwrap();
        push_event(
            record,
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        );
        record.summary.state = RunState::Succeeded;
    }

    fn seed_approval(&self, approval_id: &str, run_id: &str) {
        let mut state = self.state.lock().unwrap();
        state.approvals.insert(
            ApprovalId(approval_id.to_string()),
            ApprovalSummary {
                approval_id: ApprovalId(approval_id.to_string()),
                run_id: RunId(run_id.to_string()),
                state: ApprovalState::Pending,
                action: ApprovalAction::GitPush {
                    remote: "origin".into(),
                    branch: "main".into(),
                    commit: "9c0c8438".into(),
                },
                expires_at: NOW.into(),
            },
        );
    }

    async fn commit(&self, run_id: &str, kind: RunEventKind) {
        if self.gate_enabled.load(Ordering::SeqCst) {
            let mut gate = self.gate_rx.clone();
            gate.wait_for(|open| *open).await.unwrap();
        }
        if self.park_gate.load(Ordering::SeqCst) {
            let mut parked = self.get_run_rx.clone();
            parked.wait_for(|count| *count >= 1).await.unwrap();
        }
        let mut state = self.state.lock().unwrap();
        let record = state.runs.get_mut(&RunId(run_id.to_string())).unwrap();
        push_event(record, kind);
        let sequence = record.summary.last_event_sequence;
        drop(state);
        let _ = self.tx.send(EventCommitted {
            run_id: RunId(run_id.to_string()),
            sequence,
        });
    }

    fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }

    fn inject_get_run_error(&self, error: HarnessError) {
        self.state.lock().unwrap().get_run_error = Some(error);
    }

    /// Caps every replay at sequences up to this number even when the run summary claims
    /// more, emulating a store that cannot replay its full retained tail.
    fn limit_replay_to(&self, sequence: u64) {
        *self.replay_cap.lock().unwrap() = Some(sequence);
    }

    fn after_calls(&self) -> Vec<Option<u64>> {
        self.after_calls.lock().unwrap().clone()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_owned()
    } else {
        text.chars().take(max_chars).collect()
    }
}

fn push_event(record: &mut RunRecord, kind: RunEventKind) {
    let sequence = record.summary.last_event_sequence + 1;
    if let RunEventKind::StateChanged { to, .. } = &kind {
        record.summary.state = *to;
        record.summary.updated_at = NOW.into();
    }
    record.summary.last_event_sequence = sequence;
    record.events.push(RunEvent {
        sequence,
        run_id: record.summary.run_id.clone(),
        at: NOW.into(),
        kind,
    });
}

#[async_trait]
impl HarnessService for MockService {
    async fn create_run(
        &self,
        user: &UserId,
        request: CreateRunRequest,
    ) -> Result<(RunSummary, bool), HarnessError> {
        let body = serde_json::to_string(&request).unwrap();
        let mut state = self.state.lock().unwrap();
        let key = (user.clone(), request.idempotency_key.clone());
        if let Some((known_body, run_id)) = state.idempotency.get(&key) {
            if *known_body != body {
                return Err(HarnessError::IdempotencyConflict);
            }
            let summary = state.runs[run_id].summary.clone();
            return Ok((summary, false));
        }
        state.next_run += 1;
        let run_id = RunId(format!("run-{}", state.next_run));
        let summary = RunSummary {
            run_id: run_id.clone(),
            project_id: request.project_id,
            thread_id: None,
            state: RunState::Accepted,
            last_event_sequence: 0,
            created_at: NOW.into(),
            updated_at: NOW.into(),
        };
        let created_seq = state.next_run;
        state.runs.insert(
            run_id.clone(),
            RunRecord {
                summary: summary.clone(),
                events: Vec::new(),
                created_seq,
            },
        );
        state.idempotency.insert(key, (body, run_id.clone()));
        Ok((summary, true))
    }

    async fn list_runs(&self, _user: &UserId) -> Result<RunList, HarnessError> {
        let state = self.state.lock().unwrap();
        let mut rows: Vec<&RunRecord> = state.runs.values().collect();
        rows.sort_by_key(|record| std::cmp::Reverse(record.created_seq));
        rows.truncate(RUN_LIST_LIMIT);
        let runs = rows
            .iter()
            .map(|record| RunListItem {
                run: record.summary.clone(),
                title: record.events.iter().find_map(|event| match &event.kind {
                    RunEventKind::UserMessage { text } => {
                        Some(truncate_chars(text, RUN_TITLE_MAX_CHARS))
                    }
                    _ => None,
                }),
            })
            .collect();
        Ok(RunList { runs })
    }

    async fn get_run(&self, _user: &UserId, run_id: &RunId) -> Result<RunSummary, HarnessError> {
        self.get_run_count.send_modify(|count| *count += 1);
        let state = self.state.lock().unwrap();
        if let Some(error) = &state.get_run_error {
            return Err(error.clone());
        }
        state
            .runs
            .get(run_id)
            .map(|record| record.summary.clone())
            .ok_or(HarnessError::NotFound)
    }

    async fn events_after(
        &self,
        _user: &UserId,
        run_id: &RunId,
        after: Option<u64>,
    ) -> Result<EventsPage, HarnessError> {
        let call_index = {
            let mut calls = self.after_calls.lock().unwrap();
            calls.push(after);
            calls.len() - 1
        };
        self.gate_tx.send_replace(true);
        let page = {
            let state = self.state.lock().unwrap();
            let record = state.runs.get(run_id).ok_or(HarnessError::NotFound)?;
            if after.is_some_and(|cursor| cursor > record.summary.last_event_sequence) {
                EventsPage::Snapshot {
                    run: record.summary.clone(),
                    events: record.events.clone(),
                }
            } else {
                let cap = *self.replay_cap.lock().unwrap();
                let events = record
                    .events
                    .iter()
                    .filter(|event| after.is_none_or(|cursor| event.sequence > cursor))
                    .filter(|event| cap.is_none_or(|cap| event.sequence <= cap))
                    .cloned()
                    .collect();
                EventsPage::Events { events }
            }
        };
        if *self.hold_on_call.lock().unwrap() == Some(call_index) {
            self.hold_armed_tx.send_replace(true);
            let mut release = self.hold_release_rx.clone();
            release.wait_for(|released| *released).await.unwrap();
        }
        Ok(page)
    }

    async fn post_message(
        &self,
        _user: &UserId,
        run_id: &RunId,
        request: PostMessageRequest,
    ) -> Result<RunSummary, HarnessError> {
        let mut state = self.state.lock().unwrap();
        let record = state.runs.get_mut(run_id).ok_or(HarnessError::NotFound)?;
        push_event(record, RunEventKind::UserMessage { text: request.text });
        Ok(record.summary.clone())
    }

    async fn stop_run(
        &self,
        _user: &UserId,
        run_id: &RunId,
        _request: StopRunRequest,
    ) -> Result<RunSummary, HarnessError> {
        let mut state = self.state.lock().unwrap();
        let record = state.runs.get_mut(run_id).ok_or(HarnessError::NotFound)?;
        let from = record.summary.state;
        push_event(
            record,
            RunEventKind::StateChanged {
                from,
                to: RunState::Stopped,
            },
        );
        Ok(record.summary.clone())
    }

    async fn respond_approval(
        &self,
        _user: &UserId,
        approval_id: &ApprovalId,
        request: ApprovalRespondRequest,
    ) -> Result<ApprovalSummary, HarnessError> {
        let mut state = self.state.lock().unwrap();
        let approval = state
            .approvals
            .get_mut(approval_id)
            .ok_or(HarnessError::NotFound)?;
        if request.decision == ApprovalDecision::Approve {
            approval.state = ApprovalState::Approved;
        } else {
            approval.state = ApprovalState::Rejected;
        }
        Ok(approval.clone())
    }

    fn subscribe(&self) -> broadcast::Receiver<EventCommitted> {
        self.tx.subscribe()
    }
}

fn app(service: &Arc<MockService>) -> Router {
    router(
        service.clone() as Arc<dyn HarnessService>,
        Arc::new(MockAuth),
    )
}

fn post_json(uri: &str, body: Value) -> axum::http::Request<Body> {
    axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn get_request(uri: &str) -> axum::http::Request<Body> {
    axum::http::Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

async fn body_text(response: axum::response::Response) -> String {
    let bytes = tokio::time::timeout(Duration::from_secs(5), response.into_body().collect())
        .await
        .expect("body did not complete within 5s")
        .expect("body collect failed")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("body was not UTF-8")
}

async fn body_json<T: DeserializeOwned>(response: axum::response::Response) -> T {
    let text = body_text(response).await;
    serde_json::from_str(&text).expect("body was not the expected JSON shape")
}

fn create_body(idempotency_key: &str, text: &str) -> Value {
    json!({ "projectId": "p1", "text": text, "idempotencyKey": idempotency_key })
}

// ---------- plain HTTP routes ----------

#[tokio::test]
async fn create_run_returns_201_then_200() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let body = create_body("k1", "hi");
    let response = app
        .clone()
        .oneshot(authorized(post_json("/v3/runs", body.clone()), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    let summary: Value = body_json(response).await;
    assert_eq!(summary["runId"], "run-1");
    assert_eq!(summary["state"], "accepted");
    assert_eq!(summary["projectId"], "p1");

    let response = app
        .oneshot(authorized(post_json("/v3/runs", body), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let summary: Value = body_json(response).await;
    assert_eq!(summary["runId"], "run-1");
}

#[tokio::test]
async fn idempotency_conflict_maps_to_409() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let first = authorized(post_json("/v3/runs", create_body("k1", "hi")), "good");
    app.clone().oneshot(first).await.unwrap();
    let repeat = authorized(
        post_json("/v3/runs", create_body("k1", "different text")),
        "good",
    );
    let response = app.oneshot(repeat).await.unwrap();
    assert_eq!(response.status(), 409);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "idempotencyConflict");
}

fn authorized(mut request: axum::http::Request<Body>, token: &str) -> axum::http::Request<Body> {
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    request
}

#[tokio::test]
async fn auth_failures_map_to_401() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);

    let no_header = get_request("/v3/runs/run-1");
    let response = app.clone().oneshot(no_header).await.unwrap();
    assert_eq!(response.status(), 401);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "unauthorized");

    let wrong_token = authorized(get_request("/v3/runs/run-1"), "bad");
    let response = app.clone().oneshot(wrong_token).await.unwrap();
    assert_eq!(response.status(), 401);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "unauthorized");

    let malformed = axum::http::Request::builder()
        .method("GET")
        .uri("/v3/runs/run-1")
        .header("authorization", "Token good")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(malformed).await.unwrap();
    assert_eq!(response.status(), 401);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "unauthorized");
}

#[tokio::test]
async fn unknown_run_maps_to_404() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let response = app
        .clone()
        .oneshot(authorized(get_request("/v3/runs/run-9"), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "notFound");

    let response = app
        .oneshot(authorized(get_request("/v3/runs/run-9/events"), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "notFound");
}

#[tokio::test]
async fn oversized_body_maps_to_413() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let large = format!(
        "{{\"projectId\":\"p1\",\"text\":\"{}\",\"idempotencyKey\":\"k1\"}}",
        "x".repeat(70_000)
    );
    let request = axum::http::Request::builder()
        .method("POST")
        .uri("/v3/runs")
        .header("content-type", "application/json")
        .header("authorization", "Bearer good")
        .body(Body::from(large))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), 413);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "payloadTooLarge");
}

#[tokio::test]
async fn invalid_json_and_wrong_content_type_map_to_400() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);

    let request = axum::http::Request::builder()
        .method("POST")
        .uri("/v3/runs")
        .header("content-type", "application/json")
        .header("authorization", "Bearer good")
        .body(Body::from("{not json"))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), 400);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "badRequest");

    let request = axum::http::Request::builder()
        .method("POST")
        .uri("/v3/runs")
        .header("content-type", "text/plain")
        .header("authorization", "Bearer good")
        .body(Body::from(create_body("k1", "hi").to_string()))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), 400);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "badRequest");
}

#[tokio::test]
async fn post_message_and_stop_run_return_summaries() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    app.clone()
        .oneshot(authorized(
            post_json("/v3/runs", create_body("k1", "hi")),
            "good",
        ))
        .await
        .unwrap();

    let message = post_json(
        "/v3/runs/run-1/messages",
        json!({ "text": "go", "idempotencyKey": "m1" }),
    );
    let request = authorized(message, "good");
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), 200);
    let summary: Value = body_json(response).await;
    assert_eq!(summary["runId"], "run-1");
    assert_eq!(summary["lastEventSequence"], 1);

    let stop = post_json("/v3/runs/run-1/stop", json!({ "idempotencyKey": "s1" }));
    let response = app.oneshot(authorized(stop, "good")).await.unwrap();
    assert_eq!(response.status(), 200);
    let summary: Value = body_json(response).await;
    assert_eq!(summary["state"], "stopped");
}

#[tokio::test]
async fn respond_approval_returns_summary() {
    let service = Arc::new(MockService::new(16));
    service.seed_approval("a-1", "run-1");
    let app = app(&service);
    let respond = post_json(
        "/v3/approvals/a-1/respond",
        json!({ "decision": "approve", "idempotencyKey": "r1" }),
    );
    let response = app.oneshot(authorized(respond, "good")).await.unwrap();
    assert_eq!(response.status(), 200);
    let summary: Value = body_json(response).await;
    assert_eq!(summary["approvalId"], "a-1");
    assert_eq!(summary["state"], "approved");
}

// ---------- SSE ----------

#[derive(Debug)]
struct SseItem {
    id: Option<u64>,
    event: Option<String>,
    data: String,
}

fn parse_sse(text: &str) -> Vec<SseItem> {
    text.split("\n\n")
        .filter_map(|block| {
            let mut item = SseItem {
                id: None,
                event: None,
                data: String::new(),
            };
            for line in block.lines() {
                if let Some(rest) = line.strip_prefix("id:") {
                    item.id = rest.trim_start().parse::<u64>().ok();
                } else if let Some(rest) = line.strip_prefix("event:") {
                    item.event = Some(rest.trim_start().to_string());
                } else if let Some(rest) = line.strip_prefix("data:") {
                    if !item.data.is_empty() {
                        item.data.push('\n');
                    }
                    item.data.push_str(rest.trim_start());
                }
            }
            (item.id.is_some() || item.event.is_some() || !item.data.is_empty()).then_some(item)
        })
        .collect()
}

fn run_event_ids(items: &[SseItem]) -> Vec<Option<u64>> {
    items
        .iter()
        .filter(|item| item.event.as_deref() == Some("run-event"))
        .map(|item| item.id)
        .collect()
}

fn end_item(items: &[SseItem]) -> &SseItem {
    items
        .iter()
        .find(|item| item.event.as_deref() == Some("end"))
        .expect("stream did not end with an end event")
}

fn events_request(uri: &str, last_event_id: Option<u64>) -> axum::http::Request<Body> {
    let mut builder = axum::http::Request::builder().method("GET").uri(uri);
    if let Some(sequence) = last_event_id {
        builder = builder.header("last-event-id", sequence.to_string());
    }
    builder
        .header("authorization", "Bearer good")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn sse_initial_events_carry_ids_and_run_event_names() {
    let service = Arc::new(MockService::new(16));
    service.seed_terminal_run("run-1", 2);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let items = parse_sse(&body_text(response).await);
    assert_eq!(run_event_ids(&items), vec![Some(1), Some(2), Some(3)]);
    assert!(
        items[0..3]
            .iter()
            .all(|item| item.event.as_deref() == Some("run-event"))
    );
    for (index, item) in items[0..3].iter().enumerate() {
        let payload: Value = serde_json::from_str(&item.data).unwrap();
        assert_eq!(payload["sequence"], index as u64 + 1);
        assert_eq!(payload["runId"], "run-1");
        let expected_kind = if index < 2 {
            "userMessage"
        } else {
            "stateChanged"
        };
        assert_eq!(payload["kind"]["type"], expected_kind);
    }
    let end = end_item(&items);
    assert_eq!(end.id, None);
    let payload: Value = serde_json::from_str(&end.data).unwrap();
    assert_eq!(payload["lastEventSequence"], 3);
}

#[tokio::test]
async fn sse_resumes_from_last_event_id_header() {
    let service = Arc::new(MockService::new(16));
    service.seed_terminal_run("run-1", 3);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", Some(1)))
        .await
        .unwrap();
    let items = parse_sse(&body_text(response).await);
    assert_eq!(run_event_ids(&items), vec![Some(2), Some(3), Some(4)]);
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 4);
}

#[tokio::test]
async fn sse_after_query_and_header_precedence() {
    let service = Arc::new(MockService::new(16));
    service.seed_terminal_run("run-1", 3);
    let app = app(&service);

    let response = app
        .clone()
        .oneshot(events_request("/v3/runs/run-1/events?after=1", None))
        .await
        .unwrap();
    let items = parse_sse(&body_text(response).await);
    assert_eq!(run_event_ids(&items), vec![Some(2), Some(3), Some(4)]);

    let response = app
        .clone()
        .oneshot(events_request("/v3/runs/run-1/events?after=0", None))
        .await
        .unwrap();
    let items = parse_sse(&body_text(response).await);
    assert_eq!(
        run_event_ids(&items),
        vec![Some(1), Some(2), Some(3), Some(4)]
    );

    let response = app
        .oneshot(events_request("/v3/runs/run-1/events?after=0", Some(1)))
        .await
        .unwrap();
    let items = parse_sse(&body_text(response).await);
    assert_eq!(run_event_ids(&items), vec![Some(2), Some(3), Some(4)]);
}

#[tokio::test]
async fn sse_returns_end_immediately_at_the_tip_of_a_terminal_run() {
    let service = Arc::new(MockService::new(16));
    service.seed_terminal_run("run-1", 2);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", Some(3)))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let items = parse_sse(&body_text(response).await);
    assert_eq!(run_event_ids(&items), Vec::<Option<u64>>::new());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].event.as_deref(), Some("end"));
    assert_eq!(items[0].id, None);
    let payload: Value = serde_json::from_str(&items[0].data).unwrap();
    assert_eq!(payload["lastEventSequence"], 3);
}

#[tokio::test]
async fn sse_snapshot_when_cursor_is_beyond_the_run() {
    let service = Arc::new(MockService::with_gate(MockService::new(16)));
    service.seed_run("run-1", 2);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events?after=999", None))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let collector = tokio::spawn(body_text(response));
    service
        .commit(
            "run-1",
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        )
        .await;
    let items = parse_sse(
        &tokio::time::timeout(Duration::from_secs(5), collector)
            .await
            .unwrap()
            .unwrap(),
    );

    assert_eq!(items[0].id, Some(2));
    assert_eq!(items[0].event.as_deref(), Some("snapshot"));
    let snapshot: Value = serde_json::from_str(&items[0].data).unwrap();
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["run"]["runId"], "run-1");
    assert_eq!(snapshot["run"]["state"], "accepted");
    assert_eq!(snapshot["events"].as_array().unwrap().len(), 2);
    assert_eq!(items[1].id, Some(3));
    assert_eq!(items[1].event.as_deref(), Some("run-event"));
    assert_eq!(items.len(), 3);
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 3);
    assert_eq!(service.after_calls(), vec![Some(999), Some(2)]);
}

#[tokio::test]
async fn sse_delivers_live_events_after_commit_notifications() {
    let service = Arc::new(MockService::with_gate(MockService::new(16)));
    service.seed_run("run-1", 1);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    let collector = tokio::spawn(body_text(response));

    service
        .commit(
            "run-1",
            RunEventKind::UserMessage {
                text: "second".into(),
            },
        )
        .await;
    service
        .commit(
            "run-1",
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        )
        .await;

    let text = tokio::time::timeout(Duration::from_secs(5), collector)
        .await
        .unwrap()
        .unwrap();
    let items = parse_sse(&text);
    assert_eq!(run_event_ids(&items), vec![Some(1), Some(2), Some(3)]);
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 3);
    let second: Value = serde_json::from_str(&items[1].data).unwrap();
    assert_eq!(second["kind"]["type"], "userMessage");
    assert_eq!(second["kind"]["text"], "second");
    let calls = service.after_calls();
    assert_eq!(calls.first(), Some(&None));
    assert!(
        calls.len() >= 2,
        "a flush driven by commit notifications must run: {calls:?}"
    );
}

#[tokio::test]
async fn sse_recovers_from_lagged_broadcast() {
    let service = Arc::new(MockService::with_park_gate(MockService::new(1)));
    service.seed_run("run-1", 1);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    let collector = tokio::spawn(body_text(response));

    for _ in 0..4 {
        service
            .commit(
                "run-1",
                RunEventKind::UserMessage {
                    text: "burst".into(),
                },
            )
            .await;
    }
    service
        .commit(
            "run-1",
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        )
        .await;

    let text = tokio::time::timeout(Duration::from_secs(5), collector)
        .await
        .unwrap()
        .unwrap();
    let items = parse_sse(&text);
    assert_eq!(
        run_event_ids(&items),
        vec![Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]
    );
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 6);
    assert_eq!(service.after_calls(), vec![None, Some(1)]);
}

#[tokio::test]
async fn sse_ends_once_the_run_is_terminal() {
    let service = Arc::new(MockService::new(16));
    service.seed_terminal_run("run-1", 2);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    let text = body_text(response).await;
    let items = parse_sse(&text);
    assert_eq!(run_event_ids(&items), vec![Some(1), Some(2), Some(3)]);
    let last: Value = serde_json::from_str(&items[2].data).unwrap();
    assert_eq!(last["kind"]["type"], "stateChanged");
    assert_eq!(last["kind"]["to"], "succeeded");
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 3);
}

#[tokio::test]
async fn sse_releases_the_stream_task_when_the_consumer_disconnects() {
    let service = Arc::new(MockService::new(16));
    service.seed_run("run-1", 1);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    assert_eq!(service.receiver_count(), 1);

    let mut stream = response.into_body().into_data_stream();
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("no first frame within 5s")
        .expect("stream ended before the first frame")
        .expect("stream errored before the first frame");
    assert!(String::from_utf8_lossy(&first).contains("run-event"));

    // The client consumed the initial frame and disconnects while the run is idle and
    // nonterminal; no new event may be needed to release the stream task.
    drop(stream);
    let released = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if service.receiver_count() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    released.expect("stream task did not release within 5s");
}

#[tokio::test]
async fn sse_flushes_a_terminal_commit_that_never_broadcast() {
    let service = Arc::new(MockService::hold_second_read(MockService::new(16)));
    service.seed_run("run-1", 1);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    let collector = tokio::spawn(body_text(response));

    // A diagnostic wakes the stream and its flush blocks mid-read.
    service
        .commit(
            "run-1",
            RunEventKind::Error {
                code: "diag".into(),
                message: "before the terminal commit".into(),
            },
        )
        .await;
    service.wait_hold_armed().await;

    // The terminal transition is committed while that flush is in flight and never
    // broadcasts: the summary the stream is about to read already carries sequence 3.
    service
        .silent_commit(
            "run-1",
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        )
        .await;
    service.release_hold();

    let text = tokio::time::timeout(Duration::from_secs(5), collector)
        .await
        .unwrap()
        .unwrap();
    let items = parse_sse(&text);
    assert_eq!(run_event_ids(&items), vec![Some(1), Some(2), Some(3)]);
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 3);
    assert_eq!(service.after_calls(), vec![None, Some(1), Some(2)]);
}

#[tokio::test]
async fn unknown_routes_and_wrong_methods_are_error_body_json() {
    let service = Arc::new(MockService::new(16));
    service.seed_run("run-1", 1);
    let app = app(&service);

    let unknown = authorized(get_request("/v3/nope"), "good");
    let response = app.clone().oneshot(unknown).await.unwrap();
    assert_eq!(response.status(), 404);
    assert_eq!(response.headers()["content-type"], "application/json");
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "notFound");

    let request = axum::http::Request::builder()
        .method("DELETE")
        .uri("/v3/runs/run-1")
        .header("authorization", "Bearer good")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), 405);
    assert_eq!(response.headers()["content-type"], "application/json");
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "methodNotAllowed");
}

#[tokio::test]
async fn server_errors_redact_internal_detail() {
    let service = Arc::new(MockService::new(16));
    service.seed_run("run-1", 1);
    service.inject_get_run_error(HarnessError::Internal("sqlite constraint detail".into()));
    let app = app(&service);
    let response = app
        .oneshot(authorized(get_request("/v3/runs/run-1"), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 500);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "internal");
    let message = error["message"].as_str().unwrap();
    assert!(
        !message.contains("sqlite constraint detail"),
        "message leaked detail: {message}"
    );
}

#[tokio::test]
async fn sse_closes_without_end_when_the_replay_stalls_short_of_the_terminal_cursor() {
    let service = Arc::new(MockService::new(16));
    service.seed_terminal_run("run-1", 4);
    service.limit_replay_to(3);
    let app = app(&service);
    let response = app
        .oneshot(events_request("/v3/runs/run-1/events", None))
        .await
        .unwrap();
    let text = body_text(response).await;
    let items = parse_sse(&text);
    assert_eq!(run_event_ids(&items), vec![Some(1), Some(2), Some(3)]);
    assert!(
        items
            .iter()
            .all(|item| item.event.as_deref() != Some("end")),
        "a stalled replay must not claim the terminal cursor: {text:?}"
    );
}

// ---------- real server and client ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn harness_client_receives_every_event_and_finishes_on_a_real_server() {
    use arca_core::harness::{HarnessClient, SecretToken, StreamItem};

    let service = Arc::new(MockService::new(16));
    service.seed_run("run-1", 1);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = app(&service);
    let server = tokio::spawn(async move {
        arca_harness_http::serve(listener, app).await.unwrap();
    });

    let client = HarnessClient::new(
        Url::parse(&format!("http://{addr}")).unwrap(),
        SecretToken::new("good"),
    )
    .unwrap();
    let mut stream = client.events(RunId("run-1".into()), None);

    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("no first item within 5s")
        .expect("stream ended before the first item")
        .expect("client stream errored");

    // Live commits on the server while the client holds the stream open.
    service
        .commit(
            "run-1",
            RunEventKind::UserMessage {
                text: "second".into(),
            },
        )
        .await;
    service
        .commit(
            "run-1",
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        )
        .await;

    let delivered = tokio::time::timeout(Duration::from_secs(5), async move {
        let mut delivered = Vec::new();
        match first {
            StreamItem::Event(event) => delivered.push(event.sequence),
            StreamItem::Snapshot { events, .. } => {
                delivered.extend(events.iter().map(|event| event.sequence))
            }
        }
        while let Some(item) = stream.next().await {
            match item.expect("client stream errored") {
                StreamItem::Event(event) => delivered.push(event.sequence),
                StreamItem::Snapshot { events, .. } => {
                    delivered.extend(events.iter().map(|event| event.sequence))
                }
            }
        }
        delivered
    })
    .await
    .expect("client did not finish within 5s");

    assert_eq!(delivered, vec![1, 2, 3]);
    server.abort();
}

// ---------- loopback policy ----------

#[test]
fn ensure_loopback_refuses_non_loopback_addresses() {
    let err = arca_harness_http::ensure_loopback("0.0.0.0:8080".parse().unwrap()).unwrap_err();
    assert_eq!(err.addr, "0.0.0.0:8080".parse().unwrap());
    assert!(arca_harness_http::ensure_loopback("192.168.1.5:8080".parse().unwrap()).is_err());
}

#[test]
fn ensure_loopback_accepts_loopback_addresses() {
    assert!(arca_harness_http::ensure_loopback("127.0.0.1:8080".parse().unwrap()).is_ok());
    assert!(arca_harness_http::ensure_loopback("[::1]:8080".parse().unwrap()).is_ok());
}

// ---------- run list ----------

#[tokio::test]
async fn list_runs_returns_newest_first_with_titles() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let first = authorized(post_json("/v3/runs", create_body("k1", "hi")), "good");
    app.clone().oneshot(first).await.unwrap();
    let second = authorized(post_json("/v3/runs", create_body("k2", "again")), "good");
    app.clone().oneshot(second).await.unwrap();
    let message = authorized(
        post_json(
            "/v3/runs/run-1/messages",
            json!({ "text": "first message", "idempotencyKey": "m1" }),
        ),
        "good",
    );
    app.clone().oneshot(message).await.unwrap();

    let response = app
        .oneshot(authorized(get_request("/v3/runs"), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let list: Value = body_json(response).await;
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0]["run"]["runId"], "run-2");
    assert_eq!(runs[0]["run"]["state"], "accepted");
    assert!(runs[0]["title"].is_null());
    assert_eq!(runs[1]["run"]["runId"], "run-1");
    assert_eq!(runs[1]["title"], "first message");
}

#[tokio::test]
async fn list_runs_truncates_long_titles() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let create = authorized(post_json("/v3/runs", create_body("k1", "hi")), "good");
    app.clone().oneshot(create).await.unwrap();
    let long = "a".repeat(RUN_TITLE_MAX_CHARS + 10);
    let message = authorized(
        post_json(
            "/v3/runs/run-1/messages",
            json!({ "text": long, "idempotencyKey": "m1" }),
        ),
        "good",
    );
    app.clone().oneshot(message).await.unwrap();

    let response = app
        .oneshot(authorized(get_request("/v3/runs"), "good"))
        .await
        .unwrap();
    let list: Value = body_json(response).await;
    let title = list["runs"][0]["title"].as_str().unwrap();
    assert_eq!(title.chars().count(), RUN_TITLE_MAX_CHARS);
}

#[tokio::test]
async fn list_runs_caps_at_the_contract_limit() {
    let service = Arc::new(MockService::new(16));
    for index in 0..=RUN_LIST_LIMIT {
        service.seed_run(&format!("r-{index}"), 0);
    }
    let app = app(&service);
    let response = app
        .oneshot(authorized(get_request("/v3/runs"), "good"))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let list: Value = body_json(response).await;
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), RUN_LIST_LIMIT);
    assert_eq!(runs[0]["run"]["runId"], format!("r-{}", RUN_LIST_LIMIT));
    assert_eq!(runs.last().unwrap()["run"]["runId"], "r-1");
    assert!(runs.iter().all(|row| row["run"]["runId"] != "r-0"));
}

#[tokio::test]
async fn list_runs_requires_auth() {
    let service = Arc::new(MockService::new(16));
    let app = app(&service);
    let response = app.clone().oneshot(get_request("/v3/runs")).await.unwrap();
    assert_eq!(response.status(), 401);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "unauthorized");

    let response = app
        .oneshot(authorized(get_request("/v3/runs"), "bad"))
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let error: Value = body_json(response).await;
    assert_eq!(error["code"], "unauthorized");
}

// ---------- subscribe-before-read window ----------

#[tokio::test]
async fn sse_delivers_event_committed_during_the_initial_read() {
    let service = Arc::new(MockService::with_hold(MockService::new(16)));
    service.seed_run("run-1", 1);
    let app = app(&service);

    let response_task = tokio::spawn(app.oneshot(events_request("/v3/runs/run-1/events", None)));
    service.wait_hold_armed().await;
    service
        .commit(
            "run-1",
            RunEventKind::StateChanged {
                from: RunState::Accepted,
                to: RunState::Succeeded,
            },
        )
        .await;
    service.release_hold();

    let response = tokio::time::timeout(Duration::from_secs(5), response_task)
        .await
        .expect("handler did not finish within 5s")
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), 200);
    let text = body_text(response).await;
    let items = parse_sse(&text);
    assert_eq!(run_event_ids(&items), vec![Some(1), Some(2)]);
    let second: Value = serde_json::from_str(&items[1].data).unwrap();
    assert_eq!(second["kind"]["type"], "stateChanged");
    assert_eq!(second["kind"]["to"], "succeeded");
    let payload: Value = serde_json::from_str(&end_item(&items).data).unwrap();
    assert_eq!(payload["lastEventSequence"], 2);
    assert_eq!(service.after_calls(), vec![None, Some(1)]);
}

// ---------- per-user Unix socket ----------

#[cfg(unix)]
mod local_socket {
    use super::*;
    use arca_harness_api::ServiceIdentity;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn socket_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("arca-harness-http-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    async fn serve_on(
        dir: &std::path::Path,
        service: &Arc<MockService>,
    ) -> (PathBuf, tokio::task::JoinHandle<()>) {
        let path = dir.join("harness.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let app = arca_harness_http::local_router(
            service.clone() as Arc<dyn HarnessService>,
            ServiceIdentity {
                issuer: "arca.test".into(),
                user_id: UserId("u1".into()),
            },
        );
        let handle = tokio::spawn(async move {
            arca_harness_http::serve_unix(listener, app).await.unwrap();
        });
        (path, handle)
    }

    fn http_get(path: &str) -> String {
        format!("GET {path} HTTP/1.1\r\nHost: arca\r\nConnection: close\r\n\r\n")
    }

    fn http_post(path: &str, body: &str) -> String {
        format!(
            "POST {path} HTTP/1.1\r\nHost: arca\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    async fn read_response(stream: &mut tokio::net::UnixStream) -> String {
        let mut buf = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut buf))
            .await
            .expect("response did not finish within 5s")
            .expect("socket read failed");
        String::from_utf8_lossy(&buf).into_owned()
    }

    #[tokio::test]
    async fn local_socket_reports_the_service_identity() {
        let dir = socket_dir("identity");
        let service = Arc::new(MockService::new(16));
        let (path, server) = serve_on(&dir, &service).await;

        let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
        stream
            .write_all(http_get("/v3/identity").as_bytes())
            .await
            .unwrap();
        let response = read_response(&mut stream).await;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.contains("\"issuer\":\"arca.test\""), "{response}");
        assert!(response.contains("\"userId\":\"u1\""), "{response}");

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn local_socket_serves_the_run_flow_without_an_authorization_header() {
        let dir = socket_dir("runflow");
        let service = Arc::new(MockService::new(16));
        let (path, server) = serve_on(&dir, &service).await;

        let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
        stream
            .write_all(http_post("/v3/runs", &create_body("k1", "hi").to_string()).as_bytes())
            .await
            .unwrap();
        let created = read_response(&mut stream).await;
        assert!(created.starts_with("HTTP/1.1 201"), "{created}");
        assert!(created.contains("\"runId\":\"run-1\""), "{created}");

        service
            .commit(
                "run-1",
                RunEventKind::UserMessage {
                    text: "work".into(),
                },
            )
            .await;
        service
            .commit(
                "run-1",
                RunEventKind::StateChanged {
                    from: RunState::Accepted,
                    to: RunState::Succeeded,
                },
            )
            .await;

        let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
        stream
            .write_all(http_get("/v3/runs").as_bytes())
            .await
            .unwrap();
        let list = read_response(&mut stream).await;
        assert!(list.starts_with("HTTP/1.1 200"), "{list}");
        assert!(list.contains("\"runId\":\"run-1\""), "{list}");
        assert!(list.contains("\"state\":\"succeeded\""), "{list}");

        let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
        stream
            .write_all(http_get("/v3/runs/run-1/events").as_bytes())
            .await
            .unwrap();
        let events = read_response(&mut stream).await;
        assert!(events.contains("id: 1"), "{events}");
        assert!(events.contains("id: 2"), "{events}");
        assert!(events.contains("event: end"), "{events}");
        assert!(events.contains("\"lastEventSequence\":2"), "{events}");

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
